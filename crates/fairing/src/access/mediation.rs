//! Storage and invocation of protected application payloads. No extraction or Deref API.
#[macro_use]
pub(crate) mod contract;

use super::{
    protected_dispatch, Gate, PermissionBinding, PermissionValue as Permission, Visibility,
};
use crate::screen::{BackAction, Cx, Lifecycle, Screen, ScreenDecl, ScreenValue};

#[derive(Clone)]
enum Requirement {
    Legacy,
    Required(Gate),
}
impl Requirement {
    fn admission(&self) -> Admission<'_> {
        match self {
            Self::Legacy => Admission::Legacy,
            Self::Required(gate) => Admission::Gate(gate),
        }
    }
}

type Stamp = (super::SessionId, u64);
/// Immutable requirements along a live dispatch path, never an authorization result.
pub(crate) struct AuthorityPath<'a> {
    pub(super) gate: &'a Gate,
    stamp: Stamp,
    pub(super) parent: Option<&'a AuthorityPath<'a>>,
}
impl<'a> AuthorityPath<'a> {
    fn new(gate: &'a Gate, stamp: Stamp, parent: Option<&'a Self>) -> Self {
        Self {
            gate,
            stamp,
            parent,
        }
    }
    pub(crate) fn allows(&self, cx: &Cx<'_>) -> bool {
        self.allows_access(cx.access_ref())
    }
    pub(crate) fn allows_access(&self, cx: &super::Access) -> bool {
        if !cx.uses_session_tokens() || cx.authority_stamp() != Some(self.stamp) {
            return false;
        }
        let mut next = Some(self);
        while next.is_some() {
            let Some(path) = next else { return false };
            if path.stamp != self.stamp || !cx.allows(path.gate) {
                return false;
            }
            next = path.parent;
        }
        cx.authority_stamp() == Some(self.stamp)
    }
    /// The check of one node, for the kernel scope that encloses this node's
    /// callback. Every ancestor node was entered through its own scope, which is
    /// still live below this one, and the kernel asks each live scope on every
    /// call. Checking the whole chain here as well repeated that work once per
    /// level. The parent link keeps the chain on one session revision.
    pub(crate) fn allows_entry(&self, cx: &super::Access) -> bool {
        let linked = match self.parent {
            Some(parent) => parent.stamp == self.stamp,
            None => true,
        };
        linked
            && cx.uses_session_tokens()
            && cx.authority_stamp() == Some(self.stamp)
            && cx.allows(self.gate)
            && cx.authority_stamp() == Some(self.stamp)
    }
}
#[derive(Clone, Copy)]
enum Admission<'a> {
    Legacy,
    Gate(&'a Gate),
    Path(&'a AuthorityPath<'a>),
}
impl Admission<'_> {
    fn allows(&self, cx: &Cx<'_>) -> bool {
        match self {
            Self::Legacy => !cx.requires_mediation(),
            Self::Gate(gate) => {
                let permission = cx.token_mode() && cx.allows_gate(gate);
                protected_dispatch::admitted(cx.token_mode(), permission)
            }
            Self::Path(path) => path.allows(cx),
        }
    }
}
// All payload operations and adapters use this single primitive.
fn invoke<R>(
    admission: Admission<'_>,
    cx: &mut Cx<'_>,
    operation: impl FnOnce(&mut Cx<'_>) -> R,
) -> Option<R> {
    if let Admission::Gate(gate) = admission {
        return invoke_bound(gate, None, cx, operation);
    }
    let allowed = admission.allows(cx);
    protected_dispatch::invoke(allowed, || {
        if let Admission::Path(path) = admission {
            cx.with_protected_resources(path, fairing_widgets::kernel::Callback::new(operation))
        } else {
            fairing_widgets::kernel::Callback::new(operation).call1(cx.security(), cx)
        }
    })
    .flatten()
}
// Cx supplies the inherited chain. Callers cannot omit or replace its ancestors.
fn invoke_bound<R>(
    gate: &Gate,
    expected: Option<Stamp>,
    cx: &mut Cx<'_>,
    operation: impl FnOnce(&mut Cx<'_>) -> R,
) -> Option<R> {
    let stamp = cx.authority_stamp()?;
    if expected.is_some_and(|expected| expected != stamp) {
        return None;
    }
    let path = AuthorityPath::new(gate, stamp, cx.authority_path());
    invoke(Admission::Path(&path), cx, operation)
}

pub(crate) fn invoke_requirement<R>(
    gate: &Gate,
    stamp: Stamp,
    cx: &mut Cx<'_>,
    operation: impl FnOnce(&mut Cx<'_>) -> R,
) -> Option<R> {
    invoke_bound(gate, Some(stamp), cx, operation)
}
fn invoke_gate<R>(
    gate: &Gate,
    cx: &mut Cx<'_>,
    operation: impl FnOnce(&mut Cx<'_>) -> R,
) -> Option<R> {
    invoke(Admission::Gate(gate), cx, operation)
}

mod execution;
pub(crate) use execution::{ActionCallback, FactoryCallback, UiCallback};

protected_contract! { carrier
/// Opaque screen ownership. The executable storage exposes dispatch only.
pub struct ScreenHandle : dyn Screen {
    storage: execution::ScreenStorage,
    requirement: Requirement,
}
}
impl ScreenHandle {
    pub(crate) fn legacy(body: Box<dyn Screen>) -> Self {
        Self {
            storage: execution::ScreenStorage::legacy(body),
            requirement: Requirement::Legacy,
        }
    }
}

protected_contract!(screen ui(ui: &mut egui::Ui));
protected_contract!(screen on_back() -> BackAction, BackAction::Pop);
protected_contract!(screen on_lifecycle(event: Lifecycle));
protected_contract!(screen on_result(from: &str, value: ScreenValue));

pub(crate) mod declared;
#[path = "protected.rs"]
pub mod protected;

mod element;
pub(crate) use element::ElementHandle;

protected_contract!(binding [] ScreenHandle);

#[cfg(all(test, feature = "settings", feature = "mock"))]
mod device_operation_tests {
    use super::invoke_bound;
    use crate::access::{
        Access, AccessPolicy, Gate, SessionClock, SessionController, SessionGrant, Subject,
    };
    use crate::config::AccessConfig;
    use crate::screen::cx::fixture::{pane, Fixture};
    use crate::services::{ErrorKind, ServiceRequest, Waker, WifiState};
    use crate::settings::keys;
    use crate::workspace::InstanceId;
    use std::{cell::Cell, rc::Rc};

    struct ParentPolicy(Rc<Cell<bool>>);
    impl AccessPolicy for ParentPolicy {
        fn allows(&self, _: &Subject, gate: &Gate) -> bool {
            gate.as_str() != "test.parent" || self.0.get()
        }
    }

    #[test]
    fn device_dispatch_requires_the_live_operation_and_inherited_grants() -> crate::Result<()> {
        let mut fixture = Fixture::new()?;
        let now = SessionClock::TEST.sample(fixture.now);
        let (mut controller, token) = SessionController::issue(
            Subject::default(),
            vec![
                SessionGrant::base("test.parent"),
                SessionGrant::base("test.screen"),
                SessionGrant::base(keys::WIFI_SCAN),
            ],
            None,
            now,
            Waker::new(&egui::Context::default()),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..Default::default()
        })?;
        assert!(access.install_session(token, now));
        access.require_mediation();
        let parent_allowed = Rc::new(Cell::new(true));
        access.set_policy(Box::new(ParentPolicy(Rc::clone(&parent_allowed))));
        fixture.set_access(access);
        let mut parts = fixture.parts();
        parts.services.wifi = Box::new(crate::services::mock::MockWifi::new());
        parts
            .services
            .wifi
            .set_enabled(true)
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut cx = parts.cx(pane(InstanceId(1)), None);
        assert!(cx
            .request_settings_service(ServiceRequest::WifiScan)
            .is_err());
        assert_eq!(cx.services.wifi.snapshot().state, WifiState::Idle);

        // Control: with only the parent denied, a path that does not pass through it
        // still reaches the service, so the denial below comes from the inherited gate.
        parent_allowed.set(false);
        let alone = invoke_bound(&Gate::borrowed("test.screen"), None, &mut cx, |cx| {
            cx.request_settings_service(ServiceRequest::WifiScan)
                .is_ok()
        });
        assert_eq!(
            alone,
            Some(true),
            "a path without the denied parent was refused"
        );
        parent_allowed.set(true);
        cx.services.wifi = Box::new(crate::services::mock::MockWifi::new());
        cx.services
            .wifi
            .set_enabled(true)
            .map_err(|error| crate::Error::Config(error.to_string()))?;

        let checked = invoke_bound(&Gate::borrowed("test.parent"), None, &mut cx, |cx| {
            invoke_bound(&Gate::borrowed("test.screen"), None, cx, |cx| {
                for request in [
                    ServiceRequest::BluetoothDiscovering(true),
                    ServiceRequest::BluetoothPair("test-device"),
                    ServiceRequest::BluetoothConnect {
                        addr: "test-device",
                        connected: true,
                    },
                    ServiceRequest::BluetoothRespondPairing {
                        accept: true,
                        passkey: None,
                    },
                    ServiceRequest::NetworkHostname("device"),
                ] {
                    assert!(
                        matches!(cx.request_settings_service(request), Err(error) if error.kind == ErrorKind::Denied)
                    );
                }
                assert!(cx
                    .request_settings_service(ServiceRequest::WifiScan)
                    .is_ok());
                assert_eq!(cx.services.wifi.snapshot().state, WifiState::Scanning);
                parent_allowed.set(false);
                assert!(
                    matches!(cx.request_settings_service(ServiceRequest::WifiScan), Err(error) if error.kind == ErrorKind::Denied)
                );
                parent_allowed.set(true);
                controller.revoke();
                assert!(
                    matches!(cx.request_settings_service(ServiceRequest::WifiScan), Err(error) if error.kind == ErrorKind::Denied)
                );
            })
        });
        assert_eq!(checked, Some(Some(())));
        Ok(())
    }

    /// Without session tokens each settings operation still needs its own gate.
    #[test]
    fn a_level_session_needs_the_gate_of_each_settings_operation() -> crate::Result<()> {
        struct ScanOnly(Rc<Cell<bool>>);
        impl AccessPolicy for ScanOnly {
            fn allows(&self, _: &Subject, gate: &Gate) -> bool {
                gate.as_str() == keys::WIFI_SCAN && self.0.get()
            }
        }
        let mut fixture = Fixture::new()?;
        let mut access = Access::from_config(&AccessConfig {
            levels: vec!["user".into(), "admin".into()],
            default_gate: Some("top".into()),
            ..Default::default()
        })?;
        let scan = Rc::new(Cell::new(false));
        access.set_policy(Box::new(ScanOnly(Rc::clone(&scan))));
        fixture.set_access(access);
        let mut parts = fixture.parts();
        parts.services.wifi = Box::new(crate::services::mock::MockWifi::new());
        parts
            .services
            .wifi
            .set_enabled(true)
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut cx = parts.cx(pane(InstanceId(1)), None);
        // Every operation but the scan, each of which has a gate of its own.
        let others = || {
            [
                ServiceRequest::BluetoothDiscovering(true),
                ServiceRequest::BluetoothPair("test-device"),
                ServiceRequest::BluetoothConnect {
                    addr: "test-device",
                    connected: true,
                },
                ServiceRequest::BluetoothConnect {
                    addr: "test-device",
                    connected: false,
                },
                ServiceRequest::BluetoothRespondPairing {
                    accept: true,
                    passkey: None,
                },
                ServiceRequest::NetworkHostname("device-test"),
            ]
        };
        for (shown, request) in others()
            .into_iter()
            .chain([ServiceRequest::WifiScan])
            .enumerate()
        {
            assert!(
                matches!(cx.request_settings_service(request), Err(error) if error.kind == ErrorKind::Denied),
                "operation {shown} ran without its gate"
            );
        }
        assert_eq!(cx.services.wifi.snapshot().state, WifiState::Idle);
        scan.set(true);
        assert!(cx
            .request_settings_service(ServiceRequest::WifiScan)
            .is_ok());
        assert_eq!(cx.services.wifi.snapshot().state, WifiState::Scanning);
        for (shown, request) in others().into_iter().enumerate() {
            assert!(
                matches!(cx.request_settings_service(request), Err(error) if error.kind == ErrorKind::Denied),
                "operation {shown} ran on the scan gate"
            );
        }
        Ok(())
    }

    #[test]
    fn radio_backend_mutates_only_with_the_specific_grant() -> crate::Result<()> {
        const DEVICE: &str = "AA:BB:CC:00:00:01";
        let mut fixture = Fixture::new()?;
        let now = SessionClock::TEST.sample(fixture.now);
        let operations = || {
            [
                ServiceRequest::BluetoothConnect {
                    addr: DEVICE,
                    connected: false,
                },
                ServiceRequest::BluetoothConnect {
                    addr: DEVICE,
                    connected: true,
                },
                ServiceRequest::BluetoothDiscovering(true),
                ServiceRequest::BluetoothPair(DEVICE),
                ServiceRequest::BluetoothRespondPairing {
                    accept: false,
                    passkey: None,
                },
                ServiceRequest::BluetoothPair(DEVICE),
                ServiceRequest::BluetoothRespondPairing {
                    accept: true,
                    passkey: None,
                },
                ServiceRequest::WifiScan,
                ServiceRequest::NetworkHostname("device-test"),
            ]
        };
        for permitted in [false, true] {
            let mut grants = vec![SessionGrant::base("test.screen")];
            if permitted {
                grants.extend(
                    [
                        keys::BLUETOOTH_CONNECT,
                        keys::BLUETOOTH_DISCOVER,
                        keys::BLUETOOTH_PAIR,
                        keys::BLUETOOTH_PAIR_RESPONSE,
                        keys::WIFI_SCAN,
                        keys::NETWORK_EDIT,
                    ]
                    .map(SessionGrant::base),
                );
            }
            let (_controller, token) = SessionController::issue(
                Subject::default(),
                grants,
                None,
                now,
                Waker::new(&egui::Context::default()),
            )
            .map_err(|error| crate::Error::Config(error.to_string()))?;
            let mut access = Access::from_config(&AccessConfig {
                session_tokens: true,
                ..Default::default()
            })?;
            assert!(access.install_session(token, now));
            access.require_mediation();
            fixture.set_access(access);
            let mut parts = fixture.parts();
            *parts.services = crate::services::mock::services();
            parts
                .services
                .wifi
                .set_enabled(true)
                .map_err(|error| crate::Error::Config(error.to_string()))?;
            let mut cx = parts.cx(pane(InstanceId(1)), None);
            let tested = invoke_bound(&Gate::borrowed("test.screen"), None, &mut cx, |cx| {
                for operation in operations() {
                    let result = cx.request_settings_service(operation);
                    if permitted {
                        assert!(result.is_ok(), "{result:?}");
                    } else {
                        assert!(matches!(result, Err(error) if error.kind == ErrorKind::Denied));
                    }
                }
                assert_eq!(cx.services.bluetooth.snapshot().discovering, permitted);
                assert_eq!(
                    matches!(cx.services.wifi.snapshot().state, WifiState::Scanning),
                    permitted
                );
            });
            assert_eq!(tested, Some(()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod legacy_admission_tests {
    use super::{ActionCallback, ScreenHandle};
    use crate::access::Access;
    use crate::config::AccessConfig;
    use crate::screen::cx::fixture::{pane, Fixture};
    use crate::screen::{Cx, Screen};
    use crate::workspace::InstanceId;
    use std::{cell::Cell, rc::Rc};

    struct Counting(Rc<Cell<u32>>);
    impl Screen for Counting {
        fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A payload stored without a requirement runs only in a shell that does not
    /// require mediation. Once mediation is required it is refused, whatever the session.
    #[test]
    fn a_legacy_payload_is_refused_once_mediation_is_required() -> crate::Result<()> {
        for required in [false, true] {
            let mut fixture = Fixture::new()?;
            let mut access = Access::from_config(&AccessConfig::default())?;
            if required {
                access.require_mediation();
            }
            fixture.set_access(access);
            let mut parts = fixture.parts();
            let mut cx = parts.cx(pane(InstanceId(1)), None);
            let painted = Rc::new(Cell::new(0));
            let mut screen = ScreenHandle::legacy(Box::new(Counting(Rc::clone(&painted))));
            let ran = Rc::new(Cell::new(0));
            let seen = Rc::clone(&ran);
            let mut action =
                ActionCallback::legacy(Box::new(move |_: &mut Cx<'_>| seen.set(seen.get() + 1)));
            egui::__run_test_ui(|ui| screen.ui(ui, &mut cx));
            action.run(&mut cx);
            let expected = u32::from(!required);
            assert_eq!(
                painted.get(),
                expected,
                "legacy screen, mediation required: {required}"
            );
            assert_eq!(
                ran.get(),
                expected,
                "legacy action, mediation required: {required}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod retained_gate_tests {
    use super::AuthorityPath;
    use crate::access::operation_admission::OperationAdmission;
    use crate::access::{
        Access, AccessPolicy, Gate, SessionClock, SessionController, SessionGrant, Subject,
    };
    use crate::config::AccessConfig;
    use crate::services::Waker;
    use std::{cell::Cell, rc::Rc};

    struct Screen(Rc<Cell<bool>>);
    impl AccessPolicy for Screen {
        fn allows(&self, _: &Subject, gate: &Gate) -> bool {
            gate.as_str() != "test.screen" || self.0.get()
        }
    }

    /// A queued operation keeps the gates of the path it was requested on. A policy
    /// that later denies one of them refuses the operation while the session revision
    /// stays the same.
    #[test]
    fn a_retained_gate_denied_without_a_revision_change_refuses_the_operation() -> crate::Result<()>
    {
        let now = SessionClock::TEST.sample(std::time::Instant::now());
        let (_controller, token) = SessionController::issue(
            Subject::default(),
            vec![SessionGrant::base("test.screen")],
            None,
            now,
            Waker::new(&egui::Context::default()),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..Default::default()
        })?;
        assert!(access.install_session(token, now));
        let screen = Rc::new(Cell::new(true));
        access.set_policy(Box::new(Screen(Rc::clone(&screen))));
        let stamp = access
            .authority_stamp()
            .ok_or_else(|| crate::Error::Config("no session".into()))?;
        let gate = Gate::borrowed("test.screen");
        let path = AuthorityPath::new(&gate, stamp, None);
        let admission = OperationAdmission::new(stamp, Some(&path));
        assert!(access.still_allows_operation(&admission));
        screen.set(false);
        assert_eq!(access.authority_stamp(), Some(stamp));
        assert!(
            !access.still_allows_operation(&admission),
            "a gate the policy now denies still released its operation"
        );
        Ok(())
    }

    /// The same holds for a retained gate whose temporary grant lapses: the token no
    /// longer issues it, the revision is unchanged and the policy still allows it.
    #[test]
    fn a_retained_gate_whose_grant_lapses_refuses_the_operation() -> crate::Result<()> {
        let start = std::time::Instant::now();
        let now = SessionClock::TEST.sample(start);
        let until = now
            .checked_add(std::time::Duration::from_secs(10))
            .ok_or_else(|| crate::Error::Config("deadline".into()))?;
        let (_controller, token) = SessionController::issue(
            Subject::default(),
            vec![
                SessionGrant::base("test.base"),
                SessionGrant::temporary("test.screen", until),
            ],
            None,
            now,
            Waker::new(&egui::Context::default()),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..Default::default()
        })?;
        assert!(access.install_session(token, now));
        access.set_policy(Box::new(Screen(Rc::new(Cell::new(true)))));
        let stamp = access
            .authority_stamp()
            .ok_or_else(|| crate::Error::Config("no session".into()))?;
        let gate = Gate::borrowed("test.screen");
        let path = AuthorityPath::new(&gate, stamp, None);
        let admission = OperationAdmission::new(stamp, Some(&path));
        assert!(access.still_allows_operation(&admission));
        let _ = access.sync_token(start + std::time::Duration::from_secs(20));
        assert_eq!(access.authority_stamp(), Some(stamp), "the revision moved");
        assert!(
            !access.still_allows_operation(&admission),
            "a lapsed grant still released its operation"
        );
        Ok(())
    }
}

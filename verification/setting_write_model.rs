// Source template. The verifier compiles the production setting-write kernel unchanged.
// The session answers are independent observations bound to the name that was asked.
#![allow(dead_code, unused_imports)]
use std::cell::Cell;

mod access {
    use std::cell::Cell;
    pub mod operation_admission {
        #[derive(Clone)]
        pub struct OperationAdmission {
            pub live: bool,
        }
    }
    pub struct Access {
        pub tokens: bool,
        pub key: bool,
        pub air: bool,
        pub asked: &'static str,
        pub foreign: Cell<bool>,
        pub rechecks: Cell<u8>,
    }
    impl Access {
        pub fn uses_session_tokens(&self) -> bool {
            self.tokens
        }
        pub fn allows_name(&self, name: &str) -> bool {
            if name == crate::settings::keys::RADIO_AIRPLANE && self.asked != name {
                return self.air;
            }
            if name != self.asked {
                self.foreign.set(true);
            }
            self.key
        }
        pub fn still_allows_operation(&self, admission: &operation_admission::OperationAdmission) -> bool {
            self.rechecks.set(self.rechecks.get() + 1);
            self.tokens && admission.live
        }
    }
}
mod services {
    #[derive(Debug, PartialEq)]
    pub enum ServiceRequest<'a> {
        WifiEnabled(bool),
        BluetoothEnabled(bool),
        AudioMuted(bool),
        DisplayBrightness(u8),
        AudioVolume(u8),
        Other(&'a str),
    }
}
mod settings {
    // Distinct stand-ins. setting_writes.py checks that the product constants are distinct.
    pub mod keys {
        pub const WIFI_ENABLED: &str = "w";
        pub const BLUETOOTH_ENABLED: &str = "b";
        pub const AUDIO_MUTED: &str = "m";
        pub const DISPLAY_BRIGHTNESS: &str = "d";
        pub const AUDIO_VOLUME: &str = "v";
        pub const RADIO_AIRPLANE: &str = "a";
    }
}
#[path = "@KERNEL@"]
mod setting_write;

use access::{operation_admission::OperationAdmission, Access};
use services::ServiceRequest as R;
use setting_write::{WriteCommand, WriteOrigin};

const KEYS: [&str; 7] = ["w", "b", "m", "d", "v", "a", "x"];

#[kani::proof]
#[kani::unwind(4)]
fn a_write_is_built_from_its_checked_key() {
    let which: usize = kani::any();
    kani::assume(which < KEYS.len());
    let key = KEYS[which];
    let tokens: bool = kani::any();
    let allowed: bool = kani::any();
    let air: bool = kani::any();
    let restore: bool = kani::any();
    let retained: bool = kani::any();
    let live: bool = kani::any();
    let airplane: bool = kani::any();
    let on: bool = kani::any();
    let value: u8 = kani::any();
    let access = Access {
        tokens,
        key: allowed,
        air,
        asked: key,
        foreign: Cell::new(false),
        rechecks: Cell::new(0),
    };
    let origin = if restore {
        WriteOrigin::restore()
    } else {
        WriteOrigin::user(retained.then_some(OperationAdmission { live }), airplane)
    };
    let air_ok = !airplane || if which == 5 { allowed } else { air };
    let current = if retained { tokens && live } else { !tokens };
    let admitted = restore || (allowed && air_ok && current);
    assert!(
        origin.admits(&access, key) == admitted,
        "setting write admission disagrees with live authority"
    );
    let switch = if kani::any() {
        WriteCommand::switch(&access, key, on, &origin).map(WriteCommand::take)
    } else {
        None
    };
    let percent = if kani::any() {
        WriteCommand::percent(&access, key, value, &origin).map(WriteCommand::take)
    } else {
        None
    };
    assert!(
        switch.is_none() || (admitted && which < 3),
        "setting write issued without live authority"
    );
    assert!(
        percent.is_none() || (admitted && (which == 3 || which == 4)),
        "setting write issued without live authority"
    );
    let expected = match which {
        0 => Some(R::WifiEnabled(on)),
        1 => Some(R::BluetoothEnabled(on)),
        2 => Some(R::AudioMuted(on)),
        3 => Some(R::DisplayBrightness(value)),
        4 => Some(R::AudioVolume(value)),
        _ => None,
    };
    assert!(
        switch.is_none() || switch == expected,
        "setting write does not match its checked key"
    );
    assert!(
        percent.is_none() || percent == expected,
        "setting write does not match its checked key"
    );
    assert!(!access.foreign.get(), "setting write checked another gate");
}

#[kani::proof]
#[kani::unwind(4)]
fn an_admitted_origin_yields_its_write() {
    let which: usize = kani::any();
    kani::assume(which < 5);
    let key = KEYS[which];
    let access = Access {
        tokens: kani::any(),
        key: kani::any(),
        air: kani::any(),
        asked: key,
        foreign: Cell::new(false),
        rechecks: Cell::new(0),
    };
    let origin = if kani::any() {
        WriteOrigin::restore()
    } else {
        WriteOrigin::user(
            kani::any::<bool>().then_some(OperationAdmission { live: kani::any() }),
            kani::any(),
        )
    };
    let admitted = origin.admits(&access, key);
    let issued = if which < 3 {
        WriteCommand::switch(&access, key, true, &origin).is_some()
    } else {
        WriteCommand::percent(&access, key, 1, &origin).is_some()
    };
    assert!(issued == admitted, "an admitted setting write was withheld");
}

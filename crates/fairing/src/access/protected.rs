//! Application-owned permission values with live framework-owned admission.
//!
//! ```
//! use fairing::access::{Permission, PermissionKey, PermissionBound, Protected};
//! #[derive(Debug, PartialEq)]
//! struct App;
//! const VIEW: PermissionKey<App> = PermissionKey::new("results.view");
//! let element = Protected::new(VIEW, fairing::screen("results", |ui, _| {
//!     ui.label("Results");
//! }));
//! assert!(element.required_permission() == VIEW);
//! assert_eq!(element.permission().gate().as_str(), "results.view");
//! ```
//!
//! Untyped declarations cannot enter protected registration:
//! ```compile_fail
//! fn register(shell: &mut fairing::shell::ProtectedShell) {
//!     shell.add(fairing::action("unguarded", |_| {}));
//! }
//! ```
//! Missing permission mappings fail compilation:
//! ```compile_fail
//! #[derive(Clone, Copy)]
//! struct Missing;
//! let _ = fairing::access::Protected::new(Missing, ());
//! ```
//! There is no mutable legacy-shell escape:
//! ```compile_fail
//! fn escape(shell: &mut fairing::shell::ProtectedShell) -> &mut fairing::Shell {
//!     &mut shell.inner
//! }
//! ```
//! Bindings contain no writable cached authorization:
//! ```compile_fail
//! fn forge<P: fairing::access::PermissionValue>(binding: &mut fairing::access::PermissionBinding<P>) {
//!     binding.allowed = true;
//! }
//! ```

use super::{Gate, Visibility};
use crate::screen::{Cx, Decl, ScreenSource};

#[cfg(test)]
#[path = "protected_tests.rs"]
mod tests;

/// Optional client-side mapping. Protected APIs only accept [`PermissionValue`].
/// Mapping a custom enum is the host’s responsibility, before registration.
///
/// Implement this for a small enum or value struct. Different values of the same
/// type may name different grants. Role expansion belongs to the issuer. This
/// metadata mapping must be deterministic and side-effect-free; it cannot grant
/// authority. Values with the same identifier intentionally share a requirement.
pub trait Permission: Copy + 'static {
    /// Normalize this value to the issuer's grant catalog. Called when binding the
    /// value, not as a user-defined authorization decision.
    fn gate(self) -> Gate;
}

/// Optional client-side metadata. Fairing never invokes this getter on a
/// registered payload. Pass a [`PermissionKey`] directly to the registration API.
///
/// The method is mandatory and has no default allow. It must be a side-effect-free
/// metadata lookup. Registered screens keep a fixed requirement until replacement;
/// element trees additionally detect a changed value between prepare and paint.
/// For registered payloads, Fairing evaluates admission against the token state
/// observed during dispatch.
pub trait PermissionBound {
    /// The application's enum or value struct, not a Fairing role vocabulary.
    type Required: Permission;
    /// Declare the permission required by this element.
    fn required_permission(&self) -> Self::Required;
}

/// A permission accepted by Fairing. Only library-owned keys implement this trait.
/// Application implementations of [`Permission`] are host-side converters only.
///
/// ```compile_fail
/// #[derive(Clone,Copy)]
/// struct Dynamic;
/// impl fairing::access::Permission for Dynamic {
///     fn gate(self) -> fairing::Gate { fairing::Gate::borrowed("dynamic") }
/// }
/// impl fairing::access::PermissionValue for Dynamic {}
/// ```
pub trait PermissionValue: Permission + key_seal::Key {
    /// Read the static key without calling a client implementation.
    fn grant(self) -> Gate;
}
mod key_seal {
    pub trait Key {}
}

/// Declarative permission. The domain separates unrelated trees at compile time.
/// The issuer still decides which grant names to publish.
#[derive(PartialEq, Eq)]
pub struct PermissionKey<D: 'static> {
    name: &'static str,
    domain: std::marker::PhantomData<fn() -> D>,
}
impl<D> Copy for PermissionKey<D> {}
impl<D> Clone for PermissionKey<D> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<D> PermissionKey<D> {
    /// Declare a static grant name. This does not issue a grant.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            domain: std::marker::PhantomData,
        }
    }
}
impl<D> key_seal::Key for PermissionKey<D> {}
impl<D> PermissionValue for PermissionKey<D> {
    fn grant(self) -> Gate {
        Gate::borrowed(self.name)
    }
}
impl<D> Permission for PermissionKey<D> {
    fn gate(self) -> Gate {
        Gate::borrowed(self.name)
    }
}

/// An immutable permission value and normalized identifier, without cached authority.
pub struct PermissionBinding<P: PermissionValue> {
    required: P,
    gate: Gate,
}

impl<P: PermissionValue> PermissionBinding<P> {
    /// Bind metadata. No permission is granted or authorization result retained.
    pub fn new(required: P) -> Self {
        Self {
            gate: required.grant(),
            required,
        }
    }

    /// The application-owned permission value.
    #[must_use]
    pub fn required_permission(&self) -> P {
        self.required
    }

    /// The immutable normalized grant identifier, without per-call allocation.
    #[must_use]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    pub(super) fn into_gate(self) -> Gate {
        self.gate
    }

    /// Observe the calling context's current token and narrowing policy.
    #[must_use]
    pub fn allows(&self, cx: &Cx<'_>) -> bool {
        cx.token_mode() && cx.allows_gate(&self.gate)
    }

    /// Pair one operation with this immutable requirement. Only execution checks access.
    pub fn bind_once<F, R>(&self, operation: F) -> AuthorizedFnOnce<'_, F>
    where
        F: FnOnce(&mut Cx<'_>) -> R,
    {
        AuthorizedFnOnce {
            gate: &self.gate,
            operation,
        }
    }
}

protected_contract! { carrier
/// One operation and its requirement. No stored authorization result.
/// Only the kernel can consume the operation, with the current calling context.
///
/// ```compile_fail,E0382
/// use fairing::{Cx, access::AuthorizedFnOnce};
/// fn twice<F: FnOnce(&mut Cx<'_>)>(op: AuthorizedFnOnce<'_, F>, cx: &mut Cx<'_>) {
///     op.execute(cx);
///     op.execute(cx);
/// }
/// ```
/// ```compile_fail,E0616
/// use fairing::access::AuthorizedFnOnce;
/// fn take<F>(op: AuthorizedFnOnce<'_, F>) -> F { op.operation }
/// ```
#[must_use]
pub struct AuthorizedFnOnce<'a, F> : F {
    gate: &'a Gate,
    operation: F,
}
}
impl<F> AuthorizedFnOnce<'_, F> {
    /// Recheck the current session, exact gate and inherited requirements.
    /// Denial drops the operation without entering its body.
    pub fn execute<R>(self, cx: &mut Cx<'_>) -> Option<R>
    where
        F: FnOnce(&mut Cx<'_>) -> R,
    {
        super::invoke_gate(self.gate, cx, self.operation)
    }
}

protected_contract! { carrier
/// An element and its mandatory permission binding. The body cannot be extracted.
#[must_use]
pub struct Protected<P: PermissionValue, T> : T {
    binding: PermissionBinding<P>,
    body: T,
}
}

impl<P: PermissionValue, T> Protected<P, T> {
    /// Declare a requirement. This constructor never grants or tests a permission.
    pub fn new(required: P, body: T) -> Self {
        Self {
            binding: PermissionBinding::new(required),
            body,
        }
    }

    /// Inspect the immutable binding. It contains metadata, not a reusable permit.
    #[must_use]
    pub fn permission(&self) -> &PermissionBinding<P> {
        &self.binding
    }

    /// Execute a callable element with a new check on every call.
    pub fn run<R>(&mut self, cx: &mut Cx<'_>) -> Option<R>
    where
        T: FnMut(&mut Cx<'_>) -> R,
    {
        self.binding.bind_once(&mut self.body).execute(cx)
    }

    /// Render a callable element with a new check on every call.
    pub fn render<R>(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>) -> Option<R>
    where
        T: FnMut(&mut egui::Ui, &mut Cx<'_>) -> R,
    {
        self.binding.bind_once(|cx| (self.body)(ui, cx)).execute(cx)
    }
}

impl<P: PermissionValue, T> PermissionBound for Protected<P, T> {
    type Required = P;
    fn required_permission(&self) -> P {
        self.binding.required_permission()
    }
}

/// A framework declaration that can be registered with a typed requirement.
///
/// Sealed to the built-in screen/action/status/nav/tile declaration types.
pub trait ProtectedDeclaration: sealed::Declaration {}

pub(crate) mod sealed {
    use super::{Decl, PermissionBinding, PermissionValue};
    pub trait Declaration {
        fn protect<P: PermissionValue>(self, binding: PermissionBinding<P>) -> Decl;
    }
}

impl<P: PermissionValue, T: ProtectedDeclaration> Protected<P, T> {
    pub(crate) fn into_decl(self) -> Decl {
        sealed::Declaration::protect(self.body, self.binding)
    }
}

protected_contract! { declaration crate::screen::ScreenDecl {
    fn protect<P: PermissionValue>(mut self, binding: PermissionBinding<P>) -> Decl {
        self.gate = Some(binding.gate().clone());
        self.visibility = Visibility::Hidden;
        self.source = match self.source {
            ScreenSource::Resident(body) => {
                ScreenSource::Resident(body.map(|body| body.required(binding)))
            }
            ScreenSource::Factory(factory) => ScreenSource::Factory(factory.required(binding)),
        };
        Decl::Screen(self)
    }
}
}

protected_contract!(declaration crate::screen::ActionDecl => Action, run, visibility);

protected_contract!(declaration crate::chrome::StatusItemDecl => StatusItem, ui);

protected_contract!(declaration crate::chrome::NavItemDecl => NavItem, ui);

#[cfg(feature = "overlay")]
protected_contract! { declaration crate::overlay::TileDecl {
    fn protect<P: PermissionValue>(self, binding: PermissionBinding<P>) -> Decl {
        Decl::Tile(self.protect_panel(binding))
    }
}}

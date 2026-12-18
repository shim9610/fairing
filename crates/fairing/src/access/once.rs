//! Application actions define only the body. Fairing owns the execution method.
use super::{AuthorizedFnOnce, PermissionBinding, PermissionValue};
use crate::Cx;

/// An application-defined operation. The framework supplies the bound action
/// and scoped context together, only inside the admitted callback.
///
/// ```
/// use fairing::access::{AdmittedOnce, OnceAction, PermissionBinding, PermissionKey};
/// struct Read(u32);
/// impl OnceAction for Read {
///     type Output = u32;
///     fn perform(call: AdmittedOnce<'_, '_, Self>) -> u32 {
///         let (read, _cx) = call.into_parts();
///         read.0
///     }
/// }
/// # #[derive(PartialEq)] struct Domain;
/// let binding = PermissionBinding::new(PermissionKey::<Domain>::new("read"));
/// let pending = binding.bind_action(Read(7));
/// ```
pub trait OnceAction: Sized {
    /// Result available only on admission.
    type Output;
    /// Application code runs within the current authorization scope.
    fn perform(call: AdmittedOnce<'_, '_, Self>) -> Self::Output;
}

/// A single admitted operation, scoped to a borrowed context.
/// No public constructor, clone, or independent execution authority.
pub struct AdmittedOnce<'a, 'cx, T> {
    action: T,
    cx: &'a mut Cx<'cx>,
}

impl<'a, 'cx, T> AdmittedOnce<'a, 'cx, T> {
    /// Consume this invocation to access application data and the scoped context.
    pub fn into_parts(self) -> (T, &'a mut Cx<'cx>) {
        (self.action, self.cx)
    }
}

impl<P: PermissionValue> PermissionBinding<P> {
    /// Bind a custom body without delegating the permission check to its author.
    pub fn bind_action<T: OnceAction>(
        &self,
        action: T,
    ) -> AuthorizedFnOnce<'_, impl FnOnce(&mut Cx<'_>) -> T::Output> {
        self.bind_once(move |cx| T::perform(AdmittedOnce { action, cx }))
    }
}

"""Bind the actual sealed receiver, approval type, and dispatch to a Kani client."""
from pathlib import Path
import re
from validation import require

SOURCE = Path(__file__).resolve().parents[1] / 'crates/fairing-widgets/src/kernel.rs'

CLIENT = """
mod egui { pub struct Ui(pub u16); pub struct Response; }
struct WidgetCx<'a> { calls: &'a mut u8, security: controls::SecurityContext<'a> }
mod controls {
    use super::egui;
    fn denied(_: &egui::Ui) -> egui::Response { egui::Response }
    use std::cell::Cell;
    thread_local! { static LIVE: Cell<bool> = const { Cell::new(false) }; }
    thread_local! {
        static CHECKING: Cell<bool> = const { Cell::new(false) };
        static BOUND: Policy<'static> = const { Policy { check: &|| LIVE.get() } };
        static PARENT: Cell<bool> = const { Cell::new(true) };
        static ACTIVE: Cell<bool> = const { Cell::new(true) };
    }
    struct TestScope;
    static POLICY: TestScope = TestScope;
    impl TestScope {
        fn is_set(&self) -> bool { ACTIVE.get() }
        fn with<R>(&self, f: impl FnOnce(&Scope<'_>) -> R) -> R {
            let ancestor = Policy::new(&|| PARENT.get());
            let root = Scope {policy: &ancestor, parent: None};
            BOUND.with(|policy| f(&Scope {policy, parent: Some(&root)}))
        }
    }
    @KERNEL@
    #[kani::proof]
    #[kani::unwind(4)]
    fn scoped_operation_rechecks_live_ancestors() {
        let active:bool=kani::any();
        ACTIVE.set(active);
        let calls=Cell::new(0u8);
        let mut entered=0u8;
        for _ in 0..2 {
            let child:bool=kani::any();
            let parent:bool=kani::any();
            LIVE.set(child);
            PARENT.set(parent);
            let value:u64=kani::any();
            let result=scoped(Callback::new(|v:u64|{calls.set(calls.get()+1); v}),value);
            let expected=!active || (child && parent);
            let pair=scoped2(Callback::new(|a:u64,b:u8| {calls.set(calls.get()+1); (a,b)}),value,2);
            let triple=scoped3(Callback::new(|a:u64,b:u8,c:u8| {calls.set(calls.get()+1); (a,b,c)}),value,2,3);
            assert_eq!(pair,expected.then_some((value,2)),"pair scope decision diverged");
            assert_eq!(triple,expected.then_some((value,2,3)),"triple scope decision diverged");
            entered+=3*u8::from(expected);
            assert_eq!(result,expected.then_some(value),"scope decision diverged");
            assert_eq!(calls.get(),entered,"scope entry count diverged");
        }
    }
    #[kani::proof]
    #[kani::unwind(4)]
    fn layout_callback_rechecks_each_call() {
        let allow: bool = kani::any();
        let parent: bool = kani::any();
        let mut hits = 0u8;
        BOUND.with(|policy| {
            let security = policy.context().security();
            PARENT.set(parent);
            LIVE.set(allow);
            let mut op = Callback::new(|x:u8,y:u8,z:u8| { hits += 1; (x,y,z) });
            let first = op.by_mut().call3(security,1,2,3);
            LIVE.set(false);
            assert!(op.by_mut().call3(security,4,5,6).is_none(), "revoked layout callback executed");
            assert_eq!(first, (allow && parent).then_some((1,2,3)));
            assert_eq!(hits,u8::from(allow && parent));
            assert!(Callback::new(|_:u8| 1).call1(security,0).is_none());
            assert!(Callback::new(|_:u8,_:u8| 1).call2(security,0,1).is_none());
        });
    }
    #[kani::proof]
    #[kani::unwind(4)]
    fn authority_requires_the_current_scope_and_both_decisions() {
        let inner: bool = kani::any();
        let parent: bool = kani::any();
        let check = || inner;
        let outer = || parent;
        let a = Policy::new(&check);
        let b = Policy::new(&outer);
        let root = Scope {policy: &b, parent: None};
        let child = Scope {policy: &a, parent: Some(&root)};
        assert!(!admits(a.context().security(), None), "absent scope must deny");
        assert!(!admits(b.context().security(), Some(&child)), "wrong policy must deny");
        assert_eq!(admits(a.context().security(), Some(&child)), inner && parent, "ancestor must authorize");
        assert_eq!(admits(SecurityContext::public(), Some(&child)), inner && parent);
        assert!(admits(SecurityContext::public(), None));
        ACTIVE.set(false);
        assert!(dispatch(a.context().security(), Probe(0), |_| ()).is_none(), "missing scope reached execution");
        CHECKING.set(true);
        assert!(!allowed(SecurityContext::public()), "reentry must deny");
    }
    struct Probe(u16);
    impl sealed::Sealed for Probe {}
    impl ControlOutput for Option<u16> {
        fn denied(_: egui::Response) -> Self { None }
    }
    impl Control for Probe {
        type Output = Option<u16>;
        fn render(approval: Approved<Self, Frame<'_, '_, '_>>) -> Self::Output {
            let (p, ui, cx) = approval.into_frame();
            ui.0 = p.0;
            *cx.calls += 1;
            Some(p.0)
        }
    }
    #[kani::proof]
    #[kani::unwind(4)]
    fn control_rechecks_and_consumes_the_exact_frame() {
        let a: bool = kani::any();
        let b: bool = kani::any();
        let first: u16 = kani::any();
        let second: u16 = kani::any();
        let start: u16 = kani::any();
        let mut ui = egui::Ui(start);
        let mut calls = 0u8;
        let parent_first: bool = kani::any();
        let parent_next: bool = kani::any();
        BOUND.with(|policy| {
            let security = policy.context().security();
            PARENT.set(parent_first);
            LIVE.set(a);
            let a = a && parent_first;
            let left = show(Probe(first), &mut ui, &mut crate::WidgetCx {calls: &mut calls, security});
            assert_eq!(calls, u8::from(a), "control entry count diverged from live grants");
            assert_eq!(left, a.then_some(first));
            assert_eq!(ui.0, left.unwrap_or(start));
            PARENT.set(parent_next);
            LIVE.set(b);
            let b = b && parent_next;
            let right = show(Probe(second), &mut ui, &mut crate::WidgetCx {calls: &mut calls, security});
            assert_eq!(calls, u8::from(a) + u8::from(b));
            assert_eq!(right, b.then_some(second));
            assert_eq!(ui.0, right.or(left).unwrap_or(start));
        });
    }
    #[kani::proof]
    #[kani::unwind(4)]
    fn widget_rechecks_and_consumes_the_exact_invocation() {
        let mut calls = 0u8;
        let mut last = None;
        let a: bool = kani::any();
        let b: bool = kani::any();
        let first: u16 = kani::any();
        let second: u16 = kani::any();
        let parent_first: bool = kani::any();
        let parent_next: bool = kani::any();
        BOUND.with(|policy| {
            let security = policy.context().security();
            PARENT.set(parent_first);
            LIVE.set(a);
            let a = a && parent_first;
            let left = dispatch(security, Probe(first), |p| { calls += 1; last = Some(p.0); p.0 });
            PARENT.set(parent_next);
            LIVE.set(b);
            let b = b && parent_next;
            let right = dispatch(security, Probe(second), |p| { calls += 1; last = Some(p.0); p.0 });
            assert_eq!(calls, u8::from(a) + u8::from(b), "widget entry count diverged from live grants");
            assert_eq!(left, a.then_some(first));
            assert_eq!(right, b.then_some(second));
            assert_eq!(last, right.or(left));
        });
    }
}
"""

def generate():
    text = SOURCE.read_text()
    policy = text[text.index("pub struct Policy<"):text.index('scoped_tls_hkt::')]+text[text.index('struct Reset;'):text.index('mod sealed {')]
    types = text[text.index('mod sealed {'):text.index('impl<T: FairingElement>')]
    dispatch = text[text.index('fn approve<'):text.index('// No UI registration')]
    return CLIENT.replace('@KERNEL@', policy + types + dispatch)


def check(out, execute):
    source = generate()
    faults = {
        'layout-revocation': ('dispatch(security, self, |op| (op.0)(a, b, c))',
                              'Some((self.0)(a, b, c))', 'revoked layout callback executed'),
        'scope-pair-bypass': ('callback.call2(scope.policy.context().security(), arg, b)',
                              'Some((callback.0)(arg,b))', 'pair scope decision diverged'),
        'scope-triple-bypass': ('callback.call3(scope.policy.context().security(), arg, b, c)',
                              'Some((callback.0)(arg,b,c))', 'triple scope decision diverged'),
        'scope-reentry': ('if CHECKING.replace(true)', 'if false', 'reentry must deny'),
        'scope-absent': ('if !scope.is_some_and', 'if scope.is_some() && !scope.is_some_and', 'absent scope must deny'),
        'scope-swapped': ('std::ptr::eq(current.policy, required)', 'true', 'wrong policy must deny'),
        'scope-parent': ('cursor = current.parent;', 'cursor = None;', 'ancestor must authorize'),
    }
    for name, code in [('widget', source), ('widget-bypass', source.replace('if !allowed(security)', 'if false')),
                       *((k, source.replace(old, new)) for k, (old, new, _) in faults.items())]:
        path = out / (name + '.rs')
        path.write_text(code)
        result = execute(path)
        log = result.stdout + result.stderr
        if name == 'widget':
            require(not result.returncode and log.count('VERIFICATION:- SUCCESSFUL') == 5, log[-2000:])
        elif name in faults:
            require(result.returncode and re.search(
                r'Status: FAILURE\n\s*- Description: "*' + re.escape(faults[name][2]), log),
                name + ' did not fail its security assertion: ' + log[-900:])
        else:
            require(result.returncode and 'control entry count diverged from live grants' in log and re.search(
                r'Status: FAILURE\n\s*- Description: "*widget entry count diverged from live grants"*(?:\n|$)', log),
                'Widget fault was not rejected by the expected assertion: ' + log[-1000:])

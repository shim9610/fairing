"""Bind the actual sealed receiver, approval type, and dispatch to a Kani client."""
from pathlib import Path
import re
from validation import require

SOURCE = Path(__file__).resolve().parents[1] / 'crates/fairing-widgets/src/kernel.rs'

CLIENT = """
mod egui { pub struct Ui(pub u16); pub struct Response; }
struct WidgetCx<'a>(&'a mut u8);
mod controls {
    use super::egui;
    fn denied(_: &egui::Ui) -> egui::Response { egui::Response }
    use std::cell::Cell;
    thread_local! { static LIVE: Cell<bool> = const { Cell::new(false) }; }
    fn allowed() -> bool { LIVE.get() }
    @KERNEL@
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
            *cx.0 += 1;
            Some(p.0)
        }
    }
    #[kani::proof]
    fn control_rechecks_and_consumes_the_exact_frame() {
        let a: bool = kani::any();
        let b: bool = kani::any();
        let first: u16 = kani::any();
        let second: u16 = kani::any();
        let start: u16 = kani::any();
        let mut ui = egui::Ui(start);
        let mut calls = 0u8;
        LIVE.set(a);
        let left = show(Probe(first), &mut ui, &mut crate::WidgetCx(&mut calls));
        assert_eq!(calls, u8::from(a), "control entry count diverged from live grants");
        assert_eq!(left, a.then_some(first));
        assert_eq!(ui.0, left.unwrap_or(start));
        LIVE.set(b);
        let right = show(Probe(second), &mut ui, &mut crate::WidgetCx(&mut calls));
        assert_eq!(calls, u8::from(a) + u8::from(b));
        assert_eq!(right, b.then_some(second));
        assert_eq!(ui.0, right.or(left).unwrap_or(start));
    }
    #[kani::proof]
    fn widget_rechecks_and_consumes_the_exact_invocation() {
        let mut calls = 0u8;
        let mut last = None;
        let a: bool = kani::any();
        let b: bool = kani::any();
        let first: u16 = kani::any();
        let second: u16 = kani::any();
        LIVE.set(a);
        let left = dispatch(Probe(first), |p| { calls += 1; last = Some(p.0); p.0 });
        LIVE.set(b);
        let right = dispatch(Probe(second), |p| { calls += 1; last = Some(p.0); p.0 });
        assert_eq!(calls, u8::from(a) + u8::from(b), "widget entry count diverged from live grants");
        assert_eq!(left, a.then_some(first));
        assert_eq!(right, b.then_some(second));
        assert_eq!(last, right.or(left));
    }
}
"""

def generate():
    text = SOURCE.read_text()
    types = text[text.index('mod sealed {'):text.index('impl<T: FairingElement>')]
    dispatch = text[text.index('fn approve<'):text.index('// No UI registration')]
    return CLIENT.replace('@KERNEL@', types + dispatch)


def check(out, execute):
    source = generate()
    for name, code in [('widget', source), ('widget-bypass', source.replace('if !allowed()', 'if false'))]:
        path = out / (name + '.rs')
        path.write_text(code)
        result = execute(path)
        log = result.stdout + result.stderr
        if name == 'widget':
            require(not result.returncode and log.count('VERIFICATION:- SUCCESSFUL') == 2, log[-2000:])
        else:
            require(result.returncode and 'control entry count diverged from live grants' in log and re.search(
                r'Status: FAILURE\n\s*- Description: "*widget entry count diverged from live grants"*(?:\n|$)', log),
                'Widget fault was not rejected by the expected assertion: ' + log[-1000:])

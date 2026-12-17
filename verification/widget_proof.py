"""Bind the actual sealed receiver, approval type, and dispatch to a Kani client."""
from pathlib import Path
import re
from validation import require

SOURCE = Path(__file__).resolve().parents[1] / 'crates/fairing-widgets/src/kernel.rs'

CLIENT = """
mod controls {
    use std::cell::Cell;
    thread_local! { static LIVE: Cell<bool> = const { Cell::new(false) }; }
    fn allowed() -> bool { LIVE.get() }
    @KERNEL@
    struct Probe(u16);
    impl sealed::Sealed for Probe {}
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
    dispatch = text[text.index('pub(crate) fn dispatch'):text.index('// No UI registration')]
    return CLIENT.replace('@KERNEL@', types + dispatch)


def check(out, execute):
    source = generate()
    for name, code in [('widget', source), ('widget-bypass', source.replace('if !allowed()', 'if false'))]:
        path = out / (name + '.rs')
        path.write_text(code)
        result = execute(path)
        log = result.stdout + result.stderr
        if name == 'widget':
            require(not result.returncode and 'VERIFICATION:- SUCCESSFUL' in log, log[-2000:])
        else:
            require(result.returncode and re.search(
                r'Status: FAILURE\n\s*- Description: "*widget entry count diverged from live grants"*(?:\n|$)', log),
                'Widget fault was not rejected by the expected assertion: ' + log[-1000:])

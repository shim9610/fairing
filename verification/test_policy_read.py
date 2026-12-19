"""Compile isolated mutations of the widget kernel and require the policy-read
and forwarded-parameter proofs to reject each one."""
from types import SimpleNamespace

import effect_gate
import responsibility
import widget_gate
from mediation import require
from test_credential_writes import run

FILE = 'crates/fairing-widgets/src/kernel.rs'
KERNEL = 'fairing_widgets::kernel::'
SCOPE = KERNEL + "_::<impl kernel::POLICY<'static>>::"
READ = """        if !(current.policy.check)() {
            return false;
        }"""
# label: (file, old text or None to append, new text)
CASES = {
    'policy answer ignored': (FILE, READ, '        let _ = (current.policy.check)();'),
    'refusal continues and approval denies': (FILE, READ, READ.replace('if !(', 'if (')),
    'predicate called by a second reader': (FILE, None, """
#[allow(dead_code)]
fn peek(policy: &Policy<'_>) -> bool {
    (policy.check)()
}
"""),
    'policy built outside its constructor': (FILE, None, """
#[allow(dead_code)]
fn replaced<'a>(check: &'a dyn Fn() -> bool) -> Policy<'a> {
    Policy { check }
}
"""),
    'scope entered with a callable from elsewhere': (FILE, None, """
#[allow(dead_code)]
fn relay<R>(scope: &Scope<'_>, run: impl FnOnce() -> R) -> R {
    POLICY.set(scope, run)
}
"""),
}


def check(data):
    """The predicate is read as one decision, and the scope helpers run only closures written by their callers."""
    hidden = responsibility.hidden_types('all')
    require(KERNEL + 'POLICY' in hidden and KERNEL + 'Policy' not in hidden, 'scope type can be named outside')
    bodies = {crate['crate'] + '::' + body['id']: body for crate in data for body in crate['bodies']}
    gaps = [{'kind': 'unresolved-dispatch', 'body': KERNEL + 'admits', 'block': block['block']}
            for block in bodies[KERNEL + 'admits']['blocks'] if block.get('callable_trait')]
    gaps += [{'kind': 'callable-storage', 'field': KERNEL + 'Policy::check'},
             {'kind': 'unbound-capability', 'type': KERNEL + 'Policy'}]
    left, proved = widget_gate.policy_read(data[1], gaps)
    require(not left and len(proved) == 3, 'policy read not covered')
    for name in (SCOPE + 'set', SCOPE + 'with'):
        block, = [b for b in bodies[name]['blocks'] if b.get('callable_trait')]
        require(effect_gate.forwarded(name, block, bodies, hidden) == effect_gate.FORWARDED,
                'scope helper runs a callable from elsewhere: ' + name.rsplit('::', 1)[1])
    return proved + [SCOPE + 'set', SCOPE + 'with']


if __name__ == '__main__':
    run(SimpleNamespace(check=check), CASES, FILE, 5, whole=True)

#!/usr/bin/env python3
"""The files the protected-callback receipts depend on. The wiring itself is checked on compiled bodies in compiled_bindings.py."""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

def inputs():
    return [ROOT / path for path in [
        'crates/fairing/src/access/protected.rs',
        'crates/fairing/src/access/protected_dispatch.rs',
        'crates/fairing/src/access/protected_tests.rs',
        'crates/fairing/src/access/mod.rs',
        'crates/fairing/src/access/session.rs',
        'crates/fairing/src/screen/cx.rs',
        'crates/fairing/src/shell/protected.rs',
        'crates/fairing/src/shell/builder.rs',
        'crates/fairing/src/overlay/tiles.rs',
        'crates/fairing/src/elements.rs', 'crates/fairing/src/elements/dispatch.rs',
        'crates/fairing/src/elements/tests.rs', 'crates/fairing/src/access/mediation.rs', 'crates/fairing/src/access/mediation/contract.rs',
        'crates/fairing/src/access/mediation/execution.rs', 'crates/fairing/src/elements/layout_token.rs',
        'crates/fairing/src/access/mediation/declared.rs', 'crates/fairing/src/access/mediation/element.rs',
        'crates/fairing/tests/permission_values.rs',
        'verification/kani_protected.rs', 'verification/verus/protected.py',
        'verification/protected_bindings.py', 'verification/proofs.py',
        'verification/src/typed_callbacks.rs',
        'verification/proof_obligations.py',
    ]]

def audit():
    """No text is matched here any more; the receipt records that."""
    return {}

if __name__ == '__main__':
    print(audit())

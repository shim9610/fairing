#!/usr/bin/env python3
"""The files the session receipts depend on. The wiring itself is checked on compiled bodies in compiled_bindings.py."""
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]

def inputs():
    return [ROOT / path for path in [
        'crates/fairing/src/access/session_rules.rs', 'crates/fairing/src/access/session_shared.rs',
        'crates/fairing/src/access/session.rs', 'crates/fairing/src/access/mod.rs',
        'crates/fairing/src/access/mediation.rs', 'crates/fairing/src/access/operation_admission.rs',
        'crates/fairing/src/access/credential_kernel.rs',
        'crates/fairing/src/screen/cx.rs',
        'crates/fairing/src/access/auth.rs', 'crates/fairing/src/access/rules.rs', 'crates/fairing/src/config.rs',
        'crates/fairing/src/shell/authentication.rs', 'crates/fairing/src/shell/navigation.rs',
        'crates/fairing/src/shell/settings_dispatch.rs', 'crates/fairing/src/shell/background.rs', 'crates/fairing/src/shell/update.rs',
        'crates/fairing/src/shell/mod.rs', 'crates/fairing/src/shell/builder.rs',
        'verification/kani_access.rs', 'verification/kani_session.rs', 'verification/verus/access.py', 'verification/verus/session.py', 'verification/proofs.py', 'verification/proof_obligations.py',
        'verification/session_bindings.py', 'verification/src/session_publication.rs',
        'verification/src/sessions.rs', 'crates/fairing/tests/session_tokens.rs',
        'crates/fairing/tests/timing_access_regressions.rs', 'verification/controls.py',
    ]]

def audit():
    """No text is matched here any more; the receipt records that."""
    return {}

if __name__ == '__main__':
    print(audit())

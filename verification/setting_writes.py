#!/usr/bin/env python3
"""Prove the setting-write kernel on its production source and bind its compiled callers.

Kani compiles shell/setting_write.rs unchanged. A write must be issued exactly
when the live session admits its origin, and must be the backend call of the
key that was checked. Each injected fault must fail a named assertion.
The MIR check then confines the callers: the gate-free origin to
restore_settings, and backend submission to commands built by the kernel.
"""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re

from validation import require

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'crates/fairing/src/shell/setting_write.rs'
MODEL = Path(__file__).with_name('setting_write_model.rs')
OUT = ROOT / 'target/assurance/setting-write'
STATUS = 'production-setting-write-kernel-verified'
INPUTS = ('crates/fairing/src/shell/setting_write.rs', 'crates/fairing/src/settings/mod.rs',
          'verification/setting_write_model.rs', 'verification/setting_writes.py', 'verification/tools.json')
PROOF = 'setting-write-kernel'
KEYS = ('WIFI_ENABLED', 'BLUETOOTH_ENABLED', 'AUDIO_MUTED', 'DISPLAY_BRIGHTNESS', 'AUDIO_VOLUME', 'RADIO_AIRPLANE')
ASSERTIONS = ('setting write admission disagrees with live authority',
              'setting write issued without live authority',
              'setting write does not match its checked key',
              'setting write checked another gate',
              'an admitted setting write was withheld')
ISSUE = 'origin.admits(access, key).then_some(Self(request))'
# label: (production text, replacement, occurrences). Each must compile and fail an assertion above.
MUTANTS = {
    'key gate dropped': ('access.allows_name(key)\n                    && (!*airplane', '(!*airplane', 1),
    'airplane gate dropped': ('(!*airplane || access.allows_name(keys::RADIO_AIRPLANE))', 'true', 1),
    'airplane gate inverted': ('(!*airplane ||', '(*airplane ||', 1),
    'retained admission ignored': ('Some(admission) => access.still_allows_operation(admission),', 'Some(_) => true,', 1),
    'token mode without admission': ('None => !access.uses_session_tokens(),', 'None => true,', 1),
    'legacy answer in token mode': ('Some(admission) => access.still_allows_operation(admission),',
                                    'Some(_) => access.uses_session_tokens(),', 1),
    'another gate checked': ('access.allows_name(key)\n                    && (!*airplane',
                             'access.allows_name(keys::AUDIO_MUTED)\n                    && (!*airplane', 1),
    'user treated as restore': ('Source::Restore => true,', 'Source::Restore | Source::User { .. } => true,\n            #[allow(unreachable_patterns)]', 1),
    'restore refused': ('Source::Restore => true,', 'Source::Restore => false,', 1),
    'write issued unchecked': (ISSUE, 'Some(Self(request))', 2),
    'write issued on refusal': (ISSUE, '(!origin.admits(access, key)).then_some(Self(request))', 2),
    'write checks another key': (ISSUE, 'origin.admits(access, keys::AUDIO_MUTED).then_some(Self(request))', 2),
    'wifi switches bluetooth': ('keys::WIFI_ENABLED => ServiceRequest::WifiEnabled(on)',
                                'keys::WIFI_ENABLED => ServiceRequest::BluetoothEnabled(on)', 1),
    'mute inverted': ('ServiceRequest::AudioMuted(on)', 'ServiceRequest::AudioMuted(!on)', 1),
    'volume sets brightness': ('keys::AUDIO_VOLUME => ServiceRequest::AudioVolume(value)',
                               'keys::AUDIO_VOLUME => ServiceRequest::DisplayBrightness(value)', 1),
    'brightness value replaced': ('ServiceRequest::DisplayBrightness(value)', 'ServiceRequest::DisplayBrightness(100)', 1),
    'airplane key switches a radio': ('            _ => return None,\n        };\n        origin.admits(access, key).then_some(Self(request))\n    }\n\n    /// The 0',
                                      '            _ => ServiceRequest::WifiEnabled(on),\n        };\n        origin.admits(access, key).then_some(Self(request))\n    }\n\n    /// The 0', 1),
}

KERNEL = 'fairing::shell::setting_write::'
DISPATCH = 'fairing::shell::settings_dispatch::<impl shell::Shell>::'
RESTORE = KERNEL + 'WriteOrigin::restore'
SUBMIT = 'fairing::services::request::Impl::submit_write'
EXECUTE = 'fairing::services::request::Impl::execute'
# body: (kernel constructor it must call once, submissions)
SENDERS = {DISPATCH + 'send_bool_target': KERNEL + 'WriteCommand::switch',
           DISPATCH + 'apply_setting_to_backend': KERNEL + 'WriteCommand::percent'}


K = 'shell::setting_write::'
KERNEL_BODIES = {K + 'WriteCommand::percent', K + 'WriteCommand::switch', K + 'WriteCommand::take',
                 K + 'WriteOrigin::admits', K + 'WriteOrigin::restore', K + 'WriteOrigin::user',
                 '<' + K + 'Source as std::clone::Clone>::clone', '<' + K + 'WriteOrigin as std::clone::Clone>::clone'}
# construction: the bodies that contain it, one statement each
BUILDERS = {K + 'WriteCommand(': sorted([K + 'WriteCommand::percent', K + 'WriteCommand::switch']),
            K + 'Source::Restore': sorted([K + 'WriteOrigin::restore', '<' + K + 'Source as std::clone::Clone>::clone'])}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inputs():
    return {name: digest(ROOT / name) for name in INPUTS}


def constants():
    text = (ROOT / 'crates/fairing/src/settings/mod.rs').read_text()
    values = [re.findall(r'pub const ' + name + r': &str = "([^"]+)";', text) for name in KEYS]
    require(all(len(v) == 1 for v in values) and len({v[0] for v in values}) == len(KEYS),
            'Setting keys of the write kernel are not distinct constants')


def model(kernel):
    text = MODEL.read_text()
    require(text.count('@KERNEL@') == 1, 'Changed setting-write model template')
    return text.replace('@KERNEL@', str(kernel))


def prove(run):
    """Kani over the production kernel, then over each fault. `run(path)` executes Kani."""
    OUT.mkdir(parents=True, exist_ok=True)
    receipt = OUT / 'proof.json'
    receipt.unlink(missing_ok=True)
    before = inputs()
    constants()
    source = SOURCE.read_text()
    path = OUT / 'model.rs'
    path.write_text(model(SOURCE))
    checked = run(path)
    log = checked.stdout + checked.stderr
    require(checked.returncode == 0 and '2 successfully verified harnesses, 0 failures, 2 total' in log,
            'Setting-write kernel proof failed: ' + log[-3000:])

    def challenge(item):
        index, (label, (old, new, count)) = item
        require(source.count(old) == count, 'Mutation site changed: ' + label)
        kernel = OUT / f'mutant-{index}-kernel.rs'
        kernel.write_text(source.replace(old, new))
        mutant = OUT / f'mutant-{index}.rs'
        mutant.write_text(model(kernel))
        rejected = run(mutant)
        log = rejected.stdout + rejected.stderr
        # A compile error or an unrelated failure is not a rejection.
        failures = [f.strip('"') for f in re.findall(r'Status: FAILURE\n\s*- Description: ([^\n]*)', log)]
        hit = [f for f in failures if f in ASSERTIONS]
        require(rejected.returncode and hit, 'Setting-write mutant escaped: ' + label + ' ' + log[-1500:])
        print(label + ': rejected, ' + hit[0], flush=True)
        return {'case': label, 'status': 'security-assertion-rejected', 'assertion': hit[0]}

    with ThreadPoolExecutor(max_workers=os.cpu_count() or 1) as pool:
        controls = list(pool.map(challenge, enumerate(MUTANTS.items())))
    require(before == inputs(), 'Setting-write proof inputs changed during checking')
    receipt.write_text(json.dumps({'status': STATUS, 'inputs': before, 'controls': controls,
        'assumptions': 'Access::allows_name and Access::still_allows_operation are independent observations '
                       'bound to the name that was asked; their own bodies have separate proofs. The six '
                       'setting keys are distinct constants. The backend is arbitrary host code.'}, indent=2) + '\n')
    return controls


def proved():
    receipt = OUT / 'proof.json'
    require(receipt.is_file(), 'Missing setting-write kernel proof')
    data = json.loads(receipt.read_text())
    require(data['status'] == STATUS and data['inputs'] == inputs()
            and [c['case'] for c in data['controls']] == list(MUTANTS), 'Stale setting-write kernel proof')
    return digest(receipt)


def check(bodies):
    """Compiled callers: who may claim the gate-free origin and who may submit a write."""
    calls = {}
    for name, body in bodies.items():
        for block in body['blocks']:
            if block['kind'] == 'call':
                calls.setdefault(block.get('canonical_callee') or block.get('callee'), []).append((name, block['block']))
    # The kernel's own surface is closed: a new body is a new way to build a write.
    kernel = {name.removeprefix('fairing::') for name in bodies if 'shell::setting_write::' in name}
    require(kernel == KERNEL_BODIES, 'Changed setting-write kernel surface: ' + str(sorted(kernel ^ KERNEL_BODIES)))
    built = {}
    for name, body in bodies.items():
        for block in body['blocks']:
            for statement in block['statements']:
                for marker in BUILDERS:
                    if '= ' + marker in statement:
                        built.setdefault(marker, []).append(name.removeprefix('fairing::'))
    require({marker: sorted(names) for marker, names in built.items()} == BUILDERS,
            'Setting write or gate-free origin built elsewhere: ' + str(built))

    def named(suffix):
        return [site for callee, sites in calls.items() if callee and callee.endswith(suffix) for site in sites]
    restore = named('setting_write::Impl::restore') + named('WriteOrigin::restore')
    require([name for name, _ in restore] == [DISPATCH + 'restore_settings'],
            'Gate-free setting origin outside restore_settings: ' + str(restore))
    submits = calls.get(SUBMIT, [])
    require(sorted(name for name, _ in submits) == sorted(SENDERS), 'Setting write submitted elsewhere: ' + str(submits))
    sites = {}
    for name, block in submits:
        body = bodies[name]
        built = [b for b in body['blocks'] if b['kind'] == 'call'
                 and (b.get('canonical_callee') or '').endswith(('Impl::switch', 'Impl::percent',
                                                                  'WriteCommand::switch', 'WriteCommand::percent'))]
        require(len(built) == 1, 'Expected one kernel-built command in ' + name)
        # The submitted command is the one unwrapped from the kernel result.
        produced = built[0]['terminator'].split(' = ', 1)[0]
        submitted = body['blocks'][block]['arguments'][1]['value']
        require(submitted.startswith('move '), 'Setting write is not consumed: ' + name)
        local = submitted.removeprefix('move ')
        source = '((' + produced + ' as Some).0: shell::setting_write::WriteCommand)'
        # Follow single moves back to the payload of the kernel's result.
        for _ in range(4):
            moves = [s for b in body['blocks'] for s in b['statements'] if s.startswith(local + ' = ')]
            require(len(moves) == 1 and moves[0].startswith(local + ' = move '),
                    'Submitted setting write is not the kernel result: ' + name + ' ' + str(moves))
            local = moves[0].removeprefix(local + ' = move ')
            if local == source:
                break
        require(local == source, 'Submitted setting write is not the kernel result: ' + name)
        sites[name, block, SUBMIT] = {'command': 'built-by-kernel'}
    forward = [(name, block) for name, block in calls.get(EXECUTE, []) if name.endswith('::submit_write')]
    require(len(forward) == 1, 'Changed setting write forwarding')
    sites[forward[0][0], forward[0][1], EXECUTE] = {'command': 'forwarded-once'}
    return sites


def partition(bodies, gaps):
    sites = check(bodies)
    receipt = proved()
    pending, evidence = [], []
    for gap in gaps:
        site = (gap.get('body'), gap.get('block'), gap.get('callee'))
        if gap['kind'] == 'command-authority-source' and site in sites:
            evidence.append(dict(gap, proof=PROOF, kernel_proof=receipt, **sites.pop(site)))
        else:
            pending.append(gap)
    require(not sites, 'Missing setting write obligation: ' + str(sorted(sites)))
    return pending, evidence


def main():
    import subprocess
    import install
    channel = install.PINS['kani_toolchain']
    sysroot = Path(subprocess.check_output(['rustup', 'run', channel, 'rustc', '--print', 'sysroot'], text=True).strip())
    kani = install.tool('kani')
    env = dict(os.environ, RUSTUP_TOOLCHAIN=channel)
    env['PATH'] = str(kani.parent) + os.pathsep + env.get('PATH', '')
    env['LD_LIBRARY_PATH'] = os.pathsep.join([str(sysroot / 'lib'), env.get('LD_LIBRARY_PATH', '')])

    def run(path):
        done = subprocess.run([str(kani), str(path)], cwd=ROOT, env=env, capture_output=True, text=True)
        path.with_suffix('.log').write_text(done.stdout + done.stderr)
        return done

    controls = prove(run)
    print(f'{STATUS} ({len(controls)} injected faults rejected)')


if __name__ == '__main__':
    main()

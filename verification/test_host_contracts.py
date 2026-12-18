"""Challenge the actual compiled query and forwarding contracts in both profiles."""
from copy import deepcopy
import json
import unittest

import credential_writes as writes
import host_contracts as host
import mediation
import protected_contracts
import responsibility


class ContractControls(unittest.TestCase):
    def test_each_write_needs_its_own_decisions(self):
        data = json.loads((mediation.OUT / 'all/fairing.json').read_text())
        body = next(b for b in data['bodies'] if 'fairing::' + b['id'] == writes.OWNER)
        sites = writes.check(body)
        self.assertEqual(len(sites), 4)
        for (sink, method), record in sites.items():
            checks = [body['blocks'][i] for i in record['path']
                      if body['blocks'][i]['callee'].startswith(writes.GUARD)]
            self.assertEqual(len(checks), len(record['checks']))
            for call in checks:
                with self.subTest(method=method, check=call['callee']):
                    # A new incoming edge from the rejection path must be fatal,
                    # even when the original successful path remains unchanged.
                    mutant = deepcopy(body)
                    blocks = mutant['blocks']
                    branch = blocks[call['successors'][0]]
                    blocks[branch['successors'][0]]['successors'].append(sink)
                    with self.assertRaisesRegex(AssertionError, 'Alternative entry'):
                        writes.check(mutant)
            with self.subTest(method=method):
                mutant = deepcopy(body)
                call = mutant['blocks'][sink]
                call['arguments'][1] = deepcopy(call['arguments'][0])
                call['argument_values'][1] = deepcopy(call['argument_values'][0])
                with self.assertRaisesRegex(AssertionError, 'Unbound credential mutation'):
                    writes.check(mutant)

    def test_actual_product_calls(self):
        policy = json.loads(responsibility.REVIEW.read_text())
        for profile in ('all', 'minimal'):
            data = json.loads((mediation.OUT / profile / 'fairing.json').read_text())
            bodies = {'fairing::' + b['id']: b for b in data['bodies']}
            definitions = {d['id']: d for d in data['storage_schema']}
            expected = {}
            for role, kind, name, index, method, target in policy['common'] + policy[profile]['obligations']:
                if role.removeprefix('require:') in responsibility.HOST_PROOFS:
                    expected[name, index, method] = role.removeprefix('require:')
            self.assertTrue(expected)
            rows = []
            for name, body in bodies.items():
                for block in body['blocks']:
                    method = block.get('canonical_callee', '')
                    if block.get('local_protocol') and method.startswith((host.SERVICES, host.AUTH, host.KNOCK)):
                        rows.append(dict(body=name, block=block['block'], callee=method,
                                         kind='service-or-auth-protocol' if not method.startswith(host.KNOCK)
                                         else 'unresolved-dispatch'))
            remaining, checked = host.partition(bodies, definitions, rows)
            self.assertEqual({(g['body'], g['block'], g['callee']): g['proof'] for g in checked}, expected)
            self.assertEqual(len(checked), len(expected))
            # Mutation and credential listing require independent evidence.
            for method in (host.SERVICES + 'DisplayBackend::set_idle_inhibit',
                           host.AUTH + 'Authenticator::submit',
                           host.SERVICES + 'WifiBackend::set_enabled'):
                self.assertTrue(any(r['callee'] == method for r in remaining), method)
            if profile == 'all':
                self.assertTrue(any(r['callee'] == host.AUTH + 'CredentialAdmin::list' for r in remaining))

            for gap in checked:
                name, index = gap['body'], gap['block']
                with self.subTest(profile=profile, caller=name, block=index):
                    changed = deepcopy(bodies[name])
                    call = changed['blocks'][index]
                    call['arguments'].append({'value': 'copy _1', 'type': '&mut egui::Context'})
                    call['argument_values'].append(deepcopy(call['argument_values'][0]))
                    with self.assertRaises(AssertionError):
                        host.partition({name: changed}, definitions, [gap])

                    changed = deepcopy(bodies[name])
                    call = changed['blocks'][index]
                    if gap['proof'] == 'exact-lifecycle-forwarding':
                        call['successors'] = [0]
                    else:
                        dest = call['destination_value']
                        dest['shape'] = {'kind': 'adt', 'id': 'fairing::access::session::SessionToken',
                                         'arguments': []}
                        changed['locals'][dest['local']]['shape'] = dest['shape']
                    with self.assertRaises(AssertionError):
                        host.partition({name: changed}, definitions, [gap])

            gap = next(x for x in checked if x.get('receiver') == host.SERVICES + 'Services::wifi')
            body = deepcopy(bodies[gap['body']])
            for item in body['constructions']:
                for operand in item['operand_facts']:
                    for field in operand.get('projections', []):
                        if field.get('id') == gap['receiver']:
                            field['id'] = host.SERVICES + 'Services::audio'
            with self.assertRaisesRegex(AssertionError, 'Wrong service receiver'):
                host.partition({gap['body']: body}, definitions, [gap])
            record = host.SERVICES + 'WifiSnapshot'
            altered = deepcopy(definitions[record])
            altered['fields'].append({'shape': {'kind': 'callable'}})
            with self.assertRaisesRegex(AssertionError, 'only the declared data'):
                host.partition(bodies, definitions | {record: altered}, rows)
            del data, bodies, definitions

    def test_no_gate_can_be_omitted(self):
        lanes = {'kernel': 0, 'caller_contracts': 0, 'calculation_and_host': 0}
        result = dict(unresolved_effects=[], status='registered-payload-confinement-checked',
                      routing_certificate={'solver': 'unsat'}, responsibility={'open_by_gate': lanes})
        self.assertTrue(protected_contracts.accepted(result))
        for lane in lanes:
            for value in (lanes | {lane: 1}, {k: 0 for k in lanes if k != lane}):
                self.assertFalse(protected_contracts.accepted(dict(result, responsibility={'open_by_gate': value})))
        self.assertFalse(protected_contracts.accepted(dict(result, unresolved_effects=[{}])))

    def test_proof_required_at_exact_site(self):
        gap = dict(kind='service-or-auth-protocol', body='app', block=1, callee='observe')
        entry = ['require:host-data-observation', *json.loads(responsibility.key(gap))]
        proof = dict(gap, proof='host-data-observation')
        for rejected in ([], [proof, proof], [dict(proof, block=2)],
                         [dict(proof, proof='read-only-mir')], [dict(proof, callee='write')]):
            with self.assertRaises(AssertionError):
                responsibility.account([], [], rejected, [entry])
        with self.assertRaises(AssertionError):
            responsibility.account([], [gap], [], [entry])


if __name__ == '__main__':
    unittest.main()

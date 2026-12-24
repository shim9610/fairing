"""Fail closed on new product effects while leaving downstream implementors open."""
from copy import deepcopy
import json
import unittest
from unittest.mock import patch

import responsibility as boundary


class Responsibility(unittest.TestCase):
    def test_downstream_impl_does_not_change_product_surface(self):
        doc = {'paths': {'0': {'path': ['fairing', 'Auth']}},
               'index': {'0': {'crate_id': 0, 'inner': {'trait': {
                   'items': [1], 'implementations': []}}},
                         '1': {'crate_id': 0, 'name': 'begin',
                               'inner': {'function': {'has_body': False}}}}}
        product = boundary.surface(doc, 'fairing')
        trait = doc['index']['0']['inner']['trait']
        # A downstream item cannot supply local evidence or change the local contract.
        doc['index']['2'] = {'crate_id': 1, 'inner': {'impl': {'for': 'Device'}}}
        trait['implementations'].append(2)
        self.assertEqual(boundary.surface(doc, 'fairing'), product)
        doc['index']['2']['crate_id'] = 0
        self.assertNotEqual(boundary.surface(doc, 'fairing'), product)
        trait['implementations'].clear()
        doc['index']['1']['inner']['function']['has_body'] = True
        self.assertNotEqual(boundary.surface(doc, 'fairing'), product)

    def test_signature_tracks_type_identity_not_document_numbers(self):
        def surface(number, symbol):
            return boundary.surface({
                'paths': {'0': {'path': ['fairing', 'Auth']}, str(number): {'path': ['api', symbol]}},
                'index': {'0': {'crate_id': 0, 'inner': {'trait': {
                    'items': [1], 'implementations': []}}},
                    '1': {'crate_id': 0, 'name': 'submit', 'inner': {
                        'function': {'sig': {'output': {'resolved_path': {'id': number}}}}}}}
            }, 'fairing')
        self.assertEqual(surface(2, 'Answer'), surface(987, 'Answer'))
        self.assertNotEqual(surface(2, 'Answer'), surface(2, 'Other'))

    def test_review_cannot_close_a_call(self):
        name = 'fairing::login'
        callee = 'fairing::Auth::begin'
        calls = [[name, 2, 'fairing::Auth', callee]]
        row = dict(kind='service-or-auth-protocol', body=name, block=2, callee=callee)
        pending = [row.copy()]
        entry = ['authentication', *json.loads(boundary.key(row))]
        result = boundary.account(calls, pending, [], [entry])
        self.assertEqual(result['obligations'], {'authentication': 1})
        self.assertEqual(pending, [dict(row, responsibility='authentication')])
        for gaps, proved, policy in [
            ([], [], []), ([row], [row], [entry]),
            ([row], [], [entry, entry]), ([row], [], [['exempt', *entry[1:]]]),
            ([row], [], [['authentication', *entry[1:]], ['storage', *entry[1:]]]),
            ([dict(row, block=3)], [], [entry]), ([dict(row, callee='other')], [], [entry]),
            ([], [row], [entry]),
        ]:
            with self.subTest(gaps=gaps, policy=policy), self.assertRaises(AssertionError):
                boundary.account(calls, gaps, proved, policy)
        # A call nobody reviewed is not credited and not dropped: it stays open under its
        # own lane, which the gate counts with the rest of what is unresolved.
        for gaps, policy, unreviewed in [([row.copy()], [], 1),
                                         ([row.copy(), dict(row, block=3)], [entry], 1)]:
            with self.subTest(gaps=gaps, policy=policy):
                wider = calls + [[name, 3, 'fairing::Auth', callee]] if len(gaps) == 2 else calls
                result = boundary.account(wider, gaps, [], policy)
                self.assertEqual(result['open_by_gate']['unreviewed'], unreviewed)
                self.assertEqual(sum(result['open_by_gate'].values()), len(gaps))
                self.assertEqual([g['responsibility'] for g in gaps][-1], 'unreviewed')

    def test_local_default_and_concrete_impl_are_in_scope(self):
        trait = 'fairing::Auth'
        bodies = {}
        for name, owner in [('Auth::begin', None), ('Pin::begin', 'fairing::Pin')]:
            bodies['fairing::' + name] = dict(crate='fairing', id=name, impl_owner=owner,
                                              impl_protocol=trait, blocks=[])
        result = boundary.compiled({trait: []}, bodies)
        self.assertEqual(len(result['implementations']), 2)
        bodies['fairing::Auth::begin']['blocks'].append(dict(
            kind='call', block=1, local_protocol=True, canonical_trait='fairing::New',
            canonical_callee='fairing::New::bypass'))
        with self.assertRaisesRegex(AssertionError, 'Unknown product protocol'):
            boundary.compiled({trait: []}, bodies)

    def test_profile_drift_fails_before_effect_credit(self):
        review = json.loads(boundary.REVIEW.read_text())
        for profile in ('all', 'minimal'):
            actual = review[profile]
            for field in ('calls', 'implementations', 'traits'):
                changed = deepcopy(actual)
                if field == 'traits':
                    changed[field]['fairing::access::auth::Authenticator'][1].append('new_method')
                else:
                    changed[field][0][0] += '::extra'
                with self.subTest(profile=profile, field=field), self.assertRaisesRegex(
                        AssertionError, 'Unreviewed ' + profile + ' ' + field):
                    boundary.review(profile, changed, [], [])
            with patch.object(boundary, 'features', return_value={'new': {}}):
                with self.assertRaisesRegex(AssertionError, 'feature changes'):
                    boundary.review(profile, actual, [], [])

    def test_a_trait_is_closed_only_when_no_other_crate_can_implement_it(self):
        def doc(seal_public=False, blanket=False, reexport=False, hidden=False):
            target = {'generic': 'T'} if blanket else {'resolved_path': {'id': 20}}
            module = {'crate_id': 0, 'visibility': 'public' if seal_public else 'crate',
                      'inner': {'module': {'items': [11]}}}
            root = [1, 2, 20] + ([3] if reexport else [])
            api = {'crate_id': 0, 'visibility': 'crate' if hidden else 'public',
                   'inner': {'trait': {'implementations': [30], 'bounds': [
                       {'trait_bound': {'trait': {'id': 11}}}, {'trait_bound': {'trait': {'id': 99}}}]}}}
            return {'root': 0, 'paths': {'2': {'path': ['fairing', 'Api']}, '11': {'path': ['fairing', 'seal', 'Seal']}},
                    'index': {
                        '0': {'crate_id': 0, 'visibility': 'public', 'inner': {'module': {'items': root}}},
                        '1': module, '2': api,
                        '3': {'crate_id': 0, 'visibility': 'public',
                              'inner': {'use': {'id': 11, 'is_glob': False}}},
                        '11': {'crate_id': 0, 'visibility': 'public',
                               'inner': {'trait': {'implementations': [31], 'bounds': []}}},
                        '20': {'crate_id': 0, 'visibility': 'public', 'inner': {'struct': {}}},
                        '30': {'crate_id': 0, 'inner': {'impl': {'for': {'resolved_path': {'id': 20}}}}},
                        '31': {'crate_id': 0, 'inner': {'impl': {'for': target}}},
                        '99': {'crate_id': 1, 'visibility': 'public', 'inner': {'trait': {}}}}}
        api, seal = 'fairing::Api', 'fairing::seal::Seal'
        self.assertEqual(boundary.closed(doc(), 'fairing'), {api: 1, seal: 1})
        # A trait nobody outside can name is closed whatever it requires.
        self.assertEqual(boundary.closed(doc(seal_public=True, hidden=True), 'fairing'), {api: 1})
        # The required trait can be named through a public module or a re-export,
        # or a blanket implementation gives it to downstream types.
        for opened in (dict(seal_public=True), dict(reexport=True)):
            self.assertEqual(boundary.closed(doc(**opened), 'fairing'), {})
        self.assertEqual(boundary.closed(doc(blanket=True), 'fairing'), {seal: 1})


if __name__ == '__main__':
    unittest.main()

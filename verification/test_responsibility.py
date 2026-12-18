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
            ([], [], []), ([row], [row], [entry]), ([row], [], []),
            ([row], [], [entry, entry]), ([row], [], [['exempt', *entry[1:]]]),
            ([row], [], [['authentication', *entry[1:]], ['storage', *entry[1:]]]),
            ([dict(row, block=3)], [], [entry]), ([dict(row, callee='other')], [], [entry]),
            ([row, dict(row, block=3)], [], [entry]),
            ([], [row], [entry]),
        ]:
            with self.subTest(gaps=gaps, policy=policy), self.assertRaises(AssertionError):
                boundary.account(calls, gaps, proved, policy)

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


if __name__ == '__main__':
    unittest.main()

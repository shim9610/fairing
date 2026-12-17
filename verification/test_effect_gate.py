"""Negative controls over the fresh compiled keyboard hook and the state gate."""
from copy import deepcopy
import json
import unittest

import effect_gate as gate
import mediation
from state_schema import check_unmapped, unbound_capabilities


class ClosureControls(unittest.TestCase):
    def evaluate(self, call=None, fields=(), locals_=()):
        name = "fairing::ordinary"
        body = dict(canonical_id=name, public=True, closure=False, locals=locals_)
        block = {"kind": "return"} if call is None else call
        graph = ({name: body}, {(name, 0): block}, set(), {}, [], [], [], [], [])
        return gate.obligations(graph, fields)

    def test_inert_body_can_pass(self):
        self.assertEqual(self.evaluate(), [])

    def test_legacy_callable_alone_blocks(self):
        self.assertEqual(self.evaluate(fields=["Painter::body"]),
                         [{"kind": "callable-storage", "field": "Painter::body"}])

    def test_known_backend_with_no_authorization_evidence_blocks(self):
        # Even a current baseline entry must yield an obligation.
        callee = "fairing::services::NetworkBackend::configure"
        policy = json.loads(gate.POLICY.read_text())["all"]
        self.assertTrue(any(key.endswith(" -> " + callee) for key in policy))
        gaps = self.evaluate(dict(kind="call", canonical_callee=callee,
                                  local_protocol=True, location={}))
        self.assertEqual(gaps[0]["kind"], "service-or-auth-protocol")
        self.assertEqual(gaps[0]["public_path_without_dispatch"], ["fairing::ordinary"])

    def test_direct_mutable_input_without_calls_blocks(self):
        gaps = self.evaluate(locals_=[{"type": "&mut egui::RawInput"}])
        self.assertEqual(gaps[0]["kind"], "mutable-input")

    def test_proof_label_cannot_certify_nested_executable_fields(self):
        for shape in ("function_pointer", "dyn_trait"):
            item = {"proof_input": "claimed", "fields": [{"type": {"tuple": [{shape: {}}]}}]}
            self.assertEqual(unbound_capabilities({"Queue": item}), ["Queue"])
        self.assertEqual(unbound_capabilities({"Point": {"fields": [{"primitive": "f32"}]}}), [])


class EffectControls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        data = json.loads((mediation.OUT / "all/fairing.json").read_text())
        cls.hook = next(b for b in data["bodies"] if b["canonical_id"] == gate.HOOK)
        gate.delivery_cut(cls.hook)

    def test_denial_cannot_reach_append(self):
        hook = deepcopy(self.hook)
        call = next(b for b in hook["blocks"] if b.get("canonical_callee") == gate.ADMIT)
        branch = hook["blocks"][call["successors"][0]]
        branch["branches"][0]["target"], branch["otherwise"] = (
            branch["otherwise"], branch["branches"][0]["target"])
        with self.assertRaisesRegex(AssertionError, "Unmediated"):
            gate.delivery_cut(hook)

    def test_approval_cannot_be_replayed(self):
        hook = deepcopy(self.hook)
        append = next(b for b in hook["blocks"] if b.get("canonical_callee") == gate.APPEND)
        append["successors"].append(append["block"])
        with self.assertRaisesRegex(AssertionError, "Unmediated"):
            gate.delivery_cut(hook)

    def test_new_helper_without_registration(self):
        helper = deepcopy(self.hook)
        helper["canonical_id"] = "fairing::other::private_helper"
        helper["blocks"] = []
        self.assertTrue(gate.inventory([helper]))

    def test_new_backend_call(self):
        call = {"canonical_callee": "fairing::services::NetworkBackend::configure"}
        body = {"canonical_id": "fairing::other", "locals": [], "blocks": [call]}
        self.assertTrue(gate.inventory([body]))

    def test_new_or_changed_unmapped_type(self):
        for name in ("fairing::NewQueue", "fairing::osk::route::Route"):
            with self.assertRaisesRegex(SystemExit, "Unclassified state"):
                check_unmapped({"all": {name: {"proof_input": None, "fields": []}}},
                               json.loads(gate.POLICY.with_name("unmapped-state.json").read_text()))


if __name__ == "__main__":
    unittest.main()

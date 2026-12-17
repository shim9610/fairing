"""Negative controls over the fresh compiled keyboard hook and the state gate."""
from copy import deepcopy
import json
import unittest

import effect_gate as gate
import mediation
from state_schema import check_unmapped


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

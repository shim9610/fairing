"""Negative controls over the fresh compiled keyboard hook and the state gate."""
from copy import deepcopy
import json
import re
import unittest

import effect_gate as gate
import mediation
import service_proof as service
import builder_proof as builder
from state_schema import check_unmapped, unbound_capabilities


class PolicyBoundaryControls(unittest.TestCase):
    def test_binding_rejects_changed_gate_stamp_and_hint(self):
        import policy_boundary as policy
        parts = policy.methods()
        policy.binding(parts)
        for key, old, new in [
            ('ALLOWS', 'gate.as_str()', '"other"'),
            ('NAME', 'Gate::from(name)', 'Gate::from("other")'),
            ('CREDENTIAL', '&& self.current()', ''),
            ('HINT', 'self.policy.hint(gate)', 'self.allows(gate); self.policy.hint(gate)'),
        ]:
            with self.subTest(key=key, change=old), self.assertRaises(AssertionError):
                policy.binding(parts | {key: parts[key].replace(old, new)})

    def test_only_matched_policy_edges_cross_boundary(self):
        import policy_boundary as policy
        for profile in ('all', 'minimal'):
            path = mediation.OUT / profile / 'fairing.json'
            bodies = {}
            gaps = []
            for body in json.loads(path.read_text())['bodies']:
                name = 'fairing::' + body['id']
                for block in body['blocks']:
                    callee = block.get('canonical_callee', '')
                    if callee.startswith(policy.TRAIT):
                        bodies[name] = body
                        gaps.append(dict(kind='unresolved-dispatch', body=name,
                                         block=block['block'], callee=callee))
            # The two currency reads of the queued recheck cross with the policy call.
            recheck = 'fairing::' + policy.OP
            bodies[recheck] = next(b for b in json.loads(path.read_text())['bodies']
                                   if 'fairing::' + b['id'] == recheck)
            reads = [dict(kind='unresolved-dispatch', body=recheck, block=block['block'],
                          callee=block['canonical_callee'])
                     for block in bodies[recheck]['blocks']
                     if block.get('canonical_callee') == 'core::ops::function::Fn::call']
            self.assertEqual(len(reads), 2)
            gaps += reads
            with self.assertRaisesRegex(AssertionError, 'currency reads changed'):
                third = deepcopy(bodies[recheck])
                third['blocks'].append(next(b for b in third['blocks'] if b['block'] == reads[0]['block']))
                policy.partition(profile, bodies | {recheck: third}, gaps)
            extra = dict(gaps[0], callee='unrelated')
            pending, evidence = policy.partition(profile, bodies, gaps + [extra])
            self.assertEqual(pending, [extra])
            self.assertEqual(len(evidence), len(gaps))
            with self.assertRaisesRegex(AssertionError, 'Unbound policy dispatch'):
                policy.partition(profile, bodies | {'extra': bodies[gaps[0]['body']]}, gaps)
            with self.assertRaisesRegex(AssertionError, 'Unaccounted policy'):
                policy.partition(profile, bodies, gaps[1:])


class AuthorizedOnceControls(unittest.TestCase):
    def test_direct_once_inventory_rejects_new_or_missing_edges(self):
        import widget_gate
        from central_mediation import CALL_ONCE, TOKEN
        for profile in ('all', 'minimal'):
            widgets = json.loads((mediation.OUT / profile / 'fairing_widgets.json').read_text())['bodies']
            bodies = {'fairing_widgets::'+b['id']: b for b in widgets}
            bodies.update({'fairing::'+b['id']: b for b in
                           json.loads((mediation.OUT / profile / 'fairing.json').read_text())['bodies']})
            token, = [name for name, b in bodies.items() if b['impl_owner'] == TOKEN]
            verified = widget_gate.auxiliary_sites(widgets) | widget_gate.callback_sites(widgets)
            verified.add((token, 0, CALL_ONCE))
            widget_gate.direct_once_inventory(bodies, verified)
            for changed in (bodies | {'fairing::extra': bodies[token]},
                            {k: b for k, b in bodies.items() if k != token}):
                with self.assertRaisesRegex(AssertionError, 'Unproved direct FnOnce'):
                    widget_gate.direct_once_inventory(changed, verified)
            del widgets, bodies, changed

    def test_binding_and_execution_are_not_interchangeable(self):
        from central_mediation import authorized_once_errors
        for profile in ('all', 'minimal'):
            inventory = json.loads((mediation.OUT / profile / 'fairing.json').read_text())
            bodies = {b['id']: b for b in inventory['bodies']}
            self.assertEqual(authorized_once_errors(bodies), [])
            for suffix in ('::bind_once', '::bind_action', '::bind_action::Closure', '::invoke_gate',
                           '::protected::Impl::execute', '::once::Impl::into_parts',
                           '::protected_dispatch::Impl::execute'):
                body, = [b for b in bodies.values() if b['canonical_id'].endswith(suffix)]
                changed = deepcopy(body)
                changed['blocks'][0]['statements'].clear()
                self.assertTrue(authorized_once_errors(bodies | {body['id']: changed}), suffix)
            guard = bodies['access::protected_dispatch::invoke']
            for index, source in [(0, 'switchInt(copy _1) -> [0: bb1, otherwise: bb3]'),
                                  (3, 'goto -> bb1')]:
                changed = deepcopy(guard)
                changed['blocks'][index]['terminator'] = source
                self.assertTrue(authorized_once_errors(bodies | {guard['id']: changed}))
            del inventory, bodies

    def test_coverage_is_exactly_one_action_dispatch(self):
        site = ('adapter', 0, 'perform')
        row = dict(body=site[0], block=site[1], callee=site[2], kind='unresolved-dispatch')
        extra = [dict(row, body='other'), dict(row, block=1), dict(row, callee='other')]
        def split(rows):
            return gate.partition(rows, set(), {}, {}, set(), once_sites={site})
        self.assertEqual(split([row] + extra)[0], extra)
        for invalid in ([], [row, row]):
            with self.assertRaisesRegex(AssertionError, 'Missing or duplicate'):
                split(invalid)


class ProductCallControls(unittest.TestCase):
    def test_a_trait_call_is_credited_only_for_known_bodies_or_plain_values(self):
        trait = 'p::Shape'
        value = {'projections': [], 'shape': {'kind': 'parameter', 'index': 0}}
        scalar = {'projections': [], 'shape': {'kind': 'scalar'}}
        def call(**changes):
            return dict({'local_protocol': True, 'indirect_function': False, 'closure_arguments': [],
                         'operand': '<T as Shape>::area', 'canonical_callee': trait + '::area',
                         'canonical_trait': trait, 'argument_values': [value, scalar],
                         'destination_value': scalar}, **changes)
        def body(name, protocol=trait):
            return {'id': name, 'impl_protocol': protocol, 'closure': False, 'canonical_id': 'p::Impl::area'}
        one = {'p::<Square as Shape>::area': body('<Square as Shape>::area')}
        proof = lambda block, bodies=one, closed=None: gate.product_call('p::user', block, bodies, closed or {})
        self.assertEqual(proof(call()), gate.VALUE_CALL)
        self.assertEqual(proof(call(operand='<Square as Shape>::area')), gate.IMPL_CALL)
        self.assertEqual(proof(call(), closed={trait: 1}), gate.CLOSED_CALL)
        # One of two local implementations has no compiled body for the method.
        self.assertIsNone(proof(call(), closed={trait: 2}))
        default = one | {'p::Shape::area': {'id': 'Shape::area', 'impl_protocol': None, 'closure': False,
                                            'canonical_id': trait + '::area'}}
        self.assertEqual(proof(call(), default, {trait: 2}), gate.CLOSED_CALL)
        reference = {'projections': [], 'shape': {'kind': 'reference', 'mutable': True, 'value': value['shape']}}
        field = {'projections': [{'kind': 'field'}], 'shape': {'kind': 'scalar'}}
        for refused in (call(local_protocol=False), call(indirect_function=True), call(closure_arguments=['f']),
                        call(argument_values=[reference]), call(destination_value=reference),
                        call(argument_values=[field])):
            self.assertIsNone(proof(refused))


class CarriedAliasControls(unittest.TestCase):
    def test_an_alias_is_credited_only_inside_a_checked_carrier(self):
        import widget_gate
        def path(symbol, *args):
            return {'resolved_path': {'symbol': symbol, 'path': symbol, 'args': {'angle_bracketed': {
                'args': [{'type': a} for a in args], 'constraints': []}} if args else None}}
        alias, slot = 'w::Painter', 'w::Slot'
        callable_ = {'kind': 'type_alias', 'type': path('alloc::boxed::Box', {'dyn_trait': {}})}
        def holder(*fields):
            return {'kind': 'struct', 'fields': [{'name': 'f', 'type': f} for f in fields]}
        def carried(**owners):
            return widget_gate.carried_only({alias: callable_} | owners, alias, {slot})
        self.assertTrue(carried(a=holder(path('core::option::Option', path(slot, path(alias))))))
        # Never stored, stored bare, stored beside a carrier, or wrapped inside the carrier.
        self.assertFalse(carried())
        self.assertFalse(carried(a=holder(path(alias))))
        self.assertFalse(carried(a=holder(path(slot, path(alias))), b=holder(path('alloc::vec::Vec', path(alias)))))
        self.assertFalse(carried(a=holder(path(slot, path('core::option::Option', path(alias))))))
        self.assertFalse(carried(a=holder(path(slot, {'tuple': [path(alias)]}))))
        # A box is the carrier's direct payload only when the carrier holds the box itself.
        boxed = path('alloc::boxed::Box', path(alias))
        self.assertTrue(carried(a=holder(path(slot, boxed))))
        self.assertFalse(carried(a=holder(boxed)))
        self.assertFalse(carried(a=holder(path(slot, path('alloc::vec::Vec', boxed)))))
        # A holder counts as a carrier only when the compiler found it to be one.
        self.assertFalse(carried(a=holder(path(alias)), b=holder(path(slot, path(alias)))))
        self.assertTrue(widget_gate.carried_only({alias: callable_, 'a': holder(path(alias))}, alias, {slot}, {'a'}))
        # The production schema: every painter alias, and no other alias.
        from state_schema import BASELINE
        schema = json.loads(BASELINE.read_text())
        for profile in ('all', 'minimal'):
            types = schema['common'] | schema['profiles'][profile]
            carriers = {'fairing_widgets::widgets::painters::PainterSlot', widget_gate.KERNEL + 'Callback'}
            held = [n for n, t in types.items() if t['kind'] == 'type_alias'
                    and widget_gate.carried_only(types, n, carriers)]
            self.assertEqual(len(held), 24)
            self.assertEqual([n for n in held if not (n.startswith('fairing_widgets::widgets::painters::')
                                                      and n.endswith('Painter'))],
                             ['fairing::desktop::ImageLoaderFn'])

    def test_an_executable_leaf_is_exposed_unless_something_accounts_for_it(self):
        def path(symbol, *args):
            return {'resolved_path': {'symbol': symbol, 'args': [{'type': a} for a in args]}}
        def dyn(symbol):
            return {'dyn_trait': {'traits': [{'trait': {'symbol': symbol}}]}}
        def exposed(value, open_calls=()):
            return gate.exposed({'fields': [value]}, {'k::Callback'}, 'fairing', set(open_calls))
        fn = path('alloc::boxed::Box', dyn('core::ops::function::Fn'))
        self.assertEqual(exposed({'primitive': 'u8'}), [])
        self.assertEqual(exposed(path('k::Callback', fn)), [])
        self.assertEqual(exposed(path('alloc::boxed::Box', dyn('core::any::Any'))), [])
        self.assertEqual(exposed(dyn('fairing::services::Backend')), [])
        # A bare closure, a function pointer, a foreign trait object, and a
        # product trait object with a call still open are each left exposed.
        self.assertEqual(exposed(path('alloc::vec::Vec', fn)), ['core::ops::function::Fn'])
        self.assertEqual(exposed({'function_pointer': {}}), ['fn'])
        self.assertEqual(exposed(dyn('egui::load::ImageLoader')), ['egui::load::ImageLoader'])
        self.assertEqual(exposed(dyn('fairing::services::Backend'), ['fairing::services::Backend']),
                         ['fairing::services::Backend'])

    def test_plain_data_holds_no_callable_object_or_writable_place(self):
        import auth_flow
        scalar = {'kind': 'scalar'}
        def adt(name, *args):
            return {'kind': 'adt', 'id': name, 'arguments': [{'index': i, 'value': a} for i, a in enumerate(args)]}
        def ref(value, mutable=False):
            return {'kind': 'reference', 'mutable': mutable, 'value': value}
        schema = {'Text': {'fields': [{'shape': {'kind': 'sequence', 'value': scalar}}]},
                  'Wrap': {'fields': [{'shape': {'kind': 'parameter', 'index': 0}}]},
                  'List': {'fields': [{'shape': {'kind': 'pointer', 'value': adt('List')}}]},
                  'Hook': {'fields': [{'shape': {'kind': 'dynamic'}}]}}
        for shape in (scalar, adt('Text'), ref(adt('Wrap', adt('Text'))), adt('List'),
                      {'kind': 'tuple', 'values': [scalar, adt('Text')]}):
            self.assertTrue(auth_flow.plain(schema, shape))
        # A writable borrow, a trait object, a closure, an undeclared type and an unjudged parameter.
        for shape in (ref(adt('Text'), True), adt('Hook'), adt('Wrap', adt('Hook')), {'kind': 'closure'},
                      adt('Unknown'), {'kind': 'parameter', 'index': 0}, adt('Wrap', ref(scalar, True))):
            self.assertFalse(auth_flow.plain(schema, shape))


class UnlockControls(unittest.TestCase):
    """A level is granted from the completed outcome, on the true side of the proved rule."""

    def test_each_way_round_the_grant_decision_is_refused(self):
        import auth_flow as flow

        def block(apply, callee):
            return next(b for b in apply["blocks"] if b.get("canonical_callee") == callee)

        def branch(apply, call):
            return next(b for b in apply["blocks"] if b["block"] == call["successors"][0])

        def other_subject(apply, _):
            block(apply, flow.UNLOCK)["arguments"][1]["value"] = "copy _9"

        def rule_ignored(apply, _):
            taken = branch(apply, block(apply, flow.DECIDE))
            taken["branches"][0]["target"] = taken["otherwise"]
            taken["successors"] = [taken["otherwise"]]

        def rule_passed_by(apply, _):
            allowed = branch(apply, block(apply, flow.DECIDE))["otherwise"]
            earlier = branch(apply, next(b for b in apply["blocks"] if b.get(
                "canonical_callee", "").endswith("::uses_session_tokens")))
            earlier["branches"][0]["target"] = allowed
            earlier["successors"] = [allowed, earlier["otherwise"]]

        def other_level(apply, _):
            arguments = block(apply, flow.DECIDE)["arguments"]
            arguments[3]["value"] = arguments[2]["value"]

        def elsewhere(apply, bodies):
            frame = next(b for b in bodies if b["canonical_id"].endswith("shell::update::Impl::update_cursor"))
            frame["blocks"].append(deepcopy(block(apply, flow.UNLOCK)))

        for profile in ("all", "minimal"):
            bodies = json.loads((mediation.OUT / profile / "fairing.json").read_text())["bodies"]
            self.assertEqual(len(flow.unlock(bodies)), 1)
            for defect, refusal in [(other_subject, "Unlocked subject is not the completed outcome"),
                                    (rule_ignored, "Unlock reachable without an allowed grant"),
                                    (rule_passed_by, "Unlock reachable without an allowed grant"),
                                    (other_level, "Grant decision does not read the granted level"),
                                    (elsewhere, "Level unlocked outside the completion")]:
                changed = deepcopy(bodies)
                defect(flow.unique(changed, flow.APPLY), changed)
                with self.subTest(profile=profile, defect=defect.__name__), self.assertRaisesRegex(
                        AssertionError, refusal):
                    flow.unlock(changed)


class KernelFrameControls(unittest.TestCase):
    """A kernel method reached with only a time writes what the table names, and nothing else."""

    @classmethod
    def setUpClass(cls):
        import kernel_frame
        cls.frame = kernel_frame
        cls.data = {profile: json.loads((mediation.OUT / profile / "fairing.json").read_text())
                    for profile in ("all", "minimal")}

    def body(self, bodies, name):
        return next(b for b in bodies if b["id"] == "access::Access::" + name)

    def statement(self, body, text):
        for block in body["blocks"]:
            for index, statement in enumerate(block["statements"]):
                if text in statement:
                    return block, index
        self.fail("statement not found: " + text)

    def test_the_time_only_methods_are_accepted_and_the_granting_ones_are_not(self):
        for profile, data in self.data.items():
            present = {b["id"] for b in data["bodies"]}
            for name in ("authenticator_mut", "idle_lock_due", "quarantine", "record_activity",
                         "require_mediation", "reset", "start_clock", "sync_token",
                         "take_subject_change", "tick", "has_admin", "mark_credentials_dirty",
                         "refresh_credentials"):
                if "access::Access::" + name in present:
                    with self.subTest(profile=profile, method=name):
                        self.frame.prove(data["bodies"], data["storage_schema"], "access::Access::" + name)
            for name, refusal in [("unlock", "session.elevation written from other"),
                                  ("set_subject_at", "session.subject written from other"),
                                  ("install_session", "written from other"),
                                  ("set_policy", "policy written from other")]:
                with self.subTest(profile=profile, method=name), self.assertRaisesRegex(AssertionError, refusal):
                    self.frame.prove(data["bodies"], data["storage_schema"], "access::Access::" + name)
            for name in ("access::auth::AuthRequestId::issue", "access::session::SessionClock::new"):
                self.assertTrue(self.frame.counter(data["bodies"], name))

    def test_each_way_to_raise_the_session_is_refused(self):
        def subject_from_the_caller(bodies):
            block, index = self.statement(self.body(bodies, "reset"), ".0: access::Subject) = move ")
            block["statements"][index] = block["statements"][index].rsplit(" = ", 1)[0] + " = move _3"
            return "reset", "session.subject written from other"

        def quarantine_lifted(bodies):
            block, index = self.statement(self.body(bodies, "quarantine"), "((*_1).0: bool) = const true")
            block["statements"][index] = "((*_1).0: bool) = const false"
            return "quarantine", "quarantined written from false"

        def token_put_back(bodies):
            body = self.body(bodies, "reset")
            body["blocks"][-1]["statements"].append(
                "((*_1).4: std::option::Option<access::session::SessionToken>) = move _12")
            return "reset", "token written from other"

        def policy_replaced(bodies):
            self.body(bodies, "record_activity")["blocks"][0]["statements"].append(
                "((*_1).8: std::boxed::Box<dyn access::AccessPolicy>) = move _2")
            return "record_activity", "policy written from"

        def starting_subject_replaced(bodies):
            self.body(bodies, "start_clock")["blocks"][0]["statements"].append(
                "((*_1).12: access::Subject) = move _2")
            return "start_clock", "initial written from"

        def elevation_planted(bodies):
            self.body(bodies, "start_clock")["blocks"][0]["statements"].append(
                "(((*_1).10: access::Session).3: std::option::Option<access::Elevation>) = move _2")
            return "start_clock", "session.elevation written from"

        def restored_from_elsewhere(bodies):
            block, index = next((block, index) for block in self.body(bodies, "tick")["blocks"]
                                for index, statement in enumerate(block["statements"])
                                if re.search(r" = move \(_\d+\.0: access::Subject\)$", statement))
            block["statements"][index] = block["statements"][index].split(" = ")[0] + " = move _2"
            return "tick", "session.subject written from time"

        def clock_from_the_state(bodies):
            block, index = self.statement(self.body(bodies, "record_activity"), ".2: std::time::Instant) = copy _2")
            block["statements"][index] = block["statements"][index].replace(
                "copy _2", "copy ((*_1).6: std::time::Instant)")
            return "record_activity", "session.last_activity written from other"

        def state_handed_out(bodies):
            body = self.body(bodies, "record_activity")
            body["blocks"].append(dict(body["blocks"][0], block=len(body["blocks"]), kind="call", statements=[],
                                       terminator="_0 = shell::Shell::poke(copy _1) -> [return: bb0, unwind continue]",
                                       canonical_callee="fairing::shell::Shell::poke",
                                       arguments=[{"value": "copy _1", "type": "&mut access::Access"}]))
            return "record_activity", "Kernel state handed to"

        def field_borrowed_out_of_sight(bodies):
            self.body(bodies, "record_activity")["blocks"][0]["statements"] += [
                "_9 = &mut ((*_1).8: std::boxed::Box<dyn access::AccessPolicy>)", "_8 = Keep { slot: move _9 }"]
            return "record_activity", "borrowed out of sight"

        def decision_reads_bookkeeping(bodies):
            self.body(bodies, "allows_name")["blocks"][0]["statements"].append(
                "_99 = copy ((*_1).5: std::option::Option<u64>)")
            return "quarantine", "a decision reads token_revision"

        for profile, data in self.data.items():
            for defect in (subject_from_the_caller, quarantine_lifted, token_put_back, policy_replaced,
                           starting_subject_replaced, elevation_planted, restored_from_elsewhere,
                           clock_from_the_state, state_handed_out, field_borrowed_out_of_sight,
                           decision_reads_bookkeeping):
                bodies = deepcopy(data["bodies"])
                method, refusal = defect(bodies)
                with self.subTest(profile=profile, defect=defect.__name__), self.assertRaisesRegex(
                        AssertionError, refusal):
                    self.frame.prove(bodies, data["storage_schema"], "access::Access::" + method)

    def test_a_counter_that_can_wrap_or_be_set_is_refused(self):
        for profile, data in self.data.items():
            name = "access::auth::AuthRequestId::issue"
            bodies = deepcopy(data["bodies"])
            step = next(b for b in bodies if b["id"].startswith(name + "::{closure") and any(
                "::checked_add(" in block["terminator"] for block in b["blocks"]))
            for block in step["blocks"]:
                block["terminator"] = block["terminator"].replace("::checked_add(", "::wrapping_add(")
            with self.subTest(profile=profile, defect="wraps"), self.assertRaisesRegex(
                    AssertionError, "does not only advance"):
                self.frame.counter(bodies, name)
            bodies = deepcopy(data["bodies"])
            body = next(b for b in bodies if b["id"] == name)
            body["blocks"].append(dict(body["blocks"][0], block=len(body["blocks"]),
                                       terminator="_9 = std::sync::atomic::Atomic::<usize>::store(move _4, const 0_usize, "
                                                  "move _5) -> [return: bb1, unwind continue]"))
            with self.subTest(profile=profile, defect="set"), self.assertRaisesRegex(
                    AssertionError, "more than one use of an atomic"):
                self.frame.counter(bodies, name)

    def test_a_refused_method_stays_open_in_the_certificate(self):
        import auth_flow
        data = deepcopy(self.data["all"])
        block, index = self.statement(self.body(data["bodies"], "quarantine"), "((*_1).0: bool) = const true")
        block["statements"][index] = "((*_1).0: bool) = const false"
        bodies = {"fairing::" + b["id"]: b for b in data["bodies"]}
        gaps = [g for g in gate.authority_gaps(bodies) if g["callee"].endswith("::quarantine")]
        self.assertTrue(gaps)
        pending, evidence = auth_flow.authority(data["bodies"], data["storage_schema"], gaps)
        self.assertEqual([(g["kind"], g["refused"]) for g in pending],
                         [("kernel-entry-behaviour", "access::Access::quarantine: quarantined written from false")])
        self.assertFalse([e for e in evidence if e["kind"] == "kernel-entry-behaviour"])


class ClosureControls(unittest.TestCase):
    def evaluate(self, call=None, fields=(), locals_=()):
        name = "fairing::ordinary"
        body = dict(canonical_id=name, public=True, closure=False, locals=locals_)
        block = {"kind": "return"} if call is None else call
        graph = ({name: body}, {(name, 0): block}, set(), {}, [], [], [], [], [])
        return gate.obligations(graph, fields)

    def test_inert_body_can_pass(self):
        self.assertEqual(self.evaluate(), [])

    def test_an_effect_inside_a_local_closure_is_its_own_obligation(self):
        # Crediting the call of a closure relies on this: the closure body is
        # a node of the same graph, with or without a resolved caller.
        owner = dict(canonical_id="fairing::owner", public=True, closure=False, locals=())
        inner = dict(canonical_id="fairing::owner::Closure", public=False, closure=True, locals=())
        name = "fairing::owner::{closure#0}"
        for callee, kind in (("fairing::access::Impl::install_session", "authority-or-input"),
                             ("fairing::services::request::Impl::execute", "command-authority-source"),
                             ("std::fs::read", "system-call"), ("", "unresolved-dispatch")):
            call = {"kind": "call", "canonical_callee": callee, "callee": "callee",
                    "local_protocol": None, "location": {}}
            for edges in (set(), {(("fairing::owner", 0), (name, 0))}):
                graph = ({"fairing::owner": owner, name: inner},
                         {("fairing::owner", 0): {"kind": "return"}, (name, 0): call},
                         edges, {}, [], [], [], [], [])
                with self.subTest(kind=kind, linked=bool(edges)):
                    self.assertEqual([(g["kind"], g["body"]) for g in gate.obligations(graph, [])],
                                     [(kind, name)])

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


class WidgetControls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        import widget_gate
        cls.gate = widget_gate
        cls.inventory = json.loads((mediation.OUT / 'all/fairing_widgets.json').read_text())
        cls.entries, cls.sites = widget_gate.check(cls.inventory)

    def test_slot_opacity_and_consuming_dispatch(self):
        gate = self.gate
        inv = self.inventory
        owner = next(t for t in inv['storage_schema'] if t['id'].endswith('::PainterSlot') and t['local'])
        painters = next(t for t in inv['storage_schema'] if t['id'].endswith('::WidgetPainters') and t['local'])
        slot = painters['fields'][0]
        gaps = [dict(kind='callable-storage', field=slot['id'])]
        def check():
            return gate.opaque_callback_fields([{'storage_schema': []}, inv], gaps, {})
        self.assertEqual(len(check()), 1)
        field = owner['fields'][0]
        visibility = field['visibility']
        try:
            field['visibility'] = 'public'
            with self.assertRaisesRegex(AssertionError, 'Exposed callback'):
                check()
        finally:
            field['visibility'] = visibility
        old = slot['shape']
        try:
            slot['shape'] = {'kind': 'dynamic', 'protocols': ['core::ops::function::FnMut']}
            self.assertEqual(check(), [])
        finally:
            slot['shape'] = old
        body = next(b for b in inv['bodies'] if b['id'].endswith('PainterSlot::<F>::invoke::{closure#0}'))
        call = body['blocks'][1]
        callee = call['callee']
        try:
            call['callee'] = 'core::ops::function::FnMut::call_mut'
            with self.assertRaisesRegex(AssertionError, 'Painter bypasses'):
                check()
        finally:
            call['callee'] = callee

    def test_permission_seal_rejects_reexport_and_missing_bound(self):
        from state_schema import permission_seal
        prefix = ['fairing','access','mediation','protected']
        doc = {'paths': {str(i): {'path': prefix + path.split('::')} for i,path in enumerate(
                ['key_seal','key_seal::Key','PermissionValue','PermissionKey'])},
               'index': {
                   '0': {'visibility': {'restricted': {}}, 'inner': {'module': {'items': [1]}}},
                   '1': {'inner': {'trait': {'implementations': [4]}}},
                   '2': {'inner': {'trait': {'implementations': [5], 'bounds': [
                       {'trait_bound': {'trait': {'id': 1}}}]}}},
                   '4': {'inner': {'impl': {'for': {'resolved_path': {'id': 3}}}}},
                   '5': {'inner': {'impl': {'for': {'resolved_path': {'id': 3}}}}}}}
        for item in doc['index'].values():
            item['crate_id'] = 0
        permission_seal(doc)
        exposed = deepcopy(doc)
        exposed['index']['6'] = {'crate_id': 0, 'inner': {'use': {'id': 1}}}
        with self.assertRaisesRegex(AssertionError, 'Re-exported'):
            permission_seal(exposed)
        doc['index']['2']['inner']['trait']['bounds'].clear()
        with self.assertRaisesRegex(AssertionError, 'lost its seal'):
            permission_seal(doc)

    def test_read_only_calls_and_approved_ancestry_are_independent(self):
        bodies = {'fairing_widgets::'+b['id']:dict(b,crate='fairing_widgets')
                  for b in self.inventory['bodies']}
        name = 'fairing_widgets::widgets::checkbox::tick_points'
        target = name+'::{closure#0}'
        nodes = {(name,q['block']):q for q in bodies[name]['blocks'] if q.get('callable_trait')}
        self.assertEqual(len(nodes),3)
        rows = [dict(kind='unresolved-dispatch',body=name,block=i,callee=q['canonical_callee'])
                for (_,i),q in nodes.items()]
        edges = {(site,(target,0)) for site in nodes}

        def check(table, calls, links):
            return gate.classify_calls((table,calls,links), rows,self.entries)

        left, closed = check(bodies,nodes,edges)
        self.assertFalse(left)
        self.assertEqual(len(closed),3)
        for item in closed:
            self.assertEqual(item['proof'],'read-only-mir')
            origins = item['widget_origin']
            self.assertEqual(origins['other_or_unknown_roots'],[])
            self.assertEqual({bodies[x]['impl_owner'] for x in origins['approved_entries']},
                             {'fairing_widgets::widgets::checkbox::Checkbox',
                              'fairing_widgets::widgets::lamp::StatusLamp'})

        # A new public entry must be visible even for a pure calculation.
        extra = dict(bodies)
        extra[name] = dict(bodies[name],public=True)
        _, alternate = check(extra,nodes,edges)
        self.assertIn(name,alternate[0]['widget_origin']['other_or_unknown_roots'])

        # A child that is not a calculation is a call of a closure written in
        # the caller. It is not counted as a calculation.
        changed = dict(bodies)
        changed[target] = dict(bodies[target],calculation_tree=None)
        left, closed = check(changed,nodes,edges)
        self.assertFalse(left)
        self.assertEqual([r['proof'] for r in closed],[gate.LOCAL_CALL]*3)
        # The same closure written in another item is not the caller's own code.
        for parent in (None, 'fairing_widgets::widgets::checkbox::Checkbox::paint', target):
            moved = dict(changed)
            moved[target] = dict(changed[target],lexical_parent=parent)
            left, closed = check(moved,nodes,edges)
            self.assertFalse(closed)
            self.assertEqual([r['kind'] for r in left],['resolved-call-effect']*3)
        # A closure of an enclosing item is the caller's own code too.
        inner = dict(changed)
        inner[name+'::{closure#9}'] = dict(bodies[name],lexical_parent=name)
        calls = {(name+'::{closure#9}',i):q for (_,i),q in nodes.items()}
        links = {(site,(target,0)) for site in calls}
        left, closed = gate.classify_calls((inner,calls,links),
                                           [dict(r,body=name+'::{closure#9}') for r in rows],self.entries)
        self.assertEqual((len(left),[r['proof'] for r in closed]),(0,[gate.LOCAL_CALL]*3))
        self.assertEqual(len(check(bodies,nodes,set())[0]),3)
        for key in ('generic_objects','closure_arguments'):
            calls = deepcopy(nodes)
            next(iter(calls.values()))[key] = []
            self.assertEqual(len(check(bodies,calls,edges)[0]),1)

    def test_security_binding_cannot_be_replaced_at_issuance_or_reborrow(self):
        bodies = self.inventory['bodies']
        issuer = next(b for b in bodies if b['id'] == "kernel::Policy::<'a>::context")
        raw = deepcopy(issuer)
        raw['blocks'][0]['statements'][0] = '_2 = const None'
        with self.assertRaisesRegex(AssertionError, 'Invalid policy binding'):
            self.gate.check_issuance([raw if b is issuer else b for b in bodies])
        again = deepcopy(next(b for b in bodies if b['id'] == "cx::WidgetCx::<'a>::reborrow"))
        again['blocks'][0]['statements'][0] = '_2 = copy _3'
        with self.assertRaisesRegex(AssertionError, 'Detached WidgetCx'):
            self.gate.check_binding(dict(self.inventory, bodies=[again if b['id']==again['id'] else b for b in bodies]))

    def test_shell_must_preserve_the_policy_on_every_protected_projection(self):
        inv = json.loads((mediation.OUT / 'all/fairing.json').read_text())
        self.gate.check_binding(inv)
        for method in ('widgets','security','authority_path'):
            name = "screen::cx::Cx::<'a>::" + method
            original = next(b for b in inv['bodies'] if b['id']==name)
            raw = deepcopy(original)
            raw['blocks'][-2] = deepcopy(raw['blocks'][-3])
            with self.subTest(method=method), self.assertRaises(AssertionError):
                self.gate.check_binding(dict(inv,bodies=[raw if b is original else b for b in inv['bodies']]))

    def test_auxiliary_execution_requires_the_consumed_pair(self):
        bodies = self.inventory['bodies']
        for name, index, changed in [
                ('kernel::dispatch',0,'authority'),
                ('kernel::dispatch',3,'branch'),
                ('kernel::dispatch',5,'approval'),
                ('kernel::dispatch',6,'retry'),
                ('kernel::FairingElement::execute',0,'target')]:
            original = next(b for b in bodies if b['id']==name)
            raw = deepcopy(original)
            q = raw['blocks'][index]
            if changed=='authority':
                q['arguments'][0]['value']='copy _2'
            elif changed=='branch':
                q['terminator']='switchInt(move _8) -> [0: bb6, 1: bb5, otherwise: bb4]'
            elif changed=='retry':
                q['successors']=[5]
            else:
                q['statements'][0]='_2 = copy _1'
            with self.subTest(fault=changed), self.assertRaisesRegex(AssertionError,'Non-exclusive auxiliary'):
                self.gate.auxiliary_sites([raw if b is original else b for b in bodies])

    def test_scope_reader_specialization_requires_exact_closure_and_preserves_effects(self):
        from dispatch_effects import scope_calls
        bodies = {'fairing_widgets::' + b['id']: b for b in self.inventory['bodies']}
        reader = "fairing_widgets::kernel::_::<impl kernel::POLICY<'static>>::with"
        invoke, = [q for q in bodies[reader]['blocks'] if q.get('callable_trait')]
        site = reader, invoke['block']
        calls = {site: set()}
        selected = {}
        for purpose in ('restrict', 'allowed'):
            name = 'fairing_widgets::kernel::' + purpose
            q, = [q for q in bodies[name]['blocks'] if q.get('canonical_callee') ==
                  'fairing_widgets::kernel::_::Impl::with']
            caller = name, q['block']
            selected[caller] = q['closure_arguments'][0], 0
            calls[caller] = {(reader, 0)}
            calls[site].add(selected[caller])
        _, edges = scope_calls(bodies, calls, set(), {}, set())
        for caller, target in selected.items():
            (instance, _), = edges[caller]
            self.assertEqual(edges[instance, site[1]], {target})
        self.assertEqual(len(calls[site]), 2)
        with self.assertRaisesRegex(AssertionError, 'independent effects'):
            scope_calls(bodies, calls, {(reader, 0)}, {}, set())
        changed = dict(bodies)
        changed[name] = deepcopy(bodies[name])
        changed[name]['blocks'][q['block']]['generic_objects'][0]['objects'] = []
        with self.assertRaisesRegex(AssertionError, 'unique concrete'):
            scope_calls(changed, calls, set(), {}, set())

    def test_explicit_helper_security_is_forwarded(self):
        claim = deepcopy(next(b for b in self.inventory['bodies'] if b['id'] == 'drag::claim'))
        claim['blocks'][0]['arguments'][0]['value'] = 'copy _1'
        with self.assertRaisesRegex(AssertionError, 'Replaced security input'):
            self.gate.wrapper(claim, {})

    def test_build_ids_are_unstable_but_bounds_and_paths_matter(self):
        normalize = self.gate.stable_predicate
        bound = "FnOnce(&mut T) Region(BrNamed(DefId(0:7654 ~ widgets[3adf]::show::'_)))"
        other = bound.replace('0:7654', '1:22').replace('[3adf]', '[022c]')
        self.assertEqual(normalize(bound), normalize(other))
        for old, new in [('widgets', 'foreign'), ('show', 'raw'), ('FnOnce', 'FnMut'), ('mut ', '')]:
            self.assertNotEqual(normalize(bound), normalize(other.replace(old, new)))

    def test_layout_callback_must_consume_the_bound_target_and_policy(self):
        bodies = self.inventory['bodies']
        for suffix in ('', '::{closure#0}'):
            name = 'kernel::Callback::<F>::call3' + suffix
            original = next(b for b in bodies if b['id'] == name)
            raw = deepcopy(original)
            if suffix:
                raw['blocks'][0]['statements'][0] = '_3 = move (_1.0: F)'
            else:
                raw['blocks'][0]['arguments'][0]['value'] = 'copy _1'
            with self.subTest(name=name), self.assertRaisesRegex(AssertionError,'Callback approval'):
                self.gate.callback_sites([raw if b is original else b for b in bodies])

    def test_layout_context_must_match_the_policy_source(self):
        bodies = json.loads((mediation.OUT / 'all/fairing.json').read_text())['bodies']
        self.gate.check_layout_bindings(bodies)
        hero = next(b for b in bodies if b['id'] == 'layout::rows::hero')
        call = next(q for q in hero['blocks'] if 'Callback::<F>::call3' in q.get('callee',''))
        call['argument_values'][3] = call['argument_values'][2]
        with self.assertRaisesRegex(AssertionError, 'Incorrect layout callback authority'):
            self.gate.check_layout_bindings(bodies)

    def test_grid_storage_requires_the_sealed_alias_setter_and_consumer(self):
        from state_schema import BASELINE
        types = json.loads(BASELINE.read_text())['common']
        bodies = json.loads((mediation.OUT / 'all/fairing.json').read_text())['bodies']
        storage = self.gate.checked_storage(types, bodies)
        gaps = [dict(kind='callable-storage', field=k) for k in storage]
        gaps += [dict(kind='unbound-capability', type=t) for t in storage.values()]
        def split(rows):
            return gate.partition(rows, set(), {}, types, set(), storage=storage)
        extra = dict(kind='callable-storage', field='other::height')
        self.assertEqual(split(gaps + [extra])[0], [extra])
        for rows in (gaps[1:], gaps + gaps[:1]):
            with self.assertRaisesRegex(AssertionError, 'Missing or duplicate sealed'):
                split(rows)
        for alias in storage.values():
            raw = dict(types, **{alias: dict(types[alias], type={'resolved_path':{'symbol':'alloc::boxed::Box'}})})
            with self.assertRaisesRegex(AssertionError, 'Grid callback escaped'):
                self.gate.checked_storage(raw, bodies)
        for method, callee in [('cell_height','boxed'), ('fill_with','boxed_ref'), ('show','call1')]:
            name = "layout::Grid::<'a, T>::" + method
            original = next(b for b in bodies if b['id'] == name)
            raw = deepcopy(original)
            next(q for q in raw['blocks'] if q.get('callee','').endswith('::'+callee))['callee'] = 'raw'
            with self.subTest(method=method), self.assertRaisesRegex(AssertionError, 'Grid callback escaped'):
                self.gate.checked_storage(types, [raw if b is original else b for b in bodies])

    def test_boxing_cannot_return_an_unwrapped_callback(self):
        bodies = self.inventory['bodies']
        for method in ('boxed', 'boxed_ref'):
            original = next(b for b in bodies if b['id'] == 'kernel::Callback::<F>::' + method)
            raw = deepcopy(original)
            raw['blocks'][1]['statements'][-1] = '_0 = move _2'
            with self.assertRaisesRegex(AssertionError, 'Detached callback during boxing'):
                self.gate.callback_sites([raw if b is original else b for b in bodies])

    def test_transition_dispatch_cannot_be_replaced_by_a_raw_hook(self):
        bodies = json.loads((mediation.OUT / 'all/fairing.json').read_text())['bodies']
        stage = next(b for b in bodies if b['id'] == 'layout::transit::steer')
        exit_call = next(q for q in stage['blocks'] if 'Callback::<F>::call2' in q.get('callee',''))
        exit_call.update(local_protocol=True, callee='layout::transit::Transit::exit')
        with self.assertRaisesRegex(AssertionError, 'Raw layout callback'):
            self.gate.check_layout_bindings(bodies)

    def test_control_evidence_requires_all_exact_sites(self):
        hits = [dict(kind="unresolved-dispatch", body=b, block=n, callee=c)
                for b, n, c in self.sites]
        self.assertEqual(len(hits), 7)
        extra = [dict(hits[0], block=99), dict(hits[0], body="foreign"),
                 dict(hits[0], callee="other"), dict(hits[0], kind="mutable-input")]
        def split(rows):
            return gate.partition(rows, set(), {}, {}, set(), widget_sites=self.sites)
        self.assertEqual(split(hits + extra)[0], extra)
        for invalid in (hits[:1], hits + hits[:1]):
            with self.assertRaisesRegex(AssertionError, 'Missing or duplicate'):
                split(invalid)

    def test_new_unmediated_public_method_is_rejected(self):
        entry = next(b for b in self.inventory['bodies'] if b['id'].endswith('Radio::draw'))
        raw = deepcopy(entry)
        raw['id'] += '_unchecked'
        raw['blocks'][0]['canonical_callee'] = 'fairing_widgets::raw'
        # No direct GUI argument remains to trigger heuristic discovery.
        raw['argument_count'] = 0
        with self.assertRaisesRegex(AssertionError, 'Unreviewed compiled signature'):
            self.gate.check(dict(self.inventory, bodies=self.inventory['bodies'] + [raw]))

    def test_a_closure_in_a_signature_may_move_down_its_file_and_no_more(self):
        entry = next(b for b in self.inventory['bodies'] if b['id'].endswith('::recent'))
        rest = [b for b in self.inventory['bodies'] if b is not entry]
        place = re.search(r'display\.rs(:\d+:\d+: \d+:\d+)', entry['return_type'])
        def check(old, new):
            moved = dict(entry, return_type=entry['return_type'].replace(old, new))
            self.assertNotEqual(moved, entry)
            self.gate.check_surface(dict(self.inventory, bodies=rest + [moved]), 'all')
        check(place.group(1), ':7:1: 7:9')
        for old, new in ((place.group(), 'other.rs:7:1: 7:9'), ('FilterMap', 'Map')):
            with self.assertRaisesRegex(AssertionError, 'Unreviewed compiled signature'):
                check(old, new)

    def test_control_cannot_be_removed_retyped_or_retargeted(self):
        bodies = self.inventory['bodies']
        entry = next(b for b in bodies if b['id'].endswith('BigButton as kernel::Control>::render'))
        with self.assertRaisesRegex(AssertionError, 'Unreviewed compiled signature'):
            self.gate.check(dict(self.inventory, bodies=[b for b in bodies if b is not entry]))
        for mutation in ('receiver', 'frame', 'raw', 'second_argument'):
            raw = deepcopy(entry)
            shape = raw['locals'][1]['shape']
            if mutation == 'raw':
                shape['id'] = entry['impl_owner']
            elif mutation == 'second_argument':
                raw['argument_count'] += 1
            else:
                shape['arguments'][int(mutation == 'frame')]['value']['id'] = 'foreign'
            with self.assertRaisesRegex(AssertionError, 'Unapproved render signature'):
                self.gate.render(raw)

    def test_control_dispatch_bound_and_denial_branch_are_mandatory(self):
        entry = next(b for b in self.inventory['bodies'] if b['id'] == 'kernel::show')
        for mutation in ('bound', 'branch', 'receiver', 'denial_write', 'policy'):
            raw = deepcopy(entry)
            if mutation == 'bound':
                raw['bounds'] = []
            elif mutation == 'denial_write':
                raw['blocks'][5]['statements'].append('(*_3) = copy _4')
            elif mutation == 'policy':
                raw['blocks'][0]['statements'][0] = '_5 = copy _1'
            elif mutation == 'branch':
                raw['blocks'][1]['terminator'] = 'goto -> bb4'
            else:
                raw['blocks'][0]['arguments'][1]['value'] = 'copy _2'
            with self.assertRaisesRegex(AssertionError, 'Non-exclusive Control'):
                self.gate.check_show(raw)

    def test_receiver_substitution_and_post_dispatch_write_are_rejected(self):
        entry = next(b for b in self.inventory['bodies'] if b['id'].endswith('Radio::draw'))
        for mutate in ('substitute', 'security', 'write'):
            raw = deepcopy(entry)
            if mutate == 'substitute':
                raw['blocks'][0]['arguments'][1]['value'] = 'move _2'
            elif mutate == 'security':
                raw['blocks'][0]['arguments'][0]['value'] = 'copy _1'
            else:
                raw['blocks'][1]['statements'].append('(*_3) = copy _4')
            with self.assertRaises(AssertionError):
                self.gate.wrapper(raw, {})


class EffectControls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        data = json.loads((mediation.OUT / "all/fairing.json").read_text())
        cls.keys = [b for b in data["bodies"] if (b["impl_protocol"] or "").endswith("::PermissionValue")]
        cls.service = {
            "storage_schema": [item for item in data["storage_schema"]
                               if item["id"] == service.REQUEST + "ServiceRequest"],
            "bodies": [body for body in data["bodies"] if body["canonical_id"] in (
                service.EXECUTE, service.HOST, service.HOST + "::Closure", service.GATE,
                service.SETTINGS, service.SETTINGS + "::Closure", service.DECIDE)
                       or body["canonical_id"] in service.ISSUERS
                       or body["canonical_id"].startswith(service.SUBMIT)
                       or body["canonical_id"] in {"fairing::" + p + "::Impl::take" for p in service.TAKE.values()}]
        }
        service.prove("all", [cls.service])
        cls.builder = {
            "bodies": [b for b in data["bodies"] if b["impl_owner"] == builder.BUILDER
                       and b["canonical_id"] in (builder.CHECK, builder.IMPL + "build_protected")],
            "storage_schema": [d for d in data["storage_schema"] if d["local"]],
        }
        builder.prove([cls.builder])
        cls.inputs = [b for b in data["bodies"] if b["canonical_id"] in (
            gate.HOOK, gate.ADMIT, gate.ADMIT + "::Closure")]
        gate.input_binding(cls.inputs)
        cls.hook = next(b for b in data["bodies"] if b["canonical_id"] == gate.HOOK)
        gate.delivery_cut(cls.hook)

    def test_key_substitution_and_metadata_callbacks_are_rejected(self):
        import central_mediation as c
        c.check_keys(self.keys)
        with self.assertRaisesRegex(AssertionError, "Unexpected permission implementation"):
            c.check_keys(self.keys * 2)
        forged = deepcopy(self.keys)
        forged[0]["blocks"][0]["statements"] = ['_2 = const "other"']
        with self.assertRaisesRegex(AssertionError, "registered name"):
            c.check_keys(forged)
        for method in ("Permission::gate", "PermissionBound::required_permission"):
            with self.assertRaisesRegex(AssertionError, "metadata callback"):
                c.check_keys(self.keys + [dict(id="new", impl_protocol=None, blocks=[],
                    protocol_references=[dict(id=c.KERNEL + "protected::" + method)])])

    def test_backend_command_cannot_bypass_dispatcher(self):
        data = deepcopy(self.service)
        data["bodies"].append(dict(id="new", canonical_id="new", blocks=[],
            protocol_references=[dict(id="fairing::services::WifiBackend::set_enabled")]))
        with self.assertRaisesRegex(AssertionError, "Direct backend"):
            service.prove("all", [data])

    def test_every_present_builder_hook_must_reject(self):
        validation = next(b for b in self.builder["bodies"] if b["canonical_id"] == builder.CHECK)
        for block in validation["blocks"]:
            if block["kind"] == "switch":
                with self.subTest(block=block["block"]):
                    mutant = deepcopy(validation)
                    test = mutant["blocks"][block["block"]]
                    test["otherwise"] = test["branches"][0]["target"]
                    with self.assertRaisesRegex(AssertionError, "Installed hook"):
                        builder.checks(mutant)

    def test_added_builder_field_is_not_covered_by_existing_checks(self):
        data = deepcopy(self.builder)
        owner = next(t for t in data["storage_schema"] if t["id"] == builder.BUILDER)
        field = next(f for f in owner["fields"] if builder.CALLABLES.intersection(f["raw_protocols"]))
        owner["fields"].append(dict(field, id=builder.BUILDER + "::untested"))
        with self.assertRaisesRegex(AssertionError, "Unchecked callable"):
            builder.prove([data])

    def test_protected_builder_must_take_validation_success_edge(self):
        body = deepcopy(next(b for b in self.builder["bodies"] if b["canonical_id"] != builder.CHECK))
        body["blocks"][5]["branches"][1]["target"] = 7
        with self.assertRaisesRegex(AssertionError, "validation result"):
            builder.entry(body)

    def test_each_command_requires_its_own_backend_method(self):
        for index, name in service.prove("all", [self.service]).items():
            with self.subTest(variant=name):
                data = deepcopy(self.service)
                b = next(b for b in data["bodies"] if b["canonical_id"] == service.EXECUTE)
                b["blocks"][index[1]]["canonical_callee"] = "fairing::services::Other::write"
                with self.assertRaisesRegex(AssertionError, "redirected"):
                    service.prove("all", [data])

    def test_command_authority_mutations(self):
        def mutate(body, change, reason):
            with self.subTest(reason=reason):
                data = deepcopy(self.service)
                b = next(b for b in data["bodies"] if b["canonical_id"] == body)
                change(b["blocks"])
                with self.assertRaisesRegex(AssertionError, reason):
                    service.prove("all", [data])

        mutate(service.SUBMIT + "host", lambda b: b[1]["successors"].append(0), "replay")
        mutate(service.SUBMIT + "power", lambda b: b[1]["statements"].clear(), "substitution")
        mutate(service.SETTINGS, lambda b: b[2]["branches"][0].update(target=3), "Denial")
        mutate(service.SETTINGS, lambda b: b[3]["statements"].append("_10 = move _1"), "substituted")
        mutate(service.SETTINGS, lambda b: b[10]["successors"].append(0), "Replayed")
        mutate(service.DECIDE, lambda b: b[5].update(statements=["_0 = const true"]), "disagrees")
        mutate(service.GATE, lambda b: b[7]["statements"].__setitem__(0, "_8 = const settings::keys::WIFI_SCAN"),
               "Wrong gate")
        mutate(service.GATE, lambda b: b[0]["branches"].append({"value": "2", "target": 6}),
               "Host command exposed")
        mutate(service.EXECUTE, lambda b: b[23].update(kind="goto", successors=[2]), "replay")

    def test_method_reference_is_not_a_direct_call(self):
        data = deepcopy(self.service)
        data["bodies"].append({"id": "other", "canonical_id": "fairing::other",
                               "blocks": [], "protocol_references": [{"id": service.EXECUTE}]})
        with self.assertRaisesRegex(AssertionError, "Unexpected service command reference"):
            service.prove("all", [data])

    def test_certificate_cannot_cover_an_adjacent_block_or_other_effect(self):
        site = ("body", 3)
        valid = dict(kind="unresolved-dispatch", body="body", block=3)
        adjacent = dict(valid, block=4)
        unrelated = dict(valid, kind="mutable-input")
        residual, evidence = gate.partition([valid, adjacent, unrelated], {site}, {}, {}, set())
        self.assertEqual(residual, [adjacent, unrelated])
        self.assertEqual(len(evidence), 1)

    def test_unsealed_alias_remains_an_obligation(self):
        gap = dict(kind="unbound-capability", type="alias")
        types = {"alias": {"kind": "type_alias", "type": {"resolved_path": {"symbol": "Raw"}}}}
        self.assertEqual(gate.partition([gap], set(), {}, types, {"Sealed"}), ([gap], []))

    def test_edit_observations_cannot_be_substituted(self):
        for owner, index, arg in ((gate.HOOK, 12, 1), (gate.HOOK, 12, 3),
                                  (gate.HOOK, 12, 5), (gate.ADMIT, 2, 1)):
            with self.subTest(body=owner, argument=arg):
                data = deepcopy(self.inputs)
                body = next(b for b in data if b["canonical_id"] == owner)
                arguments = body["blocks"][index]["arguments"]
                arguments[arg] = arguments[0]
                with self.assertRaisesRegex(AssertionError, "Wrong argument"):
                    gate.input_binding(data)

    def test_raw_input_only_moves_behind_the_queued_edits(self):
        def swapped(blocks):
            move = next(b for b in blocks if b.get("canonical_callee") == "core::mem::take")
            move["statements"].reverse()

        def replaced(blocks):
            next(b for b in blocks if b.get("canonical_callee") == "core::mem::take")[
                "canonical_callee"] = "core::mem::replace"

        def delivered_twice(blocks):
            next(b for b in blocks if b.get("canonical_callee", "").endswith("Extend::extend"))[
                "canonical_callee"] = gate.APPEND

        for change in (swapped, replaced, delivered_twice):
            with self.subTest(change=change.__name__):
                data = deepcopy(self.inputs)
                change(next(b for b in data if b["canonical_id"] == gate.HOOK)["blocks"])
                with self.assertRaisesRegex(AssertionError, "Wrong"):
                    gate.input_binding(data)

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

    def test_authority_changes_are_found_whatever_they_are_called(self):
        """The audit's bypasses: a new kernel method that writes, and a call to it from the shell."""
        access = {"local": 1, "type": "&mut access::Access"}

        def body(name, statements=(), callee="", arguments=()):
            block = {"block": 0, "kind": "call" if callee else "return", "statements": list(statements),
                     "location": "x.rs:1:1", "arguments": list(arguments)}
            if callee:
                block["canonical_callee"] = callee
            return {"canonical_id": name, "locals": [{"local": 0, "type": "()"}, access], "blocks": [block]}

        relax = body("fairing::access::knock::Impl::audit_relax", ["((*_1).0: bool) = const false"])
        through = body("fairing::access::Impl::helper", callee=relax["canonical_id"])
        frame = body("fairing::shell::update::Impl::update_cursor", callee=through["canonical_id"])
        outside = body("fairing::shell::update::Impl::poke", ["((*_1).9: access::AccessMode) = const Off"])
        swapped = body("fairing::shell::update::Impl::swap", callee="core::mem::swap",
                       arguments=[{"type": "&mut access::Access"}])
        named = {b["canonical_id"]: b for b in (relax, through, frame, outside, swapped)}
        kinds = sorted((gap["kind"], gap["body"].rsplit("::", 1)[1]) for gap in gate.authority_gaps(named))
        self.assertEqual(kinds, [("authority-change", "update_cursor"), ("authority-handed-out", "swap"),
                                 ("authority-write-outside-kernel", "poke")])
        # Without the write there is nothing to find, so the finding is the write's.
        relax["blocks"][0]["statements"] = []
        self.assertNotIn("update_cursor", [g["body"].rsplit("::", 1)[1] for g in gate.authority_gaps(named)])

    def test_a_foreign_call_is_refused_until_its_callee_is_classified(self):
        """The audit's bypasses that no name selected: clipboard, URL, environment, a socket."""
        table = json.loads(gate.FOREIGN.read_text())

        def body(callee, local="()"):
            return {"canonical_id": "fairing::shell::update::Impl::update_cursor",
                    "locals": [{"local": 0, "type": local}], "blocks": [{"canonical_callee": callee}]}

        for callee in ("egui::context::Impl::copy_text", "egui::context::Impl::open_url",
                       "egui::context::Impl::send_viewport_cmd", "std::env::set_var",
                       "std::os::unix::net::Impl::connect", "std::process::Impl::spawn",
                       "arboard::Impl::set_text", "core::mem::transmute", "core::ptr::write"):
            self.assertEqual(gate.unclassified([body(callee)], table), [callee])
        # A classified effect is counted at its site, so a new site is not in the reviewed map.
        for callee in ("egui::context::Impl::output_mut", "egui::memory::Impl::request_focus",
                       "std::env::var", "std::sync::mpsc::Impl::send", "std::time::Impl::now"):
            self.assertEqual(gate.unclassified([body(callee)], table), [])
            self.assertEqual(list(gate.inventory([body(callee)], table)),
                             ["fairing::shell::update::Impl::update_cursor -> " + callee])
        # Frame and value calls leave no site, and product calls are not foreign.
        for callee in ("egui::painter::Impl::rect_filled", "core::option::Impl::map", "fairing::shell::x"):
            self.assertEqual(gate.inventory([body(callee)], table), {})
        # A closure holding the host's output or focus is pinned by its compiled body.
        for held in ("egui::PlatformOutput", "&mut egui::Memory", "&mut egui::Options"):
            first = body("core::option::Impl::map", held)
            first["blocks"][0].update(statements=[], terminator="return")
            second = deepcopy(first)
            second["blocks"][0]["statements"] = ["((*_1).3: Vec<OutputCommand>) = move _2"]
            self.assertEqual(len(gate.inventory([first], table)), 1)
            self.assertNotEqual(gate.inventory([first], table), gate.inventory([second], table))
        # A calling value is an obligation of its own, whatever holds it.
        self.assertEqual(gate.foreign_class("core::ops::function::Fn::call", table), "dispatch")

    def test_a_static_is_refused_until_it_is_reviewed(self):
        reviewed = set(json.loads(gate.STATICS.read_text())["statics"])
        crate = {"crate": "fairing", "skipped_non_functions": [
            "shell::GRANTED:Static { safety: Safe, mutability: Not, nested: false }",
            "shell::LEVELS::{constant#0}::{closure#1}::__RUST_STD_INTERNAL_VAL:Static { safety: Safe, mutability: Not, nested: false }",
            "shell::LIMIT:Const { is_type_const: false }"]}
        found = gate.statics([crate])
        self.assertEqual(found, ["fairing::shell::GRANTED",
                                 "fairing::shell::LEVELS::{constant}::{closure}::__RUST_STD_INTERNAL_VAL"])
        self.assertFalse(set(found) & reviewed)

    def test_new_or_changed_unmapped_type(self):
        for name in ("fairing::NewQueue", "fairing::osk::route::Route"):
            with self.assertRaisesRegex(SystemExit, "Unclassified state"):
                check_unmapped({"all": {name: {"proof_input": None, "fields": []}}},
                               json.loads(gate.POLICY.with_name("unmapped-state.json").read_text()))


if __name__ == "__main__":
    unittest.main()

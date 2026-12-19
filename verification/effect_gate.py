"""Review compiled effects independently of callback registration and state schema."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

from validation import require

POLICY = Path(__file__).with_name("effect-sites.json")
HOOK = "fairing::osk::inject::Impl::input_hook"
ADMIT = "fairing::osk::inject::admits"
RULE = "fairing::shell::input_route::admits_edit"
APPEND = "alloc::vec::Impl::append"


def mutable_input(body):
    return any(needle in local["type"] for local in body["locals"] for needle in (
            "&mut egui::RawInput", "&mut egui::InputState", "&mut std::vec::Vec<egui::Event>",
            "&mut egui::Event", "*mut egui::", "&mut [egui::Event]"))


def inventory(bodies):
    """Track mutable egui input access even in private helpers and closures."""
    sites = Counter()
    for body in bodies:
        owner = body["canonical_id"]
        if mutable_input(body) or owner.startswith(("fairing::osk::inject::", "fairing::osk::press::")):
            # Include assignments, operands and branches. A second write in an
            # already reviewed helper must invalidate the review too.
            mir = [(b["statements"], b["terminator"]) for b in body["blocks"]]
            stable = re.sub(r'[^ {}]*?\.rs:\d+:\d+: \d+:\d+', '<span>', json.dumps(mir))
            sites[owner + " " + hashlib.sha256(stable.encode()).hexdigest()] += 1
        for block in body["blocks"]:
            callee = block.get("canonical_callee", "")
            if callee.startswith(("fairing::services::", "fairing::access::auth::Authenticator::",
                                  "std::process::", "std::net::", "std::fs::")) or callee.endswith((
                    "::install_session", "::install_authenticator", "::revoke_edits",
                    "::input_mut", "::input_mut_for", "::input_hook", "::bind_request")):
                sites[owner + " -> " + callee] += 1
    return dict(sorted(sites.items()))


def delivery_cut(body):
    """Explore all compiled CFG paths with a single consumable approval."""
    blocks = {b["block"]: b for b in body["blocks"]}
    calls = [b for b in blocks.values() if b.get("canonical_callee") == ADMIT]
    require(len(calls) == 1, "Expected one edit decision")
    call = calls[0]
    branch = blocks[call["successors"][0]]
    result = call["terminator"].split(" = ", 1)[0]
    require(branch["kind"] == "switch" and not branch["statements"]
            and branch["discriminant"] in ("move " + result, "copy " + result)
            and [arm["value"] for arm in branch["branches"]] == ["0"],
            "Edit dispatch must branch directly on the admission result")
    seen = set()
    work = [(0, False)]
    delivered = False
    while work:
        index, approved = work.pop()
        if (index, approved) in seen:
            continue
        seen.add((index, approved))
        block = blocks[index]
        require(block["kind"] != "unsupported", "Unsupported edit control flow")
        if index == branch["block"]:
            # No path can enter the true branch through a forged predecessor.
            require([b["block"] for b in blocks.values() if index in b["successors"]]
                    == [call["block"]], "Alternate edit decision predecessor")
            work.extend([(branch["otherwise"], True), (branch["branches"][0]["target"], False)])
            continue
        if block.get("canonical_callee") == APPEND:
            require(approved, "Unmediated edit delivery")
            approved = False
            delivered = True
        work.extend((succ, approved) for succ in block["successors"])
    require(delivered, "Missing edit delivery")


def check(profile, crates):
    bodies = [body for crate in crates for body in crate["bodies"]]
    if profile == "all":
        for name in (HOOK, ADMIT, RULE):
            require(sum(b["canonical_id"] == name for b in bodies) == 1, "Missing or ambiguous " + name)
        by_name = {b["canonical_id"]: b for b in bodies}
        delivery_cut(by_name[HOOK])
        input_binding(bodies)
        require(any(b.get("canonical_callee") == RULE for b in by_name[ADMIT]["blocks"]),
                "Edit admission detached from production rule")
    actual = inventory(bodies)
    expected = json.loads(POLICY.read_text())[profile]
    require(actual == expected, f"Unreviewed effect sites ({profile}): " +
            str(sorted(set(actual.items()) ^ set(expected.items()))[:12]))
    return len(actual)


def obligations(graph, legacy_fields):
    """Collect unresolved effects from MIR, never from a reviewed baseline.

    Reachability gives a diagnostic witness, not permission. A private body with
    no resolved public caller can still be reached by dynamic dispatch.
    """
    import mediation as m
    bodies, nodes, edges, _, callbacks, _, boundaries, unsupported, _ = graph
    roots = [(name, 0) for name, body in bodies.items()
             if body["public"] and not body["closure"] and name != m.GUARD]
    require(roots and nodes, "Missing compiler roots or blocks")
    previous = m.reachable(roots, edges)
    gaps = [{"kind": "callable-storage", "field": field} for field in legacy_fields]
    gaps.extend(dict(item, kind="unsupported") for item in unsupported)
    gaps.extend(item for item in boundaries if item["kind"] == "unresolved-closure")
    # delivery_cut proves append control flow only. Other methods that obtain
    # mutable input need their own evidence even without a call terminator.
    for name, body in bodies.items():
        if mutable_input(body) and body["canonical_id"] != HOOK:
            gaps.append({"kind": "mutable-input", "body": name})
    candidates = set(callbacks)
    for node, block in nodes.items():
        if block["kind"] != "call":
            continue
        name, index = node
        owner = bodies[name]["canonical_id"]
        callee = block.get("canonical_callee", "")
        # The command proof ends at the user policy and trusted host,
        # so keep their actual entry calls as independent obligations.
        if callee == "fairing::services::request::Impl::execute" or callee.startswith("fairing::services::request::Impl::submit_"):
            kind = "command-authority-source"
        elif callee.startswith(("std::fs::", "std::process::", "std::net::")):
            kind = "system-call"
        elif callee.startswith(("fairing::services::", "fairing::access::auth::")) and block["local_protocol"]:
            kind = "service-or-auth-protocol"
        elif callee.endswith(("::install_session", "::install_authenticator", "::revoke_edits",
                              "::input_mut", "::input_mut_for", "::input_hook", "::bind_request")):
            kind = "authority-or-input"
        elif node in candidates or not callee:
            kind = "unresolved-dispatch"
        else:
            continue
        path = []
        step = node
        while step in previous:
            if not path or path[-1] != step[0]:
                path.append(step[0])
            step = previous[step]
        gaps.append({"kind": kind, "body": name, "owner": owner, "block": index,
                     "callee": callee or block["callee"], "location": block["location"],
                     "public_path_without_dispatch": path[::-1]})
    return gaps


def partition(gaps, guarded, commands, types, carriers, hooks=frozenset(), widget_sites=frozenset(), storage=None, once_sites=frozenset()):
    """Discharge only exact compiled sites with the matching proof kind."""
    storage = storage or {}
    remaining, evidence = [], []
    for gap in gaps:
        site = (gap.get("body"), gap.get("block"))
        kind = gap["kind"]
        if kind == "unresolved-dispatch" and (*site, gap.get("callee")) in widget_sites:
            proof = "sealed-control-dispatch"
        elif kind == "unresolved-dispatch" and (*site, gap.get("callee")) in once_sites:
            proof = "bound-authorized-once"
        elif kind == "unresolved-dispatch" and site in guarded:
            proof = "fresh-protected-bridge"
        elif kind == "service-or-auth-protocol" and site in commands:
            proof = "command-origin-and-gate:" + commands[site]
        elif kind == "callable-storage" and gap["field"] in storage:
            proof = "sealed-callback-storage"
        elif kind == "unbound-capability" and gap["type"] in storage.values():
            proof = "sealed-callback-alias"
        elif kind == "callable-storage" and gap["field"] in hooks:
            proof = "absent-at-protected-construction"
        elif kind == "unbound-capability" and types[gap["type"]]["kind"] == "type_alias":
            # A direct alias of a sealed carrier cannot expose its payload.
            target = types[gap["type"]]["type"].get("resolved_path", {}).get("symbol")
            if target not in carriers:
                remaining.append(gap)
                continue
            proof = "opaque-carrier:" + target
        else:
            remaining.append(gap)
            continue
        evidence.append(dict(gap, proof=proof))
    require(len(gaps) == len(remaining) + len(evidence), "Incomplete effect accounting")
    require({(g["body"], g["block"]) for g in evidence
             if g["kind"] == "service-or-auth-protocol"} == set(commands),
            "Missing compiled service effect")
    for proof, key, expected in [('sealed-callback-storage', 'field', storage.keys()),
                                 ('sealed-callback-alias', 'type', storage.values())]:
        require(sorted(g[key] for g in evidence if g["proof"] == proof) == sorted(expected),
                'Missing or duplicate sealed callback evidence')
    require({g["field"] for g in evidence if g["proof"] == "absent-at-protected-construction"} == hooks,
            "Builder field missing from callable storage inventory")
    matched = [(g["body"], g["block"], g["callee"]) for g in evidence
               if g["proof"] == "sealed-control-dispatch"]
    require(len(matched) == len(widget_sites) and set(matched) == widget_sites,
            "Missing or duplicate compiled control branch")
    matched = [(g["body"], g["block"], g["callee"]) for g in evidence
               if g["proof"] == "bound-authorized-once"]
    require(len(matched) == len(once_sites) and set(matched) == once_sites,
            "Missing or duplicate admitted action")
    return remaining, evidence


def input_binding(bodies):
    """Bind the approved queue and actual arguments to the production predicate."""
    from contract_types import Values
    from service_proof import call, branch
    unique = {b["canonical_id"]: b for b in bodies}
    by_id = {"fairing::" + b["id"]: b for b in bodies}
    adapter = unique[ADMIT]["blocks"]
    require(len(adapter) == 4 and not any(b["statements"] for b in adapter)
            and [b["successors"] for b in adapter] == [[1], [2], [3], []]
            and adapter[3]["kind"] == "return", "Unexpected edit adapter control flow")
    for i, block in enumerate(adapter[:2]):
        require(block["canonical_callee"] == "core::option::Impl::map_or"
                and [arg["value"] for arg in block["arguments"][:2]] == [f"copy _{1+i}", "const 0_u64"]
                and block["terminator"].startswith(f"_{7+i} = "), "Incorrect editor identity")
        closure, = block["closure_arguments"]
        read, ret = by_id[closure]["blocks"]
        call(read, "egui::id::Impl::value", ["move _3"], "_0")
        require(read["statements"] == ["_3 = &_2"] and read["successors"] == [1]
                and ret["kind"] == "return" and not ret["statements"], "Editor identity substituted")
    call(adapter[2], RULE, ["move _7", "move _8", "copy _3", "copy _4", "copy _5", "copy _6"], "_0")
    hook = unique[HOOK]
    b = hook["blocks"]
    values = Values(hook)
    raw = "egui::data::input::raw_input::RawInput::"
    plugin = "fairing::osk::inject::InjectPlugin::"
    get = values.local(9)
    require(get[:2] == ("call", "std::collections::hash::map::Impl::get_mut") and get[3] == (
        ("reference", ("field", ("parameter", 1), plugin + "edits", 2)),
        ("reference", ("field", ("parameter", 3), raw + "viewport_id", 0))),
        "Wrong viewport or plugin queue")
    call(b[0], "egui::context::Impl::memory", ["copy _2", "egui::Memory::focused"], "_5")
    require(b[3]["statements"] == ["_12 = discriminant(_9)"]
            and b[3]["discriminant"] == "move _12" and {"value": "1", "target": 4} in b[3]["branches"]
            and b[4]["statements"][0] == "_8 = move ((_9 as Some).0: &mut osk::inject::Edits)"
            and sum(s.startswith("_8 = ") for x in b for s in x["statements"]) == 1,
            "Wrong edit buffer")
    require(b[12]["statements"] == [
        "_26 = copy ((*_8).0: std::option::Option<egui::Id>)", "_27 = copy ((*_8).1: u64)",
        "_28 = copy ((*_1).1: u64)", "_29 = copy ((*_3).10: bool)", "_30 = copy _15"]
        and values.local(28)[2] == plugin + "generation" and values.local(29)[2] == raw + "focused",
        "Wrong edit target, generation or activity")
    call(b[12], ADMIT, ["move _26", "copy _5", "move _27", "move _28", "move _29", "move _30"], "_25")
    require(branch(b[9], "_16", True) == 10 and branch(b[9], "_16", False) == 11
            and b[10]["statements"] == ["_15 = const true"] and b[10]["successors"] == [12]
            and b[11]["terminator"].startswith("_15 = ") and b[11]["successors"] == [12]
            and b[8]["canonical_callee"].endswith("Iterator::any") and b[8]["terminator"].startswith("_16 = "),
            "Redirection observation bypassed")
    require(branch(b[13], "_25", True) == 14 and branch(b[13], "_25", False) == 15,
            "Approval and denial inverted")
    call(b[14], APPEND, ["move _32", "copy _33"], "_31")
    call(b[15], "alloc::vec::Impl::clear", ["move _35"], "_34")
    require(b[14]["statements"] == ["_32 = &mut ((*_3).7: std::vec::Vec<egui::Event>)",
                                    "_33 = &mut ((*_8).2: std::vec::Vec<egui::Event>)"]
            and b[15]["statements"] == ["_35 = &mut ((*_8).2: std::vec::Vec<egui::Event>)"]
            and values.local(32)[1][2] == raw + "events", "Wrong delivery buffer")


def concrete_receiver(block, bodies):
    """Require the same rustc closure definition on receiver, Self and call edge."""
    if (not block.get('callable_trait') or block.get('indirect_function')
            or block.get('canonical_callee') not in {
                'core::ops::function::Fn::call', 'core::ops::function::FnOnce::call_once'}):
        return None
    shape = block['argument_values'][0].get('shape', {})
    if shape.get('kind') == 'reference' and not shape['mutable']:
        shape = shape['value']
    if shape != {'kind': 'closure-data'}:
        return None
    objects = block['argument_objects'][0]
    if len(objects) != 1 or [g['objects'] for g in block['generic_objects'] if g['index']==0] != [objects]:
        return None
    target = objects[0].get('id')
    if (objects != [{'id':target, 'kind':'definition', 'local':True, 'protocol':None}]
            or block['closure_arguments'] != [target] or not bodies.get(target, {}).get('closure')):
        return None
    return target


def widget_origins(bodies, entries):
    """Trace direct, synchronous widget ancestry. Never use ancestry as a grant."""
    import widget_gate as w
    from collections import defaultdict
    parents = defaultdict(set)
    opaque = set()
    starts = set()
    names = defaultdict(set)
    for name, body in bodies.items():
        names[body['canonical_id']].add(name)
    for name, body in bodies.items():
        direct = Counter()
        if not body['closure'] and body['impl_protocol'] == w.CONTROL and body['id'] in entries:
            starts.add(name)  # render consumes Approved, checked by widget_gate.render
        elif body['public'] or body['impl_protocol'] and not body['closure']:
            opaque.add(name)
        for q in body['blocks']:
            if q['kind'] != 'call':
                continue
            if q['local_callee']:
                target = body['crate']+'::'+q['callee']
                if target in bodies:
                    parents[target].add(name)
                    direct[bodies[target]['canonical_id']] += 1
            receiver = concrete_receiver(q, bodies)
            for target in q['closure_arguments']:
                if target == receiver:
                    parents[target].add(name)
                elif (body['crate']=='fairing_widgets' and body['id'] in entries
                      and q.get('canonical_callee') == w.DISPATCH and q['block']==0):
                    starts.add(target)  # wrapper verified to pass its own operation
                else:
                    opaque.add(target)  # may be forwarded or scheduled
        # A function item used as a value may have other callers.
        refs = Counter(r['id'] for r in body['protocol_references'] if not r['protocol'])
        for symbol in refs - direct:
            opaque.update(names[symbol])

    def trace(name):
        todo, seen, roots, uncertain = [name], set(), set(), set()
        while todo:
            item = todo.pop()
            if item in seen:
                continue
            seen.add(item)
            if item in starts:
                roots.add(item)
            if item in opaque or not parents[item] and item not in starts:
                uncertain.add(item)
            if item not in starts:
                todo.extend(parents[item])
        return {'approved_entries':sorted(roots), 'other_or_unknown_roots':sorted(uncertain)}
    return trace


LOCAL_CALL = 'local-closure-call'


def encloses(bodies, target, caller):
    """Whether the item that defines `target` is `caller` or lexically contains it."""
    owner = bodies[target].get('lexical_parent')
    seen = set()
    while caller in bodies and caller not in seen:
        if caller == owner:
            return True
        seen.add(caller)
        caller = bodies[caller].get('lexical_parent')
    return False


IMPL_CALL = 'resolved-implementation-call'
CLOSED_CALL = 'closed-trait-dispatch'
VALUE_CALL = 'value-only-generic-call'


def product_call(name, block, bodies, closed):
    """A call of a product trait method that reaches product code only, or hands over nothing.

    The first two proofs name bodies in this inventory, and obligations()
    collects the sinks, dispatches and input accesses of each such body by
    itself. The third leaves the implementation to the caller's type and shows
    that it receives values of that type and scalars only.
    """
    if not block.get('local_protocol') or block.get('indirect_function') or block.get('closure_arguments'):
        return None
    crate = name.split('::', 1)[0]
    if crate + '::' + block.get('operand', '') in bodies:
        # rustc resolved the implementation: the operand names one compiled body.
        return IMPL_CALL
    trait, method = block['canonical_callee'].rsplit('::', 1)
    if trait == block['canonical_trait'] and trait in closed:
        written = sum(body['impl_protocol'] == trait and not body['closure']
                      and body['id'].endswith('>::' + method) for body in bodies.values())
        default = any(body['canonical_id'] == block['canonical_callee'] and not body['impl_protocol']
                      for body in bodies.values())
        # Every implementation is local, and each one has a compiled body for this method.
        if closed[trait] and (written == closed[trait] or default and written <= closed[trait]):
            return CLOSED_CALL
        return None
    passed = block['argument_values'] + [block['destination_value']]
    if all(not v.get('projections') and v.get('shape', {}).get('kind') in ('parameter', 'scalar') for v in passed):
        return VALUE_CALL
    return None


FORWARDED = 'forwarded-callable-parameter'


def forwarded(name, block, bodies, hidden):
    """A call of the function's own parameter, filled at every call site with a closure written there.

    The function belongs to a type that code outside the crate cannot name,
    and it is never taken as a value, so the compiled call sites are all of
    them. obligations() collects the effects of each closure at its own body.
    """
    from auth_flow import source
    body, crate = bodies[name], name.split('::', 1)[0]
    if body['impl_owner'] not in hidden or body['closure'] or not block.get('callable_trait'):
        return None
    by = {b['id']: b for n, b in bodies.items() if n.startswith(crate + '::')}
    held = source(by, body, block['arguments'][0]['value'])
    if len(held) != 1 or held[0][0] != 'parameter' or held[0][2] != body['id']:
        return None
    # The function itself, not an item declared inside it.
    calls, used = 0, re.compile(re.escape(body['id']) + r'(::<|[^:\w]|$)')
    for caller in bodies.values():
        for step in caller['blocks']:
            if step.get('callee') == body['id'] and not step['cleanup']:
                passed = step['arguments'][held[0][1] - 1]['value']
                built = [t for b in caller['blocks'] for t in b['statements']
                         if t.startswith(passed.removeprefix('move ') + ' = ')]
                if not passed.startswith('move ') or len(built) != 1 or ' = {closure@' not in built[0]:
                    return None
                calls += 1
            elif any(used.search(text) for text in step['statements'] + [step.get('terminator', '')]):
                return None
    return FORWARDED if calls else None


def classify_calls(graph, gaps, entries, closed=None, hidden=frozenset()):
    """Separate the proof of a calculation from evidence about its callers."""
    bodies, nodes, edges = graph[:3]
    closed = closed or {}
    trace = widget_origins(bodies, set(entries))
    pending, calculations = [], []
    for gap in gaps:
        if gap['kind'] != 'unresolved-dispatch':
            pending.append(dict(gap, widget_origin=trace(gap['body'])) if gap.get('body') in bodies else gap)
            continue
        name = gap['body']
        site = (name, gap['block'])
        block = nodes[site]
        target = concrete_receiver(block, bodies)
        record = dict(gap, widget_origin=trace(name))
        if target:
            record['resolved_receiver'] = target
            tree = bodies[target].get('calculation_tree')
            if (tree and tree[0] == bodies[target]['id'] and (site,(target,0)) in edges
                    and gap['callee'] == block['canonical_callee']):
                calculations.append(dict(record, proof='read-only-mir', callees=tree))
                continue
            if ((site, (target, 0)) in edges and gap['callee'] == block['canonical_callee']
                    and encloses(bodies, target, name)):
                # The callee is one closure written in the same item. The call
                # runs that body and nothing else, and obligations() collects
                # every sink, dispatch and input access of that body by itself.
                calculations.append(dict(record, proof=LOCAL_CALL))
                continue
            # The call is resolved, but the closure comes from another item.
            record['kind'] = 'resolved-call-effect'
        elif gap['callee'] == block.get('canonical_callee') and (
                product_call(name, block, bodies, closed) or forwarded(name, block, bodies, hidden)):
            calculations.append(dict(record, proof=product_call(name, block, bodies, closed) or FORWARDED))
            continue
        pending.append(record)
    require(len(gaps)==len(pending)+len(calculations), 'Incomplete calculation accounting')
    return pending, calculations

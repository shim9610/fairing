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


FOREIGN = Path(__file__).with_name("foreign-calls.json")
STATICS = Path(__file__).with_name("statics.json")
PRODUCT = ("fairing::", "fairing_widgets::")
# A closure handed one of these holds the host's output, focus or options directly, so a
# field write there is an effect that no call names.
HOST_STATE = ("egui::PlatformOutput", "&mut egui::Memory", "&mut egui::Options")


def foreign_class(callee, table):
    """The reviewed class of a callee outside the product crates. Default: refused."""
    if not callee or callee.startswith(PRODUCT):
        return None
    parts = callee.split("::")
    module, rest = "::".join(parts[:2]), "::".join(parts[2:])
    if module in table["modules"]:
        return "value"
    return table["calls"].get(module, {}).get(rest, "unclassified")


def unclassified(bodies, table):
    return sorted({block["canonical_callee"] for body in bodies for block in body["blocks"]
                   if foreign_class(block.get("canonical_callee", ""), table) == "unclassified"})


def statics(crates):
    """Every static the compiler holds for the product crates, thread-locals included."""
    found = set()
    for crate in crates:
        for item in crate["skipped_non_functions"]:
            # A path may hold "::"; the kind follows the last single colon.
            name, kind = item.rsplit(":Static", 1) if ":Static" in item else (item, "")
            if kind:
                found.add(re.sub(r"\{(closure|constant)#\d+\}", r"{\1}", crate["crate"] + "::" + name))
    return sorted(found)


def inventory(bodies, table=None):
    """Track mutable egui input access even in private helpers and closures."""
    table = table or json.loads(FOREIGN.read_text())
    sites = Counter()
    for body in bodies:
        owner = body["canonical_id"]
        if mutable_input(body) or owner.startswith(("fairing::osk::inject::", "fairing::osk::press::")) or any(
                needle in local["type"] for local in body["locals"] for needle in HOST_STATE):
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
                    "::input_mut", "::input_mut_for", "::input_hook", "::bind_request")) or (
                    foreign_class(callee, table) == "effect"):
                sites[owner + " -> " + callee] += 1
    return dict(sorted(sites.items()))


ACCESS = "access::Access"
KERNEL = "fairing::access::"
ATOMIC = re.compile(r"core::sync::atomic::.*::(store|swap|fetch_\w+|compare_exchange\w*)$")


def authority_writers(bodies):
    """Find from MIR the bodies that can change what the access kernel holds.

    A body writes when it assigns into, or mutably borrows part of, an `Access`
    it holds by value or by `&mut`, or when it is kernel code that stores to an
    atomic. A kernel body that calls a writer is one as well. No name selects
    a body here: a new method that writes is found, whatever it is called.
    """
    writers, calls = set(), {}
    for body in bodies:
        owner = body["canonical_id"]
        held = [local["local"] for local in body.get("locals", ()) if local["type"] in (ACCESS, "&mut " + ACCESS)]
        places = tuple(text for n in held for text in (f"(*_{n})", f"(_{n}."))
        for block in body.get("blocks", ()):
            callee = block.get("canonical_callee", "")
            if callee:
                calls.setdefault(owner, set()).add(callee)
            if owner.startswith(KERNEL) and ATOMIC.search(callee):
                writers.add(owner)
            for statement in block["statements"]:
                target, _, value = statement.partition(" = ")
                if (target.startswith("(") and any(place in target for place in places)) or (
                        value.startswith("&mut ") and any(place in value for place in places)):
                    writers.add(owner)
    grew = True
    while grew:
        grew = False
        for owner, callees in calls.items():
            if owner not in writers and owner.startswith(KERNEL) and callees & writers:
                writers.add(owner)
                grew = True
    return writers


def authority_gaps(bodies):
    """Every way code outside the kernel can change the kernel's state is an obligation."""
    writers = authority_writers(bodies.values())
    gaps = [{"kind": "authority-write-outside-kernel", "body": name}
            for name, body in bodies.items() if body["canonical_id"] in writers
            and not body["canonical_id"].startswith(KERNEL)]
    for name, body in bodies.items():
        if body["canonical_id"].startswith(KERNEL):
            continue
        for block in body.get("blocks", ()):
            callee = block.get("canonical_callee", "")
            site = {"body": name, "owner": body["canonical_id"], "block": block["block"],
                    "callee": callee or block.get("callee", ""), "location": block["location"]}
            if callee in writers:
                gaps.append(dict(site, kind="authority-change"))
            elif block["kind"] == "call" and not callee.startswith(KERNEL) and any(
                    argument["type"] == "&mut " + ACCESS for argument in block.get("arguments", ())):
                gaps.append(dict(site, kind="authority-handed-out"))
            for statement in block["statements"]:
                if statement.partition(" = ")[0].endswith(": " + ACCESS + ")"):
                    gaps.append(dict(site, kind="authority-replaced", callee=""))
    return gaps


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
    table = json.loads(FOREIGN.read_text())
    unknown = unclassified(bodies, table)
    require(not unknown, f"Unclassified foreign call ({profile}): " + str(unknown[:12]))
    reviewed = json.loads(STATICS.read_text())
    require(all(entry.get("holds") and entry.get("boundary") for entry in reviewed["statics"].values()),
            "A reviewed static needs what it holds and its boundary")
    found = statics(crates)
    require(found == sorted(reviewed["statics"]), f"Unreviewed static ({profile}): " +
            str(sorted(set(found) ^ set(reviewed["statics"]))[:12]))
    actual = inventory(bodies, table)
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
    table = json.loads(FOREIGN.read_text())
    named = set()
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
        elif node in candidates or not callee or foreign_class(callee, table) == "dispatch":
            kind = "unresolved-dispatch"
        else:
            continue
        named.add(node)
        path = []
        step = node
        while step in previous:
            if not path or path[-1] != step[0]:
                path.append(step[0])
            step = previous[step]
        gaps.append({"kind": kind, "body": name, "owner": owner, "block": index,
                     "callee": callee or block["callee"], "location": block["location"],
                     "public_path_without_dispatch": path[::-1]})
    # A site the names above already hold keeps its own proof; the rest are new.
    gaps.extend(gap for gap in authority_gaps(bodies) if (gap["body"], gap.get("block")) not in named
                or gap["kind"] != "authority-change")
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
    require(branch(b[13], "_25", True) == 14 and branch(b[13], "_25", False) == 17,
            "Approval and denial inverted")
    events = "std::vec::Vec<egui::Event>"
    # Approved: this pass's raw input moves behind the queued edits, in the queue that the one
    # delivery below appends, so the edits tapped earlier come first and nothing else enters.
    call(b[14], "core::mem::take", ["copy _34"], "_33")
    call(b[15], "core::iter::traits::collect::Extend::extend", ["move _32", "move _33"], "_31")
    call(b[16], APPEND, ["move _36", "copy _37"], "_35")
    call(b[17], "alloc::vec::Impl::clear", ["move _39"], "_38")
    require(b[14]["statements"] == [f"_32 = &mut ((*_8).2: {events})", f"_34 = &mut ((*_3).7: {events})"]
            and b[14]["successors"] == [15] and not b[15]["statements"] and b[15]["successors"] == [16]
            and b[16]["statements"] == [f"_36 = &mut ((*_3).7: {events})", f"_37 = &mut ((*_8).2: {events})"]
            and b[17]["statements"] == [f"_39 = &mut ((*_8).2: {events})"]
            and values.local(34)[1][2] == raw + "events" and values.local(36)[1][2] == raw + "events",
            "Wrong delivery buffer")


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


STORED = 'stored-capability-accounted'
NARROWED = 'input-removed-or-privately-queued'
HOST_READ = 'host-called-file-read'
UNHELD = 'alias-names-no-stored-field'
RENDERED = 'foreign-object-read-only-in-approved-render'
STATE = {'core::any::Any', 'core::marker::Send', 'core::marker::Sync'}
EXECUTABLE = ('core::ops::function::Fn', 'core::ops::function::FnMut', 'core::ops::function::FnOnce')
QUEUE = 'std::vec::Vec<egui::Event>'
REMOVAL = {'alloc::vec::Impl::retain', 'alloc::vec::Impl::clear'}
READS = {'std::fs::read': None, 'std::fs::read_to_string': None, 'std::fs::read_dir': None,
         'std::fs::Impl::path': '&std::fs::DirEntry', 'std::fs::Impl::file_type': '&std::fs::DirEntry',
         'std::fs::Impl::is_dir': '&std::fs::FileType', 'std::fs::Impl::is_file': '&std::fs::FileType'}


def exposed(item, carriers, product, open_calls):
    """Executable leaves of a declared type that nothing accounts for.

    A leaf inside a checked carrier runs only through the carrier's checked
    call. `dyn Any` is application state: its one method is `type_id`, which
    core implements for every type. An object of a product trait can do
    nothing but receive that trait's calls, so it is accounted for when no
    compiled call of the trait is left open.
    """
    found = []

    def walk(value):
        if isinstance(value, list):
            for part in value:
                walk(part)
        elif isinstance(value, dict):
            path = value.get('resolved_path')
            if isinstance(path, dict) and path.get('symbol') in carriers:
                return
            if 'function_pointer' in value or value.get('symbol') in EXECUTABLE:
                found.append(value.get('symbol', 'fn'))
            for trait in value.get('dyn_trait', {}).get('traits', []):
                symbol = trait['trait'].get('symbol') or ''
                if symbol not in STATE and symbol not in EXECUTABLE and (
                        not symbol.startswith(product) or symbol in open_calls):
                    found.append(symbol)
            for part in value.values():
                walk(part)

    walk(item)
    return found


def narrowed(bodies, private):
    """Bodies that hold mutable input and can only remove from it, or that write a private queue.

    `private` lists the event vectors a product type keeps in a non-public
    field, as (type, field index). Such a queue is not egui's input. What
    leaves it is judged where it is delivered: the hook's append by
    delivery_cut, and a frame's input by the hook like any host input.
    Input egui owns may be read, emptied, filtered with `retain`, handed to
    another body proved here, or have its pointer state reset to the default.
    """
    from auth_flow import BORROW, captures
    by = {body['id']: body for body in bodies}
    kind = lambda body: BORROW.sub('', body['locals'][1]['type'])

    def queues(body):
        """Locals that borrow a private queue, directly or through a capture."""
        own = set()
        for block in body['blocks']:
            for text in block['statements']:
                direct = re.fullmatch(r'_(\d+) = &mut \(\(\*_(\d+)\)\.(\d+): ' + re.escape(QUEUE) + r'\)', text)
                taken = re.fullmatch(r'_(\d+) = no_retag copy \(\(\*_1\)\.(\d+): &mut ' + re.escape(QUEUE) + r'\)', text)
                if direct and (BORROW.sub('', body['locals'][int(direct[2])]['type']).split('<')[0],
                               int(direct[3])) in private:
                    own.add(int(direct[1]))
                elif taken and body['closure']:
                    parent = by[body['lexical_parent'].split('::', 1)[1]]
                    built = [t for b in parent['blocks'] for t in b['statements'] if ' = ' + kind(body) + ' {' in t]
                    passed = captures(built[0])[int(taken[2])] if len(built) == 1 else ''
                    if re.fullmatch(r'move _\d+', passed) and int(passed[6:]) in queues(parent):
                        own.add(int(taken[1]))
        return own

    def keeps(body, proven):
        places = {i for i, local in enumerate(body['locals']) if mutable_input({'locals': [local]})}
        own = queues(body)
        for block in body['blocks']:
            if block['cleanup']:
                continue
            for text in block['statements']:
                used = {i for i in places if re.search(r'(?<![\w.])_%d\b' % i, text)}
                target = re.match(r'_(\d+) = ', text)
                target = int(target[1]) if target else None
                if not used or target in own:
                    continue
                # A field of input already held, or a read of it.
                if re.fullmatch(r'_\d+ = (&mut |&|copy )\(\(\*_\d+\)\.\d+: [^)]*\)', text) and used - {target}:
                    continue
                made = re.match(r'_\d+ = (\{closure@[^}]*\}) \{', text)
                if made and (used <= own or any(b['closure'] and kind(b) == made[1] and b['id'] in proven
                                                for b in bodies)):
                    continue
                reset = re.fullmatch(r'\(\(\*_\d+\)\.1: egui::PointerState\) = move (_\d+)', text)
                if reset and any(b.get('canonical_callee') == 'core::default::Default::default'
                                 and b['terminator'].startswith(reset[1] + ' = <egui::PointerState as ')
                                 for b in body['blocks']):
                    continue
                return False
            text = block.get('terminator', '')
            used = {i for i in places if re.search(r'(?<![\w.])_%d\b' % i, text)}
            if used and not (used <= own or block.get('canonical_callee') in REMOVAL
                             or block.get('callee') in proven
                             or re.fullmatch(r'drop\(\(\(\*_\d+\)\.1: egui::PointerState\)\) -> .*', text)):
                return False
        return True

    proven = {body['id'] for body in bodies if mutable_input(body)}
    while True:
        failed = {name for name in proven if not keeps(by[name], proven)}
        if not failed:
            return proven
        proven -= failed


def host_reads(bodies):
    """File reads in functions that only the host calls, with a path the host names.

    The callee is one of std's reading functions. The body and every product
    caller above it take no value of a product type, and the top of each chain
    is a public function no product body calls. So Fairing never starts the
    read itself and adds no state of its own to it.
    """
    by = {body['id']: body for body in bodies}
    callers = {}
    for body in bodies:
        for block in body['blocks']:
            if block.get('callee') in by:
                callers.setdefault(block['callee'], set()).add(body['id'])

    def hosted(name, seen=()):
        body = by[name]
        if name in seen or body['closure'] or body['impl_protocol'] or any(
                '"id": "fairing' in json.dumps(local['shape'])
                for local in body['locals'][1:body['argument_count'] + 1]):
            return False
        above = callers.get(name, set()) - {name}
        return all(hosted(caller, seen + (name,)) for caller in above) if above else body['public']

    return {(body['id'], block['block']) for body in bodies if hosted(body['id']) for block in body['blocks']
            if block.get('canonical_callee') in READS and READS[block['canonical_callee']] in (
                None, block['arguments'][0]['type'])}


def settle(crates, types, carriers, gaps):
    """Credit input, file and storage obligations once every proof of a call has run."""
    from auth_flow import BORROW
    pending, evidence = [], []
    private = {(owner['id'].split('::', 1)[1], index) for crate in crates for owner in crate['storage_schema']
               if owner['local'] for index, field in enumerate(owner['fields'])
               if field['type'] == QUEUE and field['visibility'] != 'public'}
    kept, reads = {}, {}
    for crate in crates:
        kept[crate['crate']] = narrowed(crate['bodies'], private)
        reads[crate['crate']] = host_reads(crate['bodies'])
    by = {crate['crate'] + '::' + body['id']: body for crate in crates for body in crate['bodies']}

    def handed(gap):
        """The closure given to egui's input access is one proved to narrow it."""
        crate, body = gap['body'].split('::', 1)[0], by[gap['body']]
        given = body['blocks'][gap['block']]['arguments'][-1]['type']
        return any(by[crate + '::' + name]['closure'] and BORROW.sub('', by[crate + '::' + name]['locals'][1]['type'])
                   == given for name in kept[crate])

    for gap in gaps:
        crate, _, name = gap.get('body', '').partition('::')
        if gap['kind'] == 'mutable-input' and name in kept.get(crate, ()):
            evidence.append(dict(gap, proof=NARROWED))
        elif (gap['kind'] == 'authority-or-input' and gap['callee'].endswith(('::input_mut', '::input_mut_for'))
              and handed(gap)):
            evidence.append(dict(gap, proof=NARROWED))
        elif gap['kind'] == 'system-call' and (name, gap['block']) in reads.get(crate, ()):
            evidence.append(dict(gap, proof=HOST_READ))
        else:
            pending.append(gap)
    # Storage comes last: a trait counts only when none of its calls is left open.
    product = tuple(crate['crate'] + '::' for crate in crates)
    open_calls = {gap['callee'].rsplit('::', 1)[0] for gap in pending if gap.get('callee')}
    left = []
    for gap in pending:
        item = types.get(gap.get('type'))
        loose = exposed(item, carriers, product, open_calls) if item and gap['kind'] == 'unbound-capability' else ['-']
        named = item and any(gap['type'] in json.dumps(other) for name, other in types.items() if name != gap['type'])
        if not loose:
            evidence.append(dict(gap, proof=STORED))
        elif item and item['kind'] == 'type_alias' and not named:
            # An alias is a name. Rustdoc wrote its type out in every field that
            # holds one, so those types are judged on their own fields, and a
            # value that is never stored runs at a call that is its own obligation.
            evidence.append(dict(gap, proof=UNHELD))
        elif item and all(symbol and symbol != 'fn' and symbol not in EXECUTABLE for symbol in loose) and rendered_only(
                crates, gap['type']):
            evidence.append(dict(gap, proof=RENDERED))
        else:
            left.append(gap)
    return left, evidence


def rendered_only(crates, owner):
    """Every read of a field that holds an object of a foreign trait is in the type's approved render.

    The widget kernel runs `Control::render` only with an approval, which
    widget_gate checks. What the foreign object does when the foreign widget
    calls it is the application's own code.
    """
    crate, _, short = owner.partition('::')
    inventory, = [c for c in crates if c['crate'] == crate]
    item, = [o for o in inventory['storage_schema'] if o['id'] == owner]
    held = [index for index, f in enumerate(item['fields']) if '"dynamic"' in json.dumps(f['shape'])]
    reads = 0
    for body in inventory['bodies']:
        approved = body['impl_owner'] == owner and body['impl_protocol'] == 'fairing_widgets::kernel::Control'
        for block in body['blocks']:
            for text in block['statements'] + [block.get('terminator', '')]:
                for local, index in re.findall(r'\(\(?\*?_(\d+)\)?\.(\d+): ', text):
                    kind = re.sub(r"^&(?:'\w+ )?(?:mut )?", '', body['locals'][int(local)]['type'])
                    if int(index) in held and kind.split('<')[0] == short:
                        if not approved:
                            return False
                        reads += 1
    return bool(held) and bool(reads)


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

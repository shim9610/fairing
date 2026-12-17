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
        if callee.startswith(("std::fs::", "std::process::", "std::net::")):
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

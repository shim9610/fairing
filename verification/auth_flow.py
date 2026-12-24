"""Bind session installation, request identity, authenticator replacement and
edit revocation to the compiled authentication flow.

Each check reads the compiler inventory of one profile. It follows operands
through the MIR of the body that contains the call, and it uses the recorded
constructions to confine where a sealed value is built.
"""
import re

import kernel_frame
from validation import require

AUTH = "fairing::shell::authentication::Impl::"
SEALED = "fairing::shell::authentication::authorization::"
APPLY = AUTH + "apply_auth_completion"
REPLACE = AUTH + "set_authenticator_in"
ISSUE = AUTH + "new_auth_request"
RECEIVE = SEALED + "receive"
PREPARE = SEALED + "Impl::prepare"
INTO_PARTS = SEALED + "Impl::into_parts"
INTO_TIME = SEALED + "Impl::into_session_time"
TRANSITION = "fairing::access::auth::Impl::transition"
IDENTITY = "fairing::access::auth::Impl::issue"
INSTALL = "fairing::access::Impl::install_session"
AUTHENTICATOR = "fairing::access::Impl::install_authenticator"
BIND = "fairing::access::prompt::Impl::bind_request"
UNLOCK = "fairing::access::Impl::unlock"
DECIDE = "fairing::access::rules::grant_allowed"
REVOKE = "fairing::osk::Impl::revoke_edits"
BUILD = "fairing::shell::builder::Impl::build"
ANNOUNCE = AUTH + "begin_auth_request"
PROTOCOL = "fairing::access::auth::Authenticator::"
ADMIN = "fairing::access::auth::CredentialAdmin::"
BACKEND = "fairing::services::Backend::"
HANDED = "external-call-argument-binding"
PENDING = "std::option::Option<shell::authentication::PendingAuthorization>"
RESET = "fairing::access::Impl::reset"
TOKEN_MODE = "fairing::access::Impl::uses_session_tokens"
# Functions that change who may type into a field revoke outstanding edits first.
REVOKERS = ("cancel_prompt", "lock_now", "new_auth_request", "session_changed",
            "set_authenticator_in", "show_lock")
INPUT = ("::input_mut", "::input_mut_for", "::input_hook")
PROOFS = {
    INSTALL: "auth-completion-binding",
    BIND: "fresh-request-binding",
    AUTHENTICATOR: "authenticator-replacement-order",
    REVOKE: "edit-revocation-only",
    UNLOCK: "grant-decision-binding",
}

LOCAL = re.compile(r"_(\d+)")
FIELD = re.compile(r"\((.+)\.(\d+): [^()]*(?:\([^()]*\)[^()]*)*\)")
VARIANT = re.compile(r"\((.+) as (\w+)\)")


def definitions(body):
    """Every write of a whole local: assignments and call results."""
    found = {}
    for block in body["blocks"]:
        for statement in block["statements"]:
            left, _, right = statement.partition(" = ")
            if LOCAL.fullmatch(left):
                found.setdefault(int(left[1:]), []).append(("use", right))
        if block["kind"] == "call":
            left = block["terminator"].split(" = ", 1)[0]
            if LOCAL.fullmatch(left):
                found.setdefault(int(left[1:]), []).append(("call", block))
    return found


def origin(body, operand, found=None, depth=0):
    """Follow one operand back to a parameter or a call result.

    The result is the root followed by the projections applied to it. A local
    with more than one write, or an expression this reader does not model,
    ends the walk as an opaque root that matches no expected origin.
    """
    found = definitions(body) if found is None else found
    require(depth < 32, "Operand chain too long in " + body["id"])
    place = re.sub(r"^(copy|move) ", "", operand)
    match = FIELD.fullmatch(place)
    if match:
        return origin(body, match.group(1), found, depth + 1) + (int(match.group(2)),)
    match = VARIANT.fullmatch(place)
    if match:
        return origin(body, match.group(1), found, depth + 1) + (match.group(2),)
    if not LOCAL.fullmatch(place):
        return (("opaque", place),)
    index = int(place[1:])
    if 1 <= index <= body["argument_count"]:
        require(index not in found, "Parameter overwritten in " + body["id"])
        return (("parameter", index),)
    writes = found.get(index, [])
    if len(writes) != 1:
        return (("opaque", place),)
    kind, value = writes[0]
    if kind == "use":
        return origin(body, value, found, depth + 1)
    arguments = tuple(origin(body, a["value"], found, depth + 1) for a in value["arguments"])
    return (("call", value["canonical_callee"], arguments),)


BORROW = re.compile(r"^(?:&(?:mut )?|no_retag |copy |move )+")


def captures(built):
    """The operands of a closure aggregate, split at the commas outside any bracket."""
    inner = built[built.index(" {") + 2:built.rindex("}")]
    fields, depth, start = [], 0, 0
    for at, char in enumerate(inner.replace("->", "  ") + ","):
        depth += (char in "(<[{") - (char in ")>]}")
        if char == "," and depth == 0 and inner[start:at].strip():
            fields.append(inner[start:at].split(": ", 1)[1].strip())
            start = at + 1
    return fields


def source(by, body, operand, depth=0):
    """Follow a value through borrows and closure captures to where it was made.

    A parameter is named with its body. A captured value continues in the item
    that built the closure, when exactly one statement builds it.
    """
    require(depth < 48, "Operand chain too long in " + body["id"])
    place = operand
    while True:
        inner = BORROW.sub("", place)
        match = re.fullmatch(r"\(\*(.+)\)", inner)
        inner = match.group(1) if match else inner
        if inner == place:
            break
        place = inner
    match = FIELD.fullmatch(place)
    if match:
        base, index = source(by, body, match.group(1), depth + 1), int(match.group(2))
        if base == (("parameter", 1, body["id"]),) and body["closure"]:
            parent = by[body["lexical_parent"].split("::", 1)[1]]
            closure = BORROW.sub("", body["locals"][1]["type"])
            made = [s for block in parent["blocks"] for s in block["statements"]
                    if s.split(" = ", 1)[-1].startswith(closure + " {")]
            if len(made) != 1:
                return (("opaque", place),)
            captured = captures(made[0].split(" = ", 1)[1][len(closure):])
            if index >= len(captured):
                return (("opaque", place),)
            return source(by, parent, captured[index], depth + 1)
        return base + (index,)
    match = VARIANT.fullmatch(place)
    if match:
        return source(by, body, match.group(1), depth + 1) + (match.group(2),)
    if not LOCAL.fullmatch(place):
        return (("opaque", place),)
    index = int(place[1:])
    found = definitions(body)
    if 1 <= index <= body["argument_count"]:
        require(index not in found, "Parameter overwritten in " + body["id"])
        return (("parameter", index, body["id"]),)
    writes = found.get(index, [])
    if len(writes) != 1:
        return (("opaque", place),)
    kind, value = writes[0]
    if kind == "use":
        return source(by, body, value, depth + 1)
    return (("call", value["canonical_callee"],
             tuple(source(by, body, a["value"], depth + 1) for a in value["arguments"])),)


def calls(bodies, callee):
    return [(body, block) for body in bodies for block in body["blocks"]
            if block.get("canonical_callee") == callee]


def built(bodies, owner, variant=None):
    return [(body, item) for body in bodies for item in body["constructions"]
            if item["kind"] == "aggregate" and item["owner"] == owner
            and variant in (None, item["variant"])]


def unique(bodies, name):
    matches = [b for b in bodies if b["canonical_id"] == name]
    require(len(matches) == 1, "Missing or ambiguous authentication body: " + name)
    return matches[0]


def dominators(body):
    """Dominators over the blocks reached without unwinding."""
    blocks = {b["block"]: b for b in body["blocks"] if not b["cleanup"]}
    edges = {n: [s for s in b["successors"] if s in blocks] for n, b in blocks.items()}
    order, seen = [], set()
    stack = [0]
    while stack:
        node = stack.pop()
        if node in seen:
            continue
        seen.add(node)
        order.append(node)
        stack.extend(edges[node])
    result = {n: set(order) for n in order}
    result[0] = {0}
    changed = True
    while changed:
        changed = False
        for node in order[1:]:
            parents = [p for p in order if node in edges[p]]
            new = set.intersection(*(result[p] for p in parents)) | {node}
            if new != result[node]:
                result[node] = new
                changed = True
    return result, edges


def session(bodies):
    """A session token is installed only from a completed, matched response."""
    apply = unique(bodies, APPLY)
    sites = calls(bodies, INSTALL)
    require(len(sites) == 1 and sites[0][0] is apply, "Session installed outside the completion")
    block = sites[0][1]
    completed = ("call", INTO_PARTS, ((("parameter", 3),),))
    ready = ("call", INTO_TIME, ((("parameter", 2),),))
    token, time = (origin(apply, a["value"]) for a in block["arguments"][1:])
    require(token == (completed, 1, "Session", 0), "Installed token is not the completed outcome")
    require(time == (ready,), "Installed session does not use the prepared time")

    receive = unique(bodies, RECEIVE)
    made = built(bodies, SEALED + "CompletedAuthorization")
    require(len(made) == 1 and made[0][0] is receive, "Completion built outside the response transition")
    decided = calls([receive], TRANSITION)
    require(len(decided) == 1 and calls(bodies, TRANSITION) == decided, "Response transition changed")
    result = decided[0][1]
    target, outcome = (origin(receive, value) for value in made[0][1]["values"])
    require(target[1:] == ("Completed", 0, 1) and outcome[1:] == ("Completed", 1)
            and target[0] == outcome[0] == ("call", TRANSITION, target[0][2]),
            "Completion does not carry the matched request")
    require(origin(receive, result["arguments"][0]["value"]) == (("parameter", 3), 0),
            "Transition does not read the response identity")
    outcomes = built(bodies, SEALED + "TerminalOutcome")
    require(outcomes and all(body is receive for body, _ in outcomes),
            "Terminal outcome built outside the response intake")
    tokens = [item for _, item in outcomes if item["variant"] == "Session"]
    require(len(tokens) == 1 and origin(receive, tokens[0]["values"][0])[0] == ("parameter", 3)
            and origin(receive, tokens[0]["values"][0])[-2:] == ("Session", 0),
            "Session outcome does not carry the response token")

    prepare = unique(bodies, PREPARE)
    readied = built(bodies, SEALED + "Ready")
    require(len(readied) == 1 and readied[0][0] is prepare, "Prepared time built outside its constructor")
    order = [b["canonical_callee"].rsplit("::", 1)[1] for b in prepare["blocks"]
             if b["kind"] == "call" and not b["cleanup"]]
    require(order == ["observe_subject_change", "expire_access", "session_time"]
            and all(len([s for s in b["successors"]]) <= 2 for b in prepare["blocks"])
            and origin(prepare, readied[0][1]["values"][0])[0][:2] == (
                "call", "fairing::shell::Impl::session_time"),
            "Prepared time skips the access deadlines")
    return {(apply["id"], block["block"], INSTALL)}


def unlock(bodies):
    """A level is granted only from the completed outcome, and only where the proved rule said yes.

    The subject given to `Access::unlock` is the completion's `Granted` payload, the level
    given to `rules::grant_allowed` is that subject's, and no path reaches the unlock but
    through the branch on the rule's answer, on its true side.
    """
    apply = unique(bodies, APPLY)
    sites = calls(bodies, UNLOCK)
    require(len(sites) == 1 and sites[0][0] is apply, "Level unlocked outside the completion")
    block = sites[0][1]
    granted = (("call", INTO_PARTS, ((("parameter", 3),),)), 1, "Granted", 0)
    ready = ("call", INTO_TIME, ((("parameter", 2),),))
    subject, time = (origin(apply, a["value"]) for a in block["arguments"][1:])
    require(subject == granted, "Unlocked subject is not the completed outcome")
    require(time[0][:2] == ("call", "fairing::access::session::Impl::instant") and time[0][2] == ((ready,),),
            "Unlock does not use the prepared time")
    decided = calls([apply], DECIDE)
    require(len(decided) == 1, "Grant decision changed")
    decision = decided[0][1]
    require(origin(apply, decision["arguments"][3]["value"]) == granted + (1, 0),
            "Grant decision does not read the granted level")
    blocks = {b["block"]: b for b in apply["blocks"]}
    branch = blocks[decision["successors"][0]]
    result = decision["terminator"].split(" = ", 1)[0]
    require(branch["kind"] == "switch" and not branch["statements"]
            and branch["discriminant"] in ("move " + result, "copy " + result)
            and [arm["value"] for arm in branch["branches"]] == ["0"]
            and [b["block"] for b in blocks.values() if branch["block"] in b["successors"]] == [decision["block"]],
            "Unlock must branch directly on the grant decision")
    # Without the true side of that branch nothing reaches the unlock.
    seen, work = set(), [0]
    while work:
        index = work.pop()
        if index in seen:
            continue
        seen.add(index)
        work.extend(s for s in blocks[index]["successors"]
                    if not (index == branch["block"] and s == branch["otherwise"]))
    require(block["block"] not in seen and branch["otherwise"] != branch["branches"][0]["target"],
            "Unlock reachable without an allowed grant")
    return {(apply["id"], block["block"], UNLOCK)}


KERNEL = "fairing::access::"
SUBJECT = KERNEL + "Impl::set_subject_at"
POLICY = KERNEL + "Impl::set_policy"
APPLY_ADMIN = KERNEL + "Impl::apply_admin"
REDEEM = KERNEL + "operation_admission::Impl::redeem"
INBOX = "fairing::inbox::bounded::Impl::try_recv"
HOST_GIVEN = "host-supplied-authority"
ADMITTED = "admitted-operation-binding"
NO_AUTHORITY = "no-authority-argument"
FRAME = "kernel-frame"
COUNTER = "counter-advance-only"


def authority(bodies, schema, gaps):
    """What a caller outside the kernel hands a kernel method that changes its state.

    Three findings, each read from the compiled call. The host's own public method passes on
    the subject or policy it was given, or the shell takes a subject from the host's command
    queue: the integrator vouches for it. A credential batch is what the kernel's own
    admission returned. Or the call hands over a time and at most a constant reason, so the
    caller chooses when and nothing else. The last finding says nothing of what the method
    then does: that is left open under the method's name, once.
    """
    by_name = {"fairing::" + b["id"]: b for b in bodies}
    pending, evidence, entries = [], [], {}
    for gap in gaps:
        body = by_name.get(gap.get("body"))
        if gap["kind"] != "authority-change" or body is None:
            pending.append(gap)
            continue
        block = next(b for b in body["blocks"] if b["block"] == gap["block"])
        given = [(a["type"], origin(body, a["value"])) for a in block["arguments"][1:]]
        proof = None
        if gap["callee"] in (SUBJECT, POLICY):
            source = given[0][1]
            queued = (len(source) == 5 and source[0][:2] == ("call", INBOX)
                      and source[1:] == ("Ok", 0, "SetSubject", 0) and gap["callee"] == SUBJECT)
            if (body["public"] and source == (("parameter", 2),)) or queued:
                proof = HOST_GIVEN
        elif gap["callee"] == APPLY_ADMIN:
            if given[0][1][0][:2] == ("call", REDEEM):
                proof = ADMITTED
        elif all(kind == "std::time::Instant" or (
                kind == "access::auth::SessionEnd" and source[0][0] == "opaque" and len(source) == 1
                and source[0][1].startswith("access::auth::SessionEnd::")) for kind, source in given):
            proof = NO_AUTHORITY
            entries.setdefault(gap["callee"], gap)
        if proof:
            evidence.append(dict(gap, proof=proof))
        else:
            pending.append(gap)
    # The method's own behaviour, once for each method however often it is called: the
    # writes its compiled body makes, or it stays open with the write that was refused.
    for callee, gap in sorted(entries.items()):
        caller = by_name[gap["body"]]
        call = next(b for b in caller["blocks"] if b["block"] == gap["block"])["terminator"]
        targets = [b for b in bodies if b["canonical_id"] == callee and b["id"] + "(" in call.split(" = ", 1)[-1]]
        entry = {"kind": "kernel-entry-behaviour", "body": callee, "callee": callee, "first_caller": gap["body"]}
        try:
            require(len(targets) == 1, "Missing or ambiguous kernel method: " + callee)
            target = targets[0]["id"]
            if kernel_frame.Frame(bodies, schema).receiver(targets[0]):
                kernel_frame.prove(bodies, schema, target)
                evidence.append(dict(entry, proof=FRAME))
            else:
                kernel_frame.counter(bodies, target)
                evidence.append(dict(entry, proof=COUNTER))
        except AssertionError as refusal:
            pending.append(dict(entry, refused=str(refusal)))
    return pending, evidence


def requests(bodies):
    """The prompt is bound to the identity issued for the retained request."""
    issue = unique(bodies, ISSUE)
    minted = calls(bodies, IDENTITY)
    require(len(minted) == 1 and minted[0][0] is issue, "Request identity issued elsewhere")
    require(origin(issue, "_0") == (("call", IDENTITY, origin(issue, "_0")[0][2]),),
            "Issued identity is not the returned identity")
    retained = [b for b in issue["blocks"] if not b["cleanup"]
                and any(s.startswith("((*_1).") and PENDING in s for s in b["statements"])]
    require(len(retained) == 1, "Retained request written more than once")
    slot, stored = next(s for s in retained[0]["statements"] if PENDING in s).split(" = ", 1)
    field = slot.removeprefix("((*_1).").split(":")[0]
    mapped = origin(issue, stored)
    require(mapped[0][0] == "call" and mapped[0][1] == "core::option::Impl::map"
            and mapped[0][2][0] == origin(issue, "_0"),
            "Retained request does not hold the issued identity")
    pending = built(bodies, "fairing::shell::authentication::PendingAuthorization")
    require(len(pending) == 1 and pending[0][0]["canonical_id"] == ISSUE + "::Closure"
            and origin(pending[0][0], pending[0][1]["values"][0]) == (("parameter", 2),),
            "Retained request built outside its issue")
    sites = set()
    for body, block in calls(bodies, BIND):
        bound = origin(body, block["arguments"][1]["value"])
        # Either the identity just issued, or the one read from the retained request.
        retained = ("call", "core::option::Impl::map", (
            (("call", "core::option::Impl::as_ref", ((("opaque", "&((*_1)." + field + ": " + PENDING + ")"),),)),),
            (("opaque", "shell::authentication::PendingAuthorization::request"),)))
        require(bound[1:] == ("Some", 0) and (bound[0][:2] in (("call", ISSUE), ("call", ANNOUNCE))
                                              or bound[0] == retained),
                "Prompt bound to another identity in " + body["id"])
        sites.add((body["id"], block["block"], BIND))
    require(len(sites) == 5, "Prompt binding sites changed")
    return sites


def replacement(bodies, osk):
    """An authenticator is installed by the host, after the old one's state is dropped."""
    replace = unique(bodies, REPLACE)
    build = unique(bodies, BUILD)
    sites = calls(bodies, AUTHENTICATOR)
    require(sorted(b["canonical_id"] for b, _ in sites) == sorted([REPLACE, BUILD]),
            "Authenticator installed elsewhere")
    callers = [b["canonical_id"] for b, _ in calls(bodies, REPLACE)]
    require(callers == [AUTH + "set_authenticator::Closure"], "Authenticator replaced by the product")
    install = next(block for body, block in sites if body is replace)["block"]
    before, edges = dominators(replace)
    require(install in before, "Authenticator install unreachable")
    cleared = [b["block"] for b in replace["blocks"] if not b["cleanup"]
               and any(s.startswith("((*_1).") and PENDING in s for s in b["statements"])]
    require(len(cleared) == 1 and cleared[0] in before[install]
            and built([replace], "core::option::Option", "None"),
            "Authenticator replaced while a request is retained")
    if osk:
        require(replace["blocks"][0].get("canonical_callee") == REVOKE, "Authenticator replaced before edits are revoked")
    mode = [b for b in replace["blocks"] if b.get("canonical_callee") == TOKEN_MODE and not b["cleanup"]]
    reset = [b["block"] for b in replace["blocks"] if b.get("canonical_callee") == RESET and not b["cleanup"]]
    require(len(mode) == 1 and len(reset) == 1 and mode[0]["block"] in before[install],
            "Authenticator replacement lost its session reset")
    switch = next(b for b in replace["blocks"] if b["block"] == mode[0]["successors"][0])
    require(switch["kind"] == "switch" and switch["discriminant"] == "move " + mode[0]["terminator"].split(" = ")[0]
            and [a["value"] for a in switch["branches"]] == ["0"],
            "Authenticator replacement does not branch on the session mode")
    # With the reset removed, a token session reaches the install on no path.
    seen, stack = set(), [switch["otherwise"]]
    while stack:
        node = stack.pop()
        if node in seen or node == reset[0]:
            continue
        seen.add(node)
        stack.extend(edges[node])
    require(install not in seen and reset[0] not in (switch["branches"][0]["target"],),
            "Token session survives an authenticator replacement")
    return {(body["id"], block["block"], AUTHENTICATOR) for body, block in sites}


def revocation(bodies):
    """Revocation cannot deliver input, and every authority change starts with it."""
    by_id = {b["id"]: b for b in bodies}
    start = unique(bodies, REVOKE)
    seen, stack = set(), [start["id"]]
    while stack:
        name = stack.pop()
        if name in seen:
            continue
        seen.add(name)
        for block in by_id[name]["blocks"]:
            if block["kind"] != "call":
                continue
            callee = block.get("canonical_callee", "")
            require(not callee.endswith(INPUT) and "::enqueue" not in callee and "inject::inject" not in callee,
                    "Edit revocation reaches input delivery through " + name)
            if block.get("local_callee") and block["callee"] in by_id:
                stack.append(block["callee"])
    sites = set()
    for body, block in calls(bodies, REVOKE):
        require(block["block"] == 0 and body["canonical_id"] in [AUTH + name for name in REVOKERS],
                "Edit revocation moved in " + body["id"])
        sites.add((body["id"], 0, REVOKE))
    require(len(sites) == len(REVOKERS), "An authority change no longer revokes edits")
    return sites


def field(crates, owner, name):
    """Index of a named field, read from the compiled layout of its owner."""
    fields, = [o["fields"] for crate in crates for o in crate["storage_schema"]
               if o["id"] == owner and o["local"]]
    index, = [i for i, f in enumerate(fields) if f["id"] == owner + "::" + name]
    return index


def only_through(body, call, passing, target):
    """Whether every path to `target` leaves the branch on `call`'s result by `passing`."""
    switch = next(b for b in body["blocks"] if b["block"] == call["successors"][0])
    require(switch["kind"] == "switch" and switch["discriminant"] == "move " + call["terminator"].split(" = ")[0]
            and [a["value"] for a in switch["branches"]] == ["0"] and not switch["statements"],
            "Decision is not branched on in " + body["id"])
    allowed = switch["otherwise"] if passing else switch["branches"][0]["target"]
    blocks = {b["block"]: b for b in body["blocks"] if not b["cleanup"]}
    seen, stack = set(), [0]
    while stack:
        node = stack.pop()
        if node in seen or node not in blocks:
            continue
        seen.add(node)
        stack.extend(s for s in blocks[node]["successors"] if (node, s) != (switch["block"], allowed))
    return target not in seen


def plain(schema, shape, bound=None, seen=frozenset()):
    """Whether a value of this shape is data: no callable, no trait object, nothing writable.

    `schema` is the compiler's field inventory. `bound` holds the verdicts for
    the enclosing type's arguments, judged in their own scope.
    """
    kind = shape.get("kind")
    if kind == "scalar":
        return True
    if kind == "parameter":
        return bound is not None and bound.get(shape["index"], False)
    if kind in ("sequence", "pointer") or kind == "reference" and not shape["mutable"]:
        return plain(schema, shape["value"], bound, seen)
    if kind == "tuple":
        return all(plain(schema, value, bound, seen) for value in shape["values"])
    if kind != "adt" or shape["id"] not in schema:
        return False
    given = {a["index"]: plain(schema, a["value"], bound, seen) for a in shape["arguments"]}
    key = (shape["id"], tuple(sorted(given.items())))
    return key in seen or all(plain(schema, f["shape"], given, seen | {key}) for f in schema[shape["id"]]["fields"])


def named(text):
    """The fields of a struct expression in MIR, by name."""
    inner = text[text.index("{") + 1:text.rindex("}")]
    parts, depth, start = [], 0, 0
    for at, char in enumerate(inner.replace("->", "  ") + ","):
        depth += char in "(<[{"
        depth -= char in ")>]}"
        if char == "," and not depth:
            parts.append(inner[start:at].strip())
            start = at + 1
    return dict(part.split(": ", 1) for part in parts if part)


def protocol(crates):
    """What Fairing hands an external authenticator or backend, call by call.

    Each method has one contract over the compiled arguments. Returns the calls
    that meet their contract and those that do not. A method without a contract,
    or a call that does not meet its contract, stays open.
    """
    bodies = [b for crate in crates if crate["crate"] == "fairing" for b in crate["bodies"]]
    by = {b["id"]: b for b in bodies}
    shell, access = "fairing::shell::Shell", "fairing::access::Access"
    mono, handle, token = field(crates, shell, "mono"), field(crates, shell, "handle"), field(crates, access, "token")
    keep_awake = field(crates, "fairing::screen::policy::ChromePolicy", "keep_awake")
    announce = unique(bodies, ANNOUNCE)
    this = lambda body, index: ("parameter", index, body["id"])

    def enclosing(body):
        while body["closure"]:
            body = by[body["lexical_parent"].removeprefix("fairing::")]
        return body

    def clock(body, value):
        """The shell's own time, or the time its caller passed."""
        found = source(by, body, value)
        return (found == (this(enclosing(body), 1), mono) and enclosing(body)["impl_owner"] == shell
                or len(found) == 1 and found[0][0] == "parameter"
                or found == (this(enclosing(body), 1), field(crates, access, "token_now")))

    def shell_waker(body, found):
        """A clone of the waker the shell was built with."""
        if found[0][:2] != ("call", "core::clone::Clone::clone") or len(found) != 1:
            return False
        inner, = found[0][2]
        if inner[0][0] == "parameter" and len(inner) == 1:
            # A public entry: every product caller hands it the shell's waker again.
            owner = by[inner[0][2]]
            users = [(b, q) for b in bodies for q in b["blocks"] if q.get("callee") == owner["id"]]
            return bool(users) and owner["public"] and all(
                held(b, source(by, b, q["arguments"][inner[0][1] - 1]["value"])) for b, q in users)
        return held(body, inner)

    def held(body, found):
        if len(found) != 1 or found[0][0] != "call" or len(found[0][2]) != 1:
            return False
        made, = found[0][2]
        if found[0][1] == "fairing::shell::handle::Impl::waker":
            return (len(made) == 2 and made[0][0] == "parameter" and made[1] == handle
                    and "shell::Shell" in by[made[0][2]]["locals"][made[0][1]]["type"])
        return (found[0][1] == "fairing::services::Impl::new" and made == (this(unique(bodies, BUILD), 2),)
                and "egui::Context" in unique(bodies, BUILD)["locals"][2]["type"])

    def begin(body, block, values):
        request = source(by, body, values[0])
        target = (this(body, 2),)
        issued = (("call", ISSUE, ((this(body, 1),), target)),)
        some = [item for item in body["constructions"] if item["kind"] == "aggregate"
                and item["owner"] == "core::option::Option" and item["variant"] == "Some"]
        return (body is announce
                and request == (("call", "core::ops::try_trait::Try::branch", (issued,)), "Continue", 0)
                and source(by, body, values[1]) == (("call", AUTH + "gate", (target,)),)
                and clock(body, values[2])
                and len(some) == 1 and source(by, body, some[0]["values"][0]) == request)

    def submit(body, block, values):
        parent = enclosing(body)
        request = source(by, body, values[0])
        bound = [q for q in parent["blocks"] if q.get("canonical_callee") == BIND
                 and source(by, parent, q["arguments"][1]["value"]) == request]
        built_at = [q["block"] for q in parent["blocks"] for s in q["statements"]
                    if s.split(" = ", 1)[-1].startswith(BORROW.sub("", body["locals"][1]["type"]) + " {")]
        before, _ = dominators(parent)
        return (parent["canonical_id"] == AUTH + "submit_credential"
                and request[1:] == ("Some", 0) and request[0][:2] == ("call", ISSUE)
                and len(bound) == 1 and len(built_at) == 1 and bound[0]["block"] in before[built_at[0]]
                and source(by, body, values[1]) == (this(parent, 2),) and values[1].startswith("move ")
                and parent["locals"][2]["type"] == "access::auth::Credential"
                and clock(body, values[2]))

    def ended(body, block, values):
        parent = enclosing(body)
        taken = (("call", "core::option::Impl::take", ((this(parent, 1), token),)), "Some", 0)
        return (parent["impl_owner"] == access
                and source(by, body, values[0]) == (("call", "fairing::access::session::Impl::id", (taken,)),)
                and block["arguments"][2]["type"] == "access::auth::SessionEnd" and clock(body, values[2]))

    def attach(body, block, values):
        return shell_waker(body, source(by, body, values[0]))

    def time_only(body, block, values):
        return len(values) == 1 and block["arguments"][1]["type"] == "std::time::Instant" and clock(body, values[0])

    def nothing(body, block, values):
        return not values

    def administrator(body, block, values):
        """The administrator handle is only tested for presence, or listed where the screen may be seen."""
        result = block["terminator"].split(" = ", 1)[0]
        uses = [q for q in body["blocks"] if q is not block and not q["cleanup"]
                and re.search(r"\b" + result + r"\b", " ; ".join(q["statements"] + [q.get("terminator", "")]))]
        if values or len(uses) != 1 or uses[0]["block"] != block["successors"][0]:
            return False
        use, = uses
        if use.get("canonical_callee") == "core::option::Impl::is_some":
            return use["statements"] == [use["arguments"][0]["value"].removeprefix("move ") + " = &" + result]
        reader = by.get(body["id"] + "::{closure#0}")
        gate = [q for q in body["blocks"] if q.get("canonical_callee") == "fairing::access::Impl::allows_name"]
        return (use.get("canonical_callee") == "core::option::Impl::map" and not use["statements"]
                and use["arguments"][0]["value"] == "move " + result
                and reader is not None and reader["locals"][1]["type"] in use["arguments"][1]["value"]
                and [q.get("canonical_callee") for q in reader["blocks"]] == [ADMIN + "list", None]
                and len(gate) == 1 and source(by, body, gate[0]["arguments"][0]["value"]) == (this(body, 1),)
                and source(by, body, gate[0]["arguments"][1]["value"]) == (("opaque", "const access::CREDENTIALS_SCREEN"),)
                and only_through(body, gate[0], True, block["block"]))

    def listing(body, block, values):
        """Credited with the administrator call of the item that built this reader."""
        parent = enclosing(body)
        return not values and body["closure"] and body["id"] == parent["id"] + "::{closure#0}" and any(
            q.get("canonical_callee") == PROTOCOL + "admin" and administrator(parent, q, [])
            for q in parent["blocks"])

    def declared(body, block, values):
        return source(by, body, values[0]) == (this(body, 2), keep_awake)

    schema = {o["id"]: o for crate in crates for o in crate["storage_schema"]}
    knock, region = "fairing::access::knock::KnockTrigger::", "fairing::gesture::region::GestureRegion::"
    composer = "fairing::osk::compose::Composer::"
    kind = lambda body: BORROW.sub("", body["locals"][1]["type"])

    def data(body, block, values):
        """Only data is handed over and only data comes back."""
        return (all(plain(schema, v.get("shape", {})) for v in block["argument_values"][1:])
                and plain(schema, block["destination_value"].get("shape", {})))

    def gated(body):
        """The one launch follows an absent gate or one the session passes, and a refused gate asks to unlock."""
        blocks = {b["block"]: b for b in body["blocks"] if not b["cleanup"]}
        calls = lambda name: [b for b in blocks.values() if b.get("canonical_callee") == name]
        launches, checks = calls("fairing::shell::navigation::Impl::launch_in"), calls("fairing::access::Impl::allows")
        if len(launches) != 1 or len(checks) != 1:
            return False
        check, launch = checks[0], launches[0]
        gate = source(by, body, check["arguments"][1]["value"])
        answer = blocks[check["successors"][0]]
        if (gate[-2:] != ("Some", 0) or answer["kind"] != "switch" or answer["statements"]
                or source(by, body, check["arguments"][0]["value"]) != (this(body, 1), field(crates, shell, "access"))
                or answer["discriminant"] != "move " + check["terminator"].split(" = ")[0]
                or [a["value"] for a in answer["branches"]] != ["0"]
                or blocks[answer["branches"][0]["target"]].get("canonical_callee")
                != "fairing::shell::authentication::Impl::request_unlock"):
            return False

        def record(found):
            if len(found) == 1 and found[0][:2] == ("call", "core::clone::Clone::clone"):
                found = found[0][2][0]
            return found[:-1]

        if record(gate[:-2]) != record(source(by, body, launch["arguments"][1]["value"])):
            return False
        cut = {(answer["block"], answer["otherwise"])}
        for b in blocks.values():
            read = re.fullmatch(r"(_\d+) = discriminant\((_\d+)\)", (b["statements"] or [""])[-1])
            if (b["kind"] == "switch" and read and b["discriminant"] == "move " + read[1]
                    and source(by, body, "copy " + read[2]) == gate[:-2]):
                cut |= {(b["block"], t["target"]) for t in b["branches"] if t["value"] == "0"}
        seen, stack = set(), [0]
        while stack:
            node = stack.pop()
            if node not in seen and node in blocks:
                seen.add(node)
                stack.extend(n for n in blocks[node]["successors"] if (node, n) not in cut)
        return launch["block"] not in seen

    def quiet(body):
        """The one caller runs `body` only while the credential prompt is closed."""
        users = [(b, q) for b in bodies for q in b["blocks"] if q.get("callee") == body["id"] and not q["cleanup"]]
        if len(users) != 1:
            return False
        caller, call = users[0]
        blocks = {b["block"]: b for b in caller["blocks"] if not b["cleanup"]}
        closed = (("call", "fairing::access::prompt::Impl::is_open",
                   ((this(caller, 1), field(crates, shell, "prompt")),)),)
        cut = {(b["block"], t["target"]) for b in blocks.values() if b["kind"] == "switch"
               and source(by, caller, b["discriminant"]) == closed for t in b["branches"] if t["value"] == "0"}
        seen, stack = set(), [0]
        while stack:
            node = stack.pop()
            if node not in seen and node in blocks:
                seen.add(node)
                stack.extend(n for n in blocks[node]["successors"] if (node, n) not in cut)
        return bool(cut) and call["block"] not in seen

    def fed(body, block, values):
        """A trigger sees one frame of data, and its answer goes to the gated handler and nowhere else.

        The form that reads the frame's pointer and key events runs only while the prompt is closed.
        """
        parent = enclosing(body)
        handled = [b for b in parent["blocks"] if b.get("canonical_callee") == "fairing::shell::update::Impl::after_knock"
                   and not b["cleanup"]]
        if not data(body, block, values) or len(handled) != 1 or not body["closure"]:
            return False
        if any("egui::Context" in local["type"] for local in parent["locals"][1:parent["argument_count"] + 1]) and not quiet(parent):
            return False
        step = source(by, parent, handled[0]["arguments"][2]["value"])
        return (step[1:] == ("Some", 0) and step[0][:2] == ("call", "core::option::Impl::map")
                and step[0][2][1][0][0] == "opaque" and step[0][2][1][0][1].startswith(kind(body) + " {")
                and block["terminator"].startswith("_0 = ") and gated(unique(bodies, handled[0]["canonical_callee"])))

    def touched(body, block, values):
        """A region gets the touch, the host's own state and a private request list that the shell gates."""
        made = source(by, body, values[1])
        if len(made) != 1 or made[0][0] != "opaque" or "RegionCx::<" not in made[0][1]:
            return False
        given = named(made[0][1])
        fields = {f["id"].rsplit("::", 1)[1]: f for f in schema["fairing::gesture::region::RegionCx"]["fields"]}
        held = {"ctx": (this(body, 2),), "out": (this(body, 1), field(crates, shell, "region_out")),
                "app": (("call", "core::option::Impl::as_deref_mut", ((this(body, 6),),)),)}
        return (plain(schema, block["argument_values"][1].get("shape", {})) and set(given) == set(fields)
                and all(source(by, body, given[name]) == held[name] if name in held else plain(schema, f["shape"])
                        for name, f in fields.items())
                and plain(schema, block["destination_value"].get("shape", {})) and gated(body))

    def painted(body, block, values):
        """A region draws on a layer of this frame with data and the shell's own drawing resources."""
        made = source(by, body, values[1])
        layer = source(by, body, values[0])
        if (len(made) != 1 or made[0][0] != "opaque" or "RegionLook::<" not in made[0][1]
                or layer[0][:2] != ("call", "egui::context::Impl::layer_painter") or layer[0][2][0] != (this(body, 2),)):
            return False
        given = named(made[0][1])
        fields = {f["id"].rsplit("::", 1)[1]: f for f in schema["fairing::gesture::region::RegionLook"]["fields"]}
        own = lambda name: (this(body, 1), field(crates, shell, name))
        held = {"theme": own("theme"), "icons": own("icons"),
                "handle_painter": (("call", "core::option::Impl::as_mut", (own("handle_painter"),)),)}
        return (set(given) == set(fields) and block["destination_value"].get("shape") == {"kind": "tuple", "values": []}
                and all(source(by, body, given[name]) == held[name] if name in held else plain(schema, f["shape"])
                        for name, f in fields.items()))

    contracts = {
        PROTOCOL + "begin": begin, PROTOCOL + "submit": submit,
        PROTOCOL + "session_ended_because": ended,
        PROTOCOL + "attach": attach, BACKEND + "attach": attach,
        PROTOCOL + "poll": time_only, PROTOCOL + "refused": time_only, BACKEND + "poll_at": time_only,
        PROTOCOL + "cancel": nothing, "fairing::services::Custom::type_name": nothing,
        PROTOCOL + "admin": administrator, ADMIN + "list": listing,
        "fairing::services::DisplayBackend::set_idle_inhibit": declared,
        knock + "feed": fed, knock + "reset": data,
        region + "place": data, region + "touch": touched, region + "paint": painted,
        **{composer + name: data for name in ("name", "feed", "backspace", "flush", "reset", "is_composing", "preedit")},
    }
    met, unmet = set(), set()
    for body in bodies:
        for block in body["blocks"]:
            contract = contracts.get(block.get("canonical_callee"))
            if contract:
                kept = contract(body, block, [a["value"] for a in block["arguments"][1:]])
                (met if kept else unmet).add(("fairing::" + body["id"], block["block"], block["canonical_callee"]))
    return met, unmet


def check(profile, crates):
    bodies = [b for crate in crates if crate["crate"] == "fairing" for b in crate["bodies"]]
    osk = profile == "all"
    sites = session(bodies) | unlock(bodies) | requests(bodies) | replacement(bodies, osk)
    require(bool(calls(bodies, REVOKE)) == osk, "Unexpected edit revocation profile")
    if osk:
        sites |= revocation(bodies)
    return {("fairing::" + name, block, callee) for name, block, callee in sites}


def partition(profile, crates, gaps):
    """Credit exactly the sites check() bound on this inventory."""
    sites = check(profile, crates)
    handed, _ = protocol(crates)
    pending, evidence = [], []
    for gap in gaps:
        site = (gap.get("body"), gap.get("block"), gap.get("callee"))
        if gap["kind"] in ("authority-or-input", "authority-change") and site in sites:
            sites.remove(site)
            evidence.append(dict(gap, proof=PROOFS[gap["callee"]]))
        elif gap["kind"] in ("service-or-auth-protocol", "unresolved-dispatch") and site in handed:
            evidence.append(dict(gap, proof=HANDED))
        else:
            pending.append(gap)
    require(not sites, "Missing authentication obligation: " + str(sorted(sites)))
    product = next(crate for crate in crates if crate["crate"] == "fairing")
    pending, given = authority(product["bodies"], product["storage_schema"], pending)
    return pending, evidence + given

#!/usr/bin/env python3
"""What a method of the access kernel can do to the session when it is given only a time.

A caller outside the kernel reaches these methods with a time and at most a constant
reason (auth_flow.authority finds that at each call). This module reads the compiled body
of each method, and of every kernel method it passes `self` on to, and lists every write
to `Access` with where the written value comes from. A method is accepted when each write
is one the table below names:

* the session's subject is set only to a clone of `initial` or to the subject kept inside
  the session's own elevation, taken out of it;
* the token, the elevation and the pending subject change are only emptied;
* `quarantined` and `mediation_required` are only set;
* a clock field takes only a time the caller gave;
* `initial`, the policy, the level table, the mode and the configuration are not written;
* the remaining fields are bookkeeping, and the compiled decision functions are checked not
  to read them.

So such a call leaves the session at the subject it had, at the starting subject, or at
the subject it held before a temporary unlock, with no token it did not have. It does not
show that the caller's time is the present, or that activity it reports was real input.
"""
import re

from validation import require

ACCESS = "fairing::access::Access"
SELF = "access::Access"
PLACE = re.compile(r"\((.+)\.(\d+): [^()]*(?:\([^()]*\)[^()]*)*\)")
CAST = re.compile(r"\((.+) as (\w+)\)")
LOCAL = re.compile(r"_(\d+)")
OPERAND = re.compile(r"(?:move|copy) (.+)")
TIMES = ("std::time::Instant", "access::session::SessionTime")

# Calls that take `&mut` of one field and are known to do one thing to it.
EMPTIES = ("std::option::Option::<", "std::vec::Vec::<", "std::mem::take::<bool>")
TAKE, CLEAR, MEM_TAKE, DEREF = "::take", "::clear", "std::mem::take::<bool>", "::as_deref_mut"

DECISIONS = ("access::Access::allows", "access::Access::allows_name",
             "access::Access::still_allows_operation", "access::Access::authority_stamp")

# field -> the sources a write may have. A field that is absent may not be written.
RULES = {
    ("quarantined",): {"true"},
    ("mediation_required",): {"true"},
    ("token",): {"emptied"},
    ("token_now",): {"time"},
    ("session", "subject"): {"initial", "restored"},
    ("session", "elevation"): {"none", "emptied"},
    ("session", "since"): {"time"},
    ("session", "last_activity"): {"time"},
    ("subject_change",): {"emptied"},
    ("idle_locked",): {"true", "false"},
}
# Written with anything: allowed only while no decision function reads them.
BOOKKEEPING = {("token_revision",), ("credentials",), ("credentials_dirty",), ("secret_kinds",),
               ("admin_note",)}


def names(schema):
    return {item["id"]: [field["id"].rsplit("::", 1)[1] for field in item["fields"]]
            for item in schema if item.get("fields") is not None}


def place(text):
    """`(((*_1).10: T).0: U)` -> ("_1", (10, 0)); None when it is not a field of a deref."""
    path = []
    while True:
        text = text.strip()
        field = PLACE.fullmatch(text)
        if field:
            path.append(int(field.group(2)))
            text = field.group(1)
            continue
        cast = CAST.fullmatch(text)
        if cast:
            path.append(cast.group(2))
            text = cast.group(1)
            continue
        break
    root = re.fullmatch(r"\(\*(_\d+)\)", text)
    return (root.group(1), tuple(reversed(path))) if root else None


class Frame:
    def __init__(self, bodies, schema):
        self.bodies = {body["id"]: body for body in bodies}
        fields = names(schema)
        self.access = fields[ACCESS]
        self.inner = {"session": fields["fairing::access::Session"]}
        self.by_callee = {}
        for body in bodies:
            self.by_callee.setdefault(body["canonical_id"], []).append(body)
        self.memo = {}

    def label(self, path):
        """Field indices to names, down to the fields of the session."""
        require(path and isinstance(path[0], int), "Whole kernel state written")
        first = self.access[path[0]]
        if first in self.inner and len(path) > 1 and isinstance(path[1], int):
            return (first, self.inner[first][path[1]])
        return (first,)

    def receiver(self, body):
        if not body["locals"][1:] or body["argument_count"] < 1:
            return None
        kind = body["locals"][1]["type"]
        return {"&mut " + SELF: "mut", "&" + SELF: "shared"}.get(kind)

    def kernel(self, block, wanted):
        found = [body for body in self.by_callee.get(block.get("canonical_callee"), ())
                 if body["id"].startswith(SELF + "::") and self.receiver(body) in wanted]
        require(len(found) == 1, "Kernel state handed to " + str(block.get("canonical_callee")))
        return found[0]

    def definitions(self, body):
        found = {}
        for block in body["blocks"]:
            for statement in block["statements"]:
                left, _, right = statement.partition(" = ")
                if LOCAL.fullmatch(left):
                    found.setdefault(left, []).append(("use", right, block))
            if block["kind"] == "call":
                left = block["terminator"].split(" = ", 1)[0]
                if LOCAL.fullmatch(left):
                    found.setdefault(left, []).append(("call", block, block))
        return found

    def source(self, body, found, operand, depth=0):
        """Where a written value comes from, as one of the words the rules use."""
        require(depth < 12, "Value chain too long in " + body["id"])
        operand = operand.strip()
        if operand in ("const true", "const false"):
            return operand[6:]
        if re.fullmatch(r"std::option::Option::<.*>::None", operand):
            return "none"
        inner = OPERAND.fullmatch(operand)
        if not inner:
            return "other"
        text = inner.group(1).strip()
        projected = False
        while True:
            field = PLACE.fullmatch(text) or re.fullmatch(r"\((_\d+)\.(\d+): .*\)", text)
            cast = CAST.fullmatch(text)
            if field or cast:
                text, projected = (field or cast).group(1).strip(), True
                continue
            break
        if not LOCAL.fullmatch(text):
            return "other"
        index = int(text[1:])
        if 1 <= index <= body["argument_count"]:
            return "time" if body["locals"][index]["type"] in TIMES and not projected else "other"
        writes = found.get(text, [])
        writes = [w for w in writes if not (w[0] == "use" and w[1] in ("const true", "const false")
                                            and body["locals"][index]["type"] == "bool" and len(writes) > 1)]
        if len(writes) != 1:
            return "other"
        kind, value, _ = writes[0]
        if kind == "use":
            return self.source(body, found, value, depth + 1)
        callee, arguments = value["canonical_callee"] or "", value["arguments"]
        if callee == "core::clone::Clone::clone" and len(arguments) == 1:
            borrowed = self.borrow(body, found, arguments[0]["value"])
            if borrowed and borrowed[0] == "shared" and self.label(borrowed[1]) == ("initial",) \
                    and len(borrowed[1]) == 1:
                return "initial"
        if callee.endswith("::Try::branch") and len(arguments) == 1:
            return self.source(body, found, arguments[0]["value"], depth + 1)
        if value["terminator"].split(" = ", 1)[1].startswith("std::option::Option::<access::Elevation>::take("):
            borrowed = self.borrow(body, found, arguments[0]["value"])
            if borrowed and borrowed[0] == "mut" and self.label(borrowed[1]) == ("session", "elevation") \
                    and body["locals"][index]["type"] == "std::option::Option<access::Elevation>":
                return "restored"
        return "other"

    def borrow(self, body, found, operand):
        """("mut"|"shared", path) when the operand is one borrow of a field of self."""
        inner = OPERAND.fullmatch(operand.strip())
        if not inner or not LOCAL.fullmatch(inner.group(1)):
            return None
        writes = found.get(inner.group(1), [])
        if len(writes) != 1 or writes[0][0] != "use":
            return None
        for prefix, kind in (("&mut ", "mut"), ("&", "shared")):
            if writes[0][1].startswith(prefix):
                at = place(writes[0][1][len(prefix):])
                if at and at[0] == "_1":
                    return kind, at[1]
                if writes[0][1][len(prefix):].strip() == "(*_1)":
                    return kind, ()
                return None
        return None

    def effects(self, name):
        """(writes, reads) of a kernel method and of those it hands `self` to."""
        if name in self.memo:
            require(self.memo[name] is not None, "Kernel method calls itself: " + name)
            return self.memo[name]
        self.memo[name] = None
        body = self.bodies[name]
        mode = self.receiver(body)
        require(mode, "Not a method of the kernel state: " + name)
        found = self.definitions(body)
        writes, reads, handled = set(), set(), set()
        for block in body["blocks"]:
            for statement in block["statements"]:
                left, _, right = statement.partition(" = ")
                at = place(left)
                if at and at[0] == "_1":
                    require(mode == "mut", "Write through a shared kernel: " + name)
                    writes.add((self.label(at[1]), self.source(body, found, right)))
                require(left.strip() != "(*_1)", "Whole kernel state replaced in " + name)
                for used in re.finditer(r"\(\*_1\)\.(\d+)", right):
                    reads.add(self.access[int(used.group(1))])
                if "&mut (*_1)" in right or "&raw" in right and "(*_1)" in right:
                    handled.add(left.strip())
                elif right.startswith("&mut ") and place(right[5:]) and place(right[5:])[0] == "_1":
                    handled.add(left.strip())
            for used in re.finditer(r"\(\*_1\)\.(\d+)", block["terminator"]):
                reads.add(self.access[int(used.group(1))])
            if block["kind"] != "call":
                continue
            for argument in block["arguments"]:
                value = argument["value"].strip()
                borrowed = self.borrow(body, found, value)
                whole = value in ("copy _1", "move _1") or (borrowed and borrowed[1] == ())
                if whole:
                    wanted = ("shared",) if (borrowed and borrowed[0] == "shared") or mode == "shared" \
                        else ("mut", "shared")
                    more = self.effects(self.kernel(block, wanted)["id"])
                    writes |= more[0]
                    reads |= more[1]
                    if borrowed:
                        handled.discard(OPERAND.fullmatch(value).group(1))
                elif borrowed and borrowed[0] == "mut":
                    target = self.label(borrowed[1])
                    call = block["terminator"].split(" = ", 1)[1]
                    handled.discard(OPERAND.fullmatch(value).group(1))
                    if call.startswith(EMPTIES) and (TAKE + "(" in call or CLEAR + "(" in call
                                                     or call.startswith(MEM_TAKE)):
                        writes.add((target, "emptied"))
                    elif call.startswith("std::option::Option::<") and DEREF + "(" in call \
                            and target == ("authenticator",):
                        reads.add("authenticator")  # its own interface, not the slot
                    else:
                        writes.add((target, "other"))
                elif borrowed:
                    reads.add(self.label(borrowed[1])[0]) if borrowed[1] else None
        # A `&mut` of kernel state that went anywhere but straight into one call.
        for local in handled:
            users = [s for block in body["blocks"] for s in block["statements"] + [block["terminator"]]
                     if re.search(r"\b" + local + r"\b", s.partition(" = ")[2] or s)]
            require(not users or all(u.startswith("drop(") for u in users),
                    "Kernel state borrowed out of sight in " + name)
        self.memo[name] = (writes, reads)
        return self.memo[name]

    def decided_by(self):
        """Every field a decision function reads, itself or through a method it calls."""
        read = set()
        for name in DECISIONS:
            if name in self.bodies:
                written, more = self.effects(name)
                require(not written, "Decision function writes kernel state: " + name)
                read |= more
        require(read, "No decision function found")
        return read


def prove(bodies, schema, name):
    """Accept one kernel method, or say which write the table does not allow."""
    frame = Frame(bodies, schema)
    writes, _ = frame.effects(name)
    decided = frame.decided_by()
    for target, source in sorted(writes):
        if target in BOOKKEEPING:
            require(target[0] not in decided, f"{name}: a decision reads {'.'.join(target)}")
            continue
        require(source in RULES.get(target, ()),
                f"{name}: {'.'.join(target)} written from {source}")
    return sorted(writes)


COUNTER = re.compile(r"std::sync::atomic::Atomic::<u(?:size|64)>::fetch_update::<")


def counter(bodies, name):
    """A kernel function whose one effect is to advance a counter that never wraps."""
    found = [body for body in bodies if body["id"] == name]
    require(len(found) == 1, "Missing or ambiguous counter: " + name)
    calls = [block for block in found[0]["blocks"] if block["kind"] == "call"]
    updates = [block for block in calls if COUNTER.search(block["terminator"])]
    require(len(updates) == 1 and not any("atomic" in block["terminator"] for block in calls
                                          if block is not updates[0]),
            name + ": more than one use of an atomic")
    require(not any(place(s.partition(" = ")[0]) for block in found[0]["blocks"] for s in block["statements"]),
            name + ": writes through a reference")
    steps = [body for body in bodies if body.get("lexical_parent") == name or body["id"].startswith(name + "::{closure")]
    advancing = [body for body in steps if any(
        block["kind"] == "call" and "::checked_add(" in block["terminator"] for block in body["blocks"])]
    require(len(advancing) == 1 and all(
        block["kind"] != "call" or "::checked_add(" in block["terminator"]
        for block in advancing[0]["blocks"]), name + ": the counter does not only advance")
    return True

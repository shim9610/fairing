"""Check command routing in compiler MIR, with independent command semantics."""
from itertools import product
import re

from validation import require

REQUEST = "fairing::services::request::"
EXECUTE = REQUEST + "Impl::execute"
GATE = REQUEST + "Impl::settings_gate"
CX = "fairing::screen::cx::Impl::"
SETTINGS = CX + "request_settings_service"
DECIDE = CX + "allows_settings_operation"
HOST = "fairing::shell::operations::Impl::request_service"
# Required backend operation and settings authority for every command.
# None means that no settings grant may issue that command via this interface.
COMMANDS = {
    "SetTime": ("ClockSource::set_time", None),
    "Power": ("PowerBackend::request", None),
    "WifiEnabled": ("WifiBackend::set_enabled", None),
    "WifiScan": ("WifiBackend::scan", "WIFI_SCAN"),
    "WifiConnect": ("WifiBackend::connect", None),
    "WifiDisconnect": ("WifiBackend::disconnect", None),
    "WifiForget": ("WifiBackend::forget", None),
    "BluetoothEnabled": ("BluetoothBackend::set_enabled", None),
    "BluetoothDiscovering": ("BluetoothBackend::set_discovering", "BLUETOOTH_DISCOVER"),
    "BluetoothPair": ("BluetoothBackend::pair", "BLUETOOTH_PAIR"),
    "BluetoothRespondPairing": ("BluetoothBackend::respond_pairing", "BLUETOOTH_PAIR_RESPONSE"),
    "BluetoothConnect": ("BluetoothBackend::connect", "BLUETOOTH_CONNECT"),
    "BluetoothRemove": ("BluetoothBackend::remove", None),
    "DisplayBrightness": ("DisplayBackend::set_brightness", None),
    "DisplayPower": ("DisplayBackend::set_power", None),
    "AudioVolume": ("AudioBackend::set_volume", None),
    "AudioMuted": ("AudioBackend::set_muted", None),
    "AudioCue": ("AudioBackend::play_cue", None),
    "NetworkConfigure": ("NetworkBackend::configure", "NETWORK_EDIT"),
    "NetworkHostname": ("NetworkBackend::set_hostname", "NETWORK_EDIT"),
}


def call(block, target, args, dest):
    require(block.get("canonical_callee") == target
            and [a["value"] for a in block["arguments"]] == args
            and block["terminator"].startswith(dest + " = "),
            "Wrong argument, result or target for " + target)


def branch(block, value, outcome):
    require(block["kind"] == "switch" and block["discriminant"] == "move " + value
            and not block["statements"] and [a["value"] for a in block["branches"]] == ["0"],
            "Expected direct branch on " + value)
    return block["otherwise"] if outcome else block["branches"][0]["target"]


def decision(blocks):
    """Evaluate the production CFG under every observation, including inconsistent modes."""
    for token, required, other, allowed, current in product((False, True), repeat=5):
        index = 0
        result = None
        seen = set()
        while True:
            require(index not in seen, "Loop in service decision")
            seen.add(index)
            b = blocks[index]
            if b["kind"] == "call":
                target = b["canonical_callee"]
                args, observed = {
                    CX + "token_mode": (["copy _1"], token),
                    CX + "requires_mediation": (["copy _1"], required),
                    CX + "allows": (["copy _1", "copy _2"], allowed),
                    CX + "can_queue_operation": (["copy _1", "copy _3"], current),
                    "core::cmp::PartialEq::ne": (["move _7", "move _8"], other),
                }[target]
                if target == "core::cmp::PartialEq::ne":
                    require(b["statements"] == ["_7 = &_2", "_8 = const screen::cx::Cx::<'_>::allows_settings_operation::promoted[0]"],
                            "Legacy gate comparison changed")
                else:
                    require(not b["statements"], "Service observation substituted")
                dest = b["terminator"].split(" = ", 1)[0]
                call(b, target, args, dest)
                require(len(b["successors"]) == 1, "Unexpected decision unwind path")
                index = b["successors"][0]
                if dest == "_0":
                    result = observed
                else:
                    index = branch(blocks[index], dest, observed)
            elif b["kind"] == "goto":
                require(b["statements"] in (["_0 = const true"], ["_0 = const false"]),
                        "Unrecognized service result")
                result = b["statements"] == ["_0 = const true"]
                index = b["successors"][0]
            else:
                require(b["kind"] == "return" and not b["statements"], "Incomplete decision")
                expected = (allowed and current) if token else (not required and (other or allowed))
                require(result is expected, "Service decision disagrees with authority contract")
                break


def commands(tags, dispatch, gates):
    require(len(tags) == len(COMMANDS) == len(set(v for _, v in tags))
            and {name for name, _ in tags} == COMMANDS.keys(), "Unspecified command")
    def arms(blocks, discr, place):
        entry = blocks[0]
        require(entry["kind"] == "switch" and entry["discriminant"] == "move " + discr
                and entry["statements"] == [f"{discr} = discriminant({place})"],
                "Command discriminant not taken from request")
        return {int(a["value"]): a["target"] for a in entry["branches"]}

    targets = arms(dispatch, "_3", "_2")
    if gates:
        keys = arms(gates, "_2", "(*_1)")
    sites = {}
    for variant, tag in tags:
        method, key = COMMANDS[variant]
        index = targets.get(tag, dispatch[0]["otherwise"])
        b = dispatch[index]
        require(b.get("canonical_callee") == "fairing::services::" + method,
                "Command redirected: " + variant)
        require(index not in sites, "Shared command target")
        sites[index] = variant
        # One selected backend invocation. No second operation, even on unwind.
        require(len(b["successors"]) == 1, "Unexpected command continuation")
        end = dispatch[b["successors"][0]]
        if end["kind"] == "goto":
            end = dispatch[end["successors"][0]]
        require(end["kind"] == "return", "Command replay or unexpected continuation")
        if gates:
            arm = gates[keys.get(tag, gates[0]["otherwise"])]
            stmts = arm["statements"]
            require(arm["kind"] == "goto", "Unexpected settings arm")
            ret = gates[arm["successors"][0]]
            require(ret["kind"] == "return" and not ret["statements"], "Gate result modified")
            if key is None:
                require(stmts == ["_0 = std::option::Option::<&str>::None"], "Host command exposed")
            else:
                match = re.fullmatch(r"(_[0-9]+) = const settings::keys::" + key, stmts[0])
                require(match and stmts[1:] == [
                    f"_0 = std::option::Option::<&str>::Some(move {match[1]})"], "Wrong gate: " + variant)
    return sites


def closure(parent, predicate, block):
    name = "fairing::" + predicate["id"]
    require(predicate["closure"] and predicate["lexical_parent"] == "fairing::" + parent["id"]
            and block["closure_arguments"] == [name], "Unbound service closure")


def once(blocks, index):
    """Check cleanup as well as normal continuations for replay."""
    todo = list(blocks[index]["successors"])
    seen = set()
    while todo:
        i = todo.pop()
        require(i != index, "Replayed service admission")
        if i not in seen:
            seen.add(i)
            todo.extend(blocks[i]["successors"])


def settings_entry(body, predicate):
    blocks = body["blocks"]
    key, test, split, run = blocks[:4]
    closure(body, predicate, test)
    call(key, GATE, ["move _5"], "_4")
    call(test, "core::option::Impl::is_some_and", ["move _4", "move _6"], "_3")
    call(run, SUBMIT + "settings", ["copy _12", "move _10"], "_0")
    require(key["statements"] == ["_13 = const false", "_13 = const true", "_5 = &_2"]
            and len(test["statements"]) == 2 and test["statements"][0] == "_7 = &(*_1)"
            and re.fullmatch(r"_6 = \{closure@[^{}]+\} \{ self: move _7 \}", test["statements"][1])
            and run["statements"] == ["_12 = no_retag copy ((*_1).3: &mut services::Services)",
                                      "_13 = const false", "_11 = move _2", "_10 = screen::cx::SettingsCommand::<'_>(move _11)"],
            "Service request or context substituted")
    require(branch(split, "_3", True) == 3 and branch(split, "_3", False) != 3,
            "Denial reaches service")
    for index in range(1, 4):
        require([b["block"] for b in blocks if index in b["successors"]] == [index - 1]
                and blocks[index - 1]["successors"][0 if index != 3 else 1] == index,
                "Alternate service predecessor")
    once(blocks, 3)
    stamp, admit, ret = predicate["blocks"]
    call(stamp, CX + "authority_stamp", ["copy _5"], "_3")
    call(admit, DECIDE, ["copy _4", "copy _2", "move _3"], "_0")
    require(stamp["statements"] == [f"_{n} = no_retag copy (_1.0: &screen::cx::Cx<'_>)"
                                    for n in (4, 5)]
            and stamp["successors"] == [1] and admit["successors"] == [2]
            and not admit["statements"] and not ret["statements"] and ret["kind"] == "return",
            "Service predicate detached from its result")


SUBMIT = REQUEST + "Impl::submit_"
WRITE = "fairing::shell::settings_dispatch::Impl::"
ISSUERS = {HOST + "::Closure": ("host", 1), SETTINGS: ("settings", 1),
           WRITE + "send_bool_target": ("write", 1),
           WRITE + "apply_setting_to_backend": ("write", 2),
           "fairing::shell::Impl::try_notify": ("notification", 1),
           "fairing::shell::update::Impl::commit_power": ("power", 1)}
TAKE = {"host": "shell::operations", "settings": "screen::cx",
        "write": "shell::settings_dispatch", "power": "shell::update"}


def forwarding(unique, kind):
    """The only private execute callers consume the original permit exactly once."""
    blocks = unique(SUBMIT + kind)["blocks"]
    request = "services::request::ServiceRequest::<'_>::"
    expected = []
    if kind == "notification":
        expected = ["_3 = " + request + "AudioCue(const services::Cue::Notify)"]
    else:
        path = "fairing::" + TAKE[kind] + "::"
        name = path + "Impl::take"
        take = unique(name)
        require(take["impl_owner"] == path + kind.title() + "Command", "Wrong permit type")
        unwrap, = take["blocks"]
        original = ("copy (_1.0: services::PowerRequest)" if kind == "power" else
                    "move (_1.0: services::request::ServiceRequest<'_>)")
        require(unwrap["kind"] == "return" and unwrap["statements"] == ["_0 = " + original],
                "Permit substituted")
        first, *blocks = blocks
        call(first, name, ["copy _2"], "_4" if kind == "power" else "_3")
        require(not first["statements"] and first["successors"] == [1], "Permit bypass")
        if kind == "power":
            expected = ["_3 = " + request + "Power(move _4)"]
    run, ret = blocks
    call(run, EXECUTE, ["copy _1", "move _3"], "_0")
    require(run["statements"] == expected and run["successors"] == [ret["block"]]
            and ret["kind"] == "return" and not ret["statements"], "Command replay or substitution")


def write_cut(body):
    """Both the immediate and pending-target paths must consume a fresh check."""
    blocks = body["blocks"]
    check, = [b for b in blocks if b.get("canonical_callee") == WRITE + "accepts_setting_authority"]
    boolean = body["canonical_id"].endswith("send_bool_target")
    dest, receiver = ("_13", "_14") if boolean else ("_27", "_28")
    call(check, WRITE + "accepts_setting_authority", ["move " + receiver, "copy _2", "copy _4"], dest)
    require(check["statements"] == [receiver + " = &(*_1)"], "Setting receiver changed")
    split, = check["successors"]
    yes = branch(blocks[split], dest, True)
    no = branch(blocks[split], dest, False)
    require(yes != no and [b["block"] for b in blocks if split in b["successors"]] == [check["block"]],
            "Setting predicate bypass")
    todo, seen = [(0, False)], set()
    while todo:
        i, fresh = todo.pop()
        if (i, fresh) in seen:
            continue
        seen.add((i, fresh))
        b = blocks[i]
        if i == split:
            todo.extend([(yes, True), (no, False)])
            continue
        if b.get("canonical_callee") == SUBMIT + "write":
            require(fresh, "Setting command without current authority")
            fresh = False
        todo.extend((j, fresh) for j in b["successors"])
    write_routes(blocks, boolean, split, yes)


def write_routes(blocks, boolean, split, yes):
    """From the positive authority edge, bind each exact key to one command and value."""
    def incoming(index, *expected):
        require([b["block"] for b in blocks if index in b["successors"]] == list(expected),
                "Alternative setting command path")

    def edge(index):
        dest, = blocks[index]["successors"]
        incoming(dest, index)
        return dest

    incoming(yes, split)
    source, text = ("_17", "_16") if boolean else ("_31", "_30")
    require(blocks[yes]["statements"] == [source + " = &((*_2).0: std::borrow::Cow<'_, str>)"],
            "Setting key replaced")
    call(blocks[yes], "core::convert::AsRef::as_ref", ["move " + source], text)
    cursor = edge(yes)
    variants = [("wifi.enabled", "WifiEnabled", 20), ("bluetooth.enabled", "BluetoothEnabled", 19),
                ("audio.muted", "AudioMuted", 18)] if boolean else [
                ("display.brightness", "DisplayBrightness", 36), ("audio.volume", "AudioVolume", 35)]
    req = "services::request::ServiceRequest::<'_>::"
    permit = "shell::settings_dispatch::WriteCommand::<'_>"
    arms = []
    for key, variant, number in variants:
        result = "_" + str(number)
        require(not blocks[cursor]["statements"], "Setting key mutated")
        call(blocks[cursor], "core::cmp::PartialEq::eq", ["copy " + text, 'const "' + key + '"'], result)
        test = edge(cursor)
        arm = branch(blocks[test], result, True)
        cursor = branch(blocks[test], result, False)
        require(arm != cursor, "Setting match ignored")
        incoming(arm, test)
        if (key, variant, number) != variants[-1]:
            incoming(cursor, test)
        b = blocks[arm]
        if boolean:
            require(b["kind"] == "goto" and b["successors"] == [16] and
                    b["statements"] == ["_15 = " + req + variant + "(copy _3)"], "Wrong setting variant")
            arms.append(arm)
        else:
            n = 37 if number == 36 else 41
            require(b["statements"] == [
                f"_{n} = &mut ((*_1).6: services::Services)", f"_{n+3} = copy _15",
                f"_{n+2} = {req}{variant}(move _{n+3})", f"_{n+1} = {permit}(move _{n+2})"],
                "Wrong setting variant")
            call(b, SUBMIT + "write", [f"move _{n}", f"move _{n+1}"], "_29")
    if boolean:
        incoming(16, *arms)
        require(blocks[16]["statements"] == ["_22 = &mut ((*_1).6: services::Services)",
                "_24 = move _15", "_23 = " + permit + "(move _24)"], "Boolean command replaced")
        call(blocks[16], SUBMIT + "write", ["move _22", "move _23"], "_21")


def prove(profile, data):
    bodies = [b for crate in data for b in crate["bodies"]]
    def unique(name):
        matches = [b for b in bodies if b["canonical_id"] == name]
        require(len(matches) == 1, "Missing or ambiguous service body: " + name)
        return matches[0]

    tags, = [t["tags"] for crate in data for t in crate["storage_schema"]
             if t["local"] and t["id"] == REQUEST + "ServiceRequest"]
    dispatch = unique(EXECUTE)
    require(dispatch["visibility"] == REQUEST[:-2] and dispatch["impl_owner"] == "fairing::services::Services",
            "Raw service entry exported")
    host = unique(HOST)
    adapter = unique(HOST + "::Closure")
    require(host["impl_owner"] == "fairing::shell::Shell", "Host capability moved")
    closure(host, adapter, host["blocks"][1])
    bind, submit = host["blocks"][1:3]
    call(bind, "fairing::once", ["move _8"], "_7")
    require(bind["successors"][0] == 2 and not submit["statements"], "Detached host callback")
    once(host["blocks"], 1)
    once(host["blocks"], 2)
    call(submit, "fairing::shell::Impl::contain_fault", ["copy _1", "move _7"], "_6")
    call(adapter["blocks"][0], SUBMIT + "host", ["move _4", "move _5"], "_3")
    require(adapter["blocks"][0]["statements"] == [
        "_4 = &mut ((*_2).6: services::Services)", "_6 = move (_1.1: services::request::ServiceRequest<'_>)", "_5 = shell::operations::HostCommand::<'_>(move _6)"],
        "Host request substituted")
    once(adapter["blocks"], 0)
    gates = None
    if profile == "all":
        entry = unique(SETTINGS)
        settings_entry(entry, unique(SETTINGS + "::Closure"))
        decision(unique(DECIDE)["blocks"])
        gates = unique(GATE)["blocks"]
    expected = {}
    for issuer, (kind, count) in ISSUERS.items():
        if kind == "settings" and profile != "all":
            continue
        origin = unique(issuer)
        if kind == "write":
            write_cut(origin)
        expected[origin["id"]] = [SUBMIT + kind] * count
        forwarding(unique, kind)
        expected[unique(SUBMIT + kind)["id"]] = [EXECUTE]
    def restricted(name):
        return name in (HOST, EXECUTE) or name.startswith(SUBMIT)
    methods = {"fairing::services::" + name for name, _ in COMMANDS.values()}
    for b in bodies:
        refs = [r["id"] for r in b["protocol_references"] if restricted(r["id"])]
        calls = [c.get("canonical_callee") for c in b["blocks"]
                 if restricted(c.get("canonical_callee", ""))]
        require(refs == calls == expected.get(b["id"], []), "Unexpected service command reference: " + b["id"])
        if b is not dispatch:
            require(not any(r["id"] in methods for r in b["protocol_references"])
                    and not any(c.get("canonical_callee") in methods for c in b["blocks"]),
                    "Direct backend command outside dispatcher: " + b["id"])
    sites = commands(tags, dispatch["blocks"], gates)
    return {("fairing::" + dispatch["id"], i): variant for i, variant in sites.items()}

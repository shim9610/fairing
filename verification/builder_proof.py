"""Prove absence of raw hook fields at the protected builder's success edge."""
import re

from contract_types import Values
from service_proof import branch, call
from validation import require

BUILDER = "fairing::shell::builder::ShellBuilder"
IMPL = "fairing::shell::builder::Impl::"
CHECK = IMPL + "validate_protected_hooks"
CALLABLES = {"core::ops::function::" + t for t in ("Fn", "FnOnce", "FnMut")} | {"function-pointer"}


def entry(body):
    b = body["blocks"]
    token = Values(body).local(3)
    for field in ("fairing::config::AccessConfig::session_tokens", "fairing::config::ShellConfig::access",
                  BUILDER + "::config"):
        require(token[0] == "field" and token[2] == field, "Wrong token-mode observation")
        token = token[1]
    require(token == ("parameter", 1) and b[0]["discriminant"] == "move _3"
            and b[0]["branches"] == [{"value": "0", "target": 1}] and b[0]["otherwise"] == 3,
            "Protected builder bypasses token mode")
    call(b[3], CHECK, ["move _9"], "_8")
    call(b[4], "core::ops::try_trait::Try::branch", ["move _8"], "_7")
    call(b[7], IMPL + "build", ["move _13", "copy _2"], "_12")
    call(b[9], "core::result::Impl::map", ["move _12", "shell::protected::ProtectedShell::new"], "_0")
    require(b[3]["statements"] == ["_9 = &_1"] and not b[4]["statements"]
            and b[5]["statements"] == ["_10 = discriminant(_7)"]
            and b[5]["discriminant"] == "move _10"
            and b[5]["branches"] == [{"value": "0", "target": 7}, {"value": "1", "target": 8}]
            and b[5]["otherwise"] == 6 and b[6]["kind"] == "unreachable"
            and b[7]["statements"] == ["_14 = const false", "_13 = move _1"] and not b[9]["statements"],
            "Builder or validation result substituted")
    for src, dst in ((0, 3), (3, 4), (4, 5), (5, 7), (7, 9)):
        require([x["block"] for x in b if dst in x["successors"]] == [src]
                and b[src]["successors"][int(src == 0)] == dst, "Alternate builder path")
    require([x["block"] for x in b if x.get("canonical_callee") == IMPL + "build"] == [7],
            "Extra builder invocation")


def checks(body):
    """On Some the only continuation must return Err. Follow None to the next test."""
    values = Values(body)
    b = body["blocks"]
    paths = set()
    index = 0
    seen = set()
    while b[index]["kind"] == "call":
        require(index not in seen, "Cycle in hook chain")
        seen.add(index)
        test = b[index]
        require(all(re.fullmatch(r"_\d+ = &\(\(\*_\d+\)\.\d+: .+\)", s)
                    for s in test["statements"]), "Unexpected write before hook validation")
        source = values.operand(test["argument_values"][0])
        require(source[0] == "reference", "Expected builder field reference")
        source = source[1]
        path = []
        while source[0] == "field":
            path.append(source[2])
            source = source[1]
        require(source == ("parameter", 1) and path and tuple(path) not in paths,
                "Repeated or unrelated builder field")
        require(len(test["successors"]) == 1, "Unexpected hook continuation")
        if test["canonical_callee"] == "core::option::Impl::as_ref":
            require(path == [BUILDER + "::wallpaper"], "Unexpected conditional hook")
            predicate = b[test["successors"][0]]
            require(not predicate["statements"] and predicate["canonical_callee"] == "core::option::Impl::is_some_and"
                    and predicate["arguments"][0]["value"] == "move " + test["terminator"].split(" = ")[0]
                    and predicate["arguments"][1]["value"] == "shell::builder::wallpaper_has_callback",
                    "Wallpaper predicate substituted")
            test = predicate
        else:
            require(test["canonical_callee"] == "core::option::Impl::is_some", "Missing presence check")
            paths.add(tuple(path))
        split = b[test["successors"][0]]
        dest = test["terminator"].split(" = ")[0]
        reject = b[branch(split, dest, True)]
        require(reject.get("canonical_callee") == CHECK + "::rejected" and len(reject["successors"]) == 1,
                "Installed hook reached success path")
        error = b[reject["successors"][0]]
        require(error["kind"] == "goto" and len(error["statements"]) == 1
                and error["statements"][0].startswith("_0 = std::result::Result::<(), fairing_widgets::Error>::Err("),
                "Hook rejection does not return Err")
        ret = b[error["successors"][0]]
        require(ret["kind"] == "return" and not ret["statements"], "Hook rejection overwritten")
        index = branch(split, dest, False)
    success = b[index]
    require(success["kind"] == "goto" and success["statements"] == [
        "_0 = std::result::Result::<(), fairing_widgets::Error>::Ok(const ())"]
        and b[success["successors"][0]]["kind"] == "return", "No successful validation path")
    return paths


def prove(data):
    definitions = {d["id"]: d for crate in data for d in crate["storage_schema"] if d["local"]}
    bodies = [b for crate in data for b in crate["bodies"] if b["impl_owner"] == BUILDER]
    build, = [b for b in bodies if b["canonical_id"] == IMPL + "build_protected"]
    validate, = [b for b in bodies if b["canonical_id"] == CHECK]
    entry(build)
    paths = checks(validate)
    # Keep full paths, so two nested fields of the same owner cannot cover each other.
    expected = set()
    for outer in definitions[BUILDER]["fields"]:
        if CALLABLES.intersection(outer["raw_protocols"]):
            expected.add((outer["id"],))
        nested = definitions.get(outer["shape"].get("id"))
        if nested:
            for inner in nested["fields"]:
                if CALLABLES.intersection(inner["raw_protocols"]):
                    expected.add((inner["id"], outer["id"]))
    require(expected and expected <= paths, "Unchecked callable builder fields: " + str(expected - paths))
    return sorted(expected)


def protected_ingress(data):
    """Verify the constructor inventory separately from the hook checks."""
    facade = "fairing::shell::protected::ProtectedShell"
    new = "fairing::shell::protected::Impl::new"
    constructors = []
    references = []
    for crate in data:
        for body in crate["bodies"]:
            for fact in body["constructions"]:
                if fact["owner"] == facade:
                    constructors.append((body["canonical_id"], body["impl_owner"]))
            for ref in body["protocol_references"]:
                if ref["id"] == new:
                    references.append(body["canonical_id"])
    require(constructors == [(new, facade)] and set(references) == {IMPL + "build_protected"},
            "Alternate protected shell constructor")
    paths = prove(data)
    # Credit only fields private to this builder module. Shared stores may be
    # populated outside this constructor and need additional evidence.
    private = {f["id"] for crate in data for owner in crate["storage_schema"] if owner["local"]
               for f in owner["fields"] if f["visibility"] == "fairing::shell::builder"}
    return {path[0] for path in paths if set(path) <= private}

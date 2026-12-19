"""Interprocedural fresh-admission effects, including matching call continuations.

Two abstract states suffice: fresh authority, or consumed authority. A payload
entry consumes it; a mediated invocation checks its operation from fresh state
and returns consumed. Function summaries preserve both states and reachable
violations, even on nonreturning paths. Fixed points include recursive helpers.
"""
from collections import defaultdict, deque



def scope_calls(bodies, calls, sinks, guards, clobbers):
    """Keep each concrete instantiation of the scoped TLS reader distinct.

    The reader is generic over F. Combining its callers would splice the
    observer from allowed into restrict before the protected payload. Only
    specialize the uniquely forwarded FnOnce argument. Keep every other
    edge, including cleanups. The independent effect inventory is unchanged.
    """
    from contract_types import Values
    from validation import require

    reader = "fairing_widgets::kernel::_::<impl kernel::POLICY<'static>>::with"
    if reader not in bodies:
        return bodies, calls
    body = bodies[reader]
    forwarding = [q for q in body['blocks'] if q.get('callable_trait')]
    require(len(forwarding) == 1, 'Ambiguous scope reader dispatch')
    invoke = forwarding[0]
    site = reader, invoke['block']
    require(invoke.get('canonical_callee') == 'core::ops::function::FnOnce::call_once'
            and Values(body).operand(invoke['argument_values'][0]) == ('parameter', 2)
            and invoke['argument_objects'][0] == [{'kind': 'parameter', 'index': 0, 'name': 'F'}],
            'Scope reader does not forward F directly')
    require(all((reader, q['block']) not in sinks and (reader, q['block']) not in guards
                and (reader, q['block']) not in clobbers for q in body['blocks']),
            'Scope reader has independent effects')
    result, edges = dict(bodies), dict(calls)
    for caller, targets in calls.items():
        if (reader, 0) not in targets:
            continue
        name, index = caller
        block = bodies[name]['blocks'][index]
        if block.get('callee') != reader.removeprefix('fairing_widgets::') or not block['local_callee']:
            continue
        objects = block['argument_objects'][1]
        require(len(objects) == 1 and objects[0]['kind'] == 'definition'
                and [g['objects'] for g in block['generic_objects'] if g['index'] == 0] == [objects],
                'No unique concrete scope reader argument')
        target = objects[0]['id']
        require((target, 0) in calls[site] and bodies[target]['closure']
                and block['closure_arguments'] == [target], 'Missing scope reader closure')
        instance = (reader, name, index)
        result[instance] = body
        edges[caller] = (targets - {(reader, 0)}) | {(instance, 0)}
        for q in body['blocks']:
            key = reader, q['block']
            edges[instance, q['block']] = {(target, 0)} if key == site else calls.get(key, set())
    return result, edges


def check(bodies, calls, sinks, guards, bridge_roots, clobbers=frozenset()):
    bodies, calls = scope_calls(bodies, calls, sinks, guards, clobbers)
    owners = defaultdict(set)
    callers = defaultdict(set)
    eventful = set()
    for name, body in bodies.items():
        for block in body['blocks']:
            node = (name, block['block'])
            for target, _ in calls.get(node, set()) | guards.get(node, set()):
                owners[name].add(target)
                callers[target].add(name)
            if node in sinks or node in guards or node in clobbers or block['kind'] == 'unsupported':
                eventful.add(name)
    queue = deque(eventful)
    while queue:
        for caller in callers[queue.popleft()]:
            if caller not in eventful:
                eventful.add(caller)
                queue.append(caller)
    summaries = {(name, fresh): (frozenset(), False) for name in eventful for fresh in (False, True)}

    def summary(name, fresh):
        return summaries.get((name, fresh), (frozenset([fresh]), False))

    def evaluate(name, initial):
        body = bodies[name]
        pending = [(0, initial)]
        seen = set()
        exits = set()
        violation = False
        while pending:
            index, fresh = pending.pop()
            if (index, fresh) in seen:
                continue
            seen.add((index, fresh))
            block = body['blocks'][index]
            node = (name, index)
            if block['kind'] == 'unsupported':
                violation = True
            if block['kind'] == 'return':
                exits.add(fresh)
                continue
            states = set()
            if node in guards:
                # A nested attempt may run arbitrary admitted code. Its return
                # never restores an older caller authorization, even if denied.
                states.add(False)
                if not guards[node]:
                    violation = True
                for target, _ in guards[node]:
                    _, error = summary(target, True)
                    violation |= error
            elif node in clobbers:
                states.add(False)
            else:
                if node in sinks:
                    violation |= not fresh
                    states.add(False)
                for target, _ in calls.get(node, ()):
                    result, error = summary(target, fresh)
                    states.update(result)
                    violation |= error
                if node not in sinks and not calls.get(node):
                    states.add(fresh)
            for state in states:
                pending.extend((target, state) for target in block['successors'])
        return frozenset(exits), violation

    pending = deque(eventful)
    queued = set(eventful)
    while pending:
        name = pending.popleft()
        queued.remove(name)
        changed = False
        for fresh in (False, True):
            old = summaries[name, fresh]
            new = evaluate(name, fresh)
            # Monotone union retains nonterminating-path violations too.
            merged = (old[0] | new[0], old[1] or new[1])
            if merged != old:
                summaries[name, fresh] = merged
                changed = True
        if changed:
            for caller in callers[name]:
                if caller not in queued:
                    queued.add(caller)
                    pending.append(caller)
    return [{'kind': 'callback-without-fresh-admission', 'body': name}
            for name in sorted(bridge_roots) if summary(name, True)[1]]

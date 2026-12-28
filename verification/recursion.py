"""Every recursion of the product ends: the compiled call graph, and why each cycle left in it does.

The graph errs towards too many edges. A call on a type parameter goes to every implementation the
types named on the way can stand for, one through a trait object to every implementation of the
trait, one through a stored function to every function stored under that signature, a call into a
library to every library trait of the types handed to it, and a dropped value to every destructor.
What the host supplies is its own: its types and functions are not followed.
"""
import re
from collections import defaultdict

from validation import require

FAMILY = ({'PartialEq', 'Eq', 'Hash', 'Ord', 'PartialOrd'}, {'Clone'}, {'Default'}, {'Debug'}, {'Display'}, {'Drop'})
LIBRARY = re.compile(r'(std|core|alloc|egui|eframe|epaint|emath|serde\w*)::')
PARAMETER = re.compile(r'(?<![\w:])(?:[A-Z]|Self)(?![\w:])|\bimpl ')
WORD = re.compile(r'[A-Za-z_]\w*')
CLOSURE = re.compile(r'closure@([^}]*)\}')
FUNCTION = re.compile(r'\bdyn (?:for<[^>]*> ?)?(?:\w+::)*Fn(?:Mut|Once)?\(')


def signature(text):
    """What a stored function takes and gives, without lifetimes and paths."""
    found = FUNCTION.search(text)
    if not found:
        return None
    depth, at = 1, found.end()
    while depth and at < len(text):
        depth += (text[at] in '([<') - (text[at] in ')]' or text[at] == '>' and text[at - 1] != '-')
        at += 1
    given, rest = text[found.end():at - 1], text[at:]
    result = ''
    if rest.startswith(' -> '):
        depth = 0
        for i, c in enumerate(rest[4:]):
            step = (c in '([<') - (c in ')]' or c == '>' and rest[3 + i] != '-')
            if depth + step < 0 or depth == 0 and (c == ',' or rest[4 + i:].startswith(' + ')):
                break
            depth, result = depth + step, result + c
    return tuple(re.sub(r"for<[^>]*> ?|'\w+ ?|\s|\w+::|<,*>", '', part) for part in (given, result))


def given_to(operand):
    """The type arguments of a call: what stands in angle brackets, less the type a method is of."""
    if operand.startswith('<'):
        end = closing(operand, 0)
        kind = re.sub(r'^[^<]*', '', operand[1:end].split(' as ')[0])
        operand = kind + operand[end + 1:]
    out, depth = '', 0
    for i, c in enumerate(operand):
        depth += (c == '<') - (c == '>' and operand[i - 1] != '-')
        out += c if depth else ' '
    return out


def closing(text, start):
    depth = 0
    for i in range(start, len(text)):
        depth += (text[i] == '<') - (text[i] == '>' and text[i - 1] != '-')
        if not depth:
            return i
    raise AssertionError('Unclosed type: ' + text)


class Graph:
    def __init__(self, p):
        self.p = p
        self.impls, self.library, self.places = defaultdict(set), defaultdict(set), {}
        for name, body in p.bodies.items():
            found = re.match(r'\w+::<(.*) as (.*)>::(\w+)$', name)
            if body.body['closure']:
                place = CLOSURE.search(self.type(body, 1))
                if place:
                    self.places[place.group(1)] = name
            elif found:
                kind = re.sub(r"^(&|'\w+ |mut )*", '', found.group(1))
                head = re.sub(r'<.*', '', kind).rsplit('::', 1)[-1]
                trait = re.sub(r'<.*', '', found.group(2))
                self.impls[trait.rsplit('::', 1)[-1]].add((head, found.group(3), name))
                if LIBRARY.match(trait):
                    self.library[head].add((trait.rsplit('::', 1)[-1], name))
        self.heads = {h for s in self.impls.values() for h, _, _ in s if not re.fullmatch('[A-Z]', h)}
        self.stored, self.erased = self.storage()
        self.steps = {name: self.read(name, body) for name, body in p.bodies.items()}
        self.generic = {n for n, b in p.bodies.items()
                        if re.search(r'(?<![\w:])[A-Z](?![\w:])', n) or any(PARAMETER.search(l['type']) for l in b.body['locals'])}

    @staticmethod
    def type(body, local):
        return next((l['type'] for l in body.body['locals'] if l['local'] == local), '')

    def storage(self):
        """Which functions stand behind each signature, and which types behind each trait object."""
        stored, casts, takers = defaultdict(set), [], defaultdict(set)
        for name, body in self.p.bodies.items():
            for block in body.blocks.values():
                for s in block['statements']:
                    if 'Unsize' not in s or 'dyn ' not in s:
                        continue
                    source = re.search(r'(?:move|copy) (_\d+) as', s)
                    kind = self.type(body, int(source.group(1)[1:])) if source else ''
                    target, place = s.split(' as ', 1)[-1], CLOSURE.search(kind)
                    if FUNCTION.search(target):
                        if place:
                            stored[signature(target)].add(self.places[place.group(1)])
                        else:
                            takers[body.body['canonical_id']].add(signature(target))
                    for trait in re.findall(r'dyn (?:\w+::)*(\w+)', target):
                        casts.append((trait, kind))
        for body in self.p.bodies.values():
            for block in body.blocks.values():
                if block['kind'] == 'call' and block.get('canonical_callee') in takers:
                    for a in block['arguments']:
                        for place in CLOSURE.findall(a['type']):
                            for s in takers[block['canonical_callee']]:
                                stored[s].add(self.places[place])
        erased = defaultdict(set)
        for trait, kind in casts:
            erased[trait] |= self.named(kind)
        return stored, erased

    def targets(self, crate, block):
        """The compiled bodies a call names."""
        callee = str(block.get('callee') or '')
        exact = next((q for q in (crate + '::' + callee, callee) if q in self.p.bodies), None)
        if exact:
            return [exact]
        own = block.get('local_callee') or str(block.get('canonical_callee')).startswith('fairing')
        return self.p.owners.get(block.get('canonical_callee'), []) if own else []

    def read(self, name, body):
        """Each way out of a body: the block, a named target or the heads to look a method up in."""
        crate, out = name.split('::')[0], []
        for at, block in body.blocks.items():
            for s in block['statements']:
                out += [(at, 'has', self.places[c], '') for c in CLOSURE.findall(s) if c in self.places]
            if block['kind'] == 'drop':
                local = re.search(r'_\d+', block['terminator'])
                out.append((at, 'library', ({'Drop'}, False), self.type(body, int(local.group(0)[1:]))))
            if block['kind'] != 'call':
                continue
            operand, trait = str(block.get('operand') or ''), re.sub(r'<.*', '', str(block.get('trait') or ''))
            trait, given = trait.rsplit('::', 1)[-1], ' '.join(a['type'] for a in block['arguments'])
            named = self.targets(crate, block)
            out += [(at, 'call', to, operand if re.search(r'::<[A-Z] as ', to) else given_to(operand)) for to in named]
            for a in block['arguments']:
                value = re.sub(r'^const ', '', a['value'])
                for to in (value, re.sub(r'::<.*>$', '', value)):
                    if crate + '::' + to in self.p.bodies:
                        out.append((at, 'call', crate + '::' + to, value))
            first = block['arguments'][0]['type'] if block['arguments'] else ''
            # Whoever is handed a stored function may run it.
            for a in block['arguments']:
                if FUNCTION.search(a['type']):
                    out += [(at, 'stored', to, '') for to in self.stored[signature(a['type'])]]
            if trait in ('Fn', 'FnMut', 'FnOnce'):
                out += [(at, 'call', self.places[c], '') for c in CLOSURE.findall(first) if c in self.places]
            elif trait:
                known = re.match(r'<(.*) as ', operand)
                kind = known.group(1) if known else first
                method = str(block['callee']).rsplit('::', 1)[-1]
                out.append((at, 'method', (trait, method), kind))
            elif not named:
                # What was made a trait object here is what the library gets as one.
                for t in re.findall(r'\bdyn (?:\w+::)*(\w+)', given):
                    given += ' ' + ' '.join(self.type(body, int(l)) for b in body.blocks.values() for s in b['statements']
                                            for l in re.findall(r'(?:move|copy) _(\d+) as [^;]*dyn (?:\w+::)*%s\b.*Unsize' % t, s))
                # Without a value in hand it can only call what needs none.
                out.append((at, 'library', (None, not block['arguments']), operand + ' ' + given))
        return out

    def named(self, text):
        """The product's types a text names, and the traits it names objects of."""
        return set(WORD.findall(text)) & self.heads | {
            'dyn ' + t for t in re.findall(r'\bdyn (?:for<[^>]*> ?)?(?:\w+::)*(\w+)', text) if t in self.impls}

    def out(self, node):
        """The nodes one step from `node`, each with the block that takes it and how."""
        name, inside = node
        # A method found through a type parameter is called on a type inside the caller's own, so
        # the types it can stand for shrink: `inside` loses the one the step has gone into.
        for at, how, to, text in self.steps[name]:
            types = self.named(text)
            if PARAMETER.search(text) or how == 'has':
                types |= inside
            if how in ('call', 'has', 'stored'):
                yield self.node(to, types), at, how
            elif how == 'library':
                family = to[0]
                for head in types:
                    for trait, method in self.library.get(head, ()):
                        if to[1] and self.p.bodies[method].body['argument_count']:
                            continue
                        if not family or trait in family:
                            yield self.node(method, types - {head}), at, how
            else:
                trait, wanted = to
                head = re.sub(r"^(&|'\w+ |mut )*", '', text)
                bare = re.sub(r'<.*', '', head).rsplit('::', 1)[-1]
                erased = 'dyn ' + trait in (self.named(text) if bare in self.heads else types)
                family = {trait} if bare in self.heads else next((f for f in FAMILY if trait in f), {trait})
                for t in family:
                    for owner, method, body in self.impls[t]:
                        if (t != trait or method == wanted) and (erased or owner == bare or re.fullmatch('[A-Z]', owner) or bare not in self.heads and owner in types):
                            yield self.node(body, (self.erased[trait] if erased else types) - {owner}), at, 'object' if erased else how

    def node(self, name, types):
        return name, frozenset(types) if name in self.generic else frozenset()

    def cycles(self):
        """The strongly connected parts of the graph that can go round, with their inner edges."""
        order, low, stack, held, edges, found = {}, {}, [], set(), {}, []

        def enter(node):
            order[node] = low[node] = len(order)
            stack.append(node)
            held.add(node)
            edges[node] = list(self.out(node))
            work.append((node, iter(edges[node])))
        for root in [(n, frozenset()) for n in self.p.bodies]:
            if root in order:
                continue
            work = []
            enter(root)
            while work:
                at, following = work[-1]
                for to, _, _ in following:
                    if to not in order:
                        enter(to)
                        break
                    if to in held:
                        low[at] = min(low[at], order[to])
                else:
                    work.pop()
                    if work:
                        low[work[-1][0]] = min(low[work[-1][0]], low[at])
                    if low[at] == order[at]:
                        part = set()
                        while at not in part:
                            part.add(stack.pop())
                        held -= part
                        inner = {(a, to, block, how) for a in part for to, block, how in edges[a] if to in part}
                        if inner:
                            found.append(inner)
        self.edges = edges
        return found


def origins(body, text, seen=()):
    """Where a value comes from: (parameter, the field taken of it or None for all of it)."""
    found = set()
    for hit in re.finditer(r'\b_(\d+)\b', text):
        local = int(hit.group(1))
        if 1 <= local <= body.body['argument_count']:
            field = re.match(r'\)?(?: as \w+\))?\.(\d+): ', text[hit.end():])
            found.add((local, int(field.group(1)) if field else None))
        elif local not in seen:
            made = body.defs.get(local, [])
            if not made:
                found.add((0, None))
            for d in made:
                if isinstance(d, str):
                    found |= origins(body, d, seen + (local,))
                elif d.get('local_callee') or str(d.get('canonical_callee')).startswith('fairing'):
                    found.add((0, None))
                else:
                    for a in d['arguments']:
                        found |= origins(body, a['value'], seen + (local,))
    return found


def into_itself(p, names, graph):
    """The function calls itself only on a proper part of a value it was given."""
    name = min(names, key=len)
    body, within = p.bodies[name], sorted(names - {name})
    if any(not re.fullmatch(re.escape(name) + r'::\{closure#\d+\}', c) for c in within):
        return False
    # Nothing is put into a list on the way down.
    if any(b['kind'] == 'call' and re.search(r'::(push\w*|insert|append|extend|successors|from_fn)$', str(b.get('callee')))
           and any(re.search(r'\b%s\b' % k, a['type']) for a in b['arguments'][1:] for k in kinds(body, 1))
           for n in names for b in p.bodies[n].blocks.values()):
        return False

    def parts(at, value):
        found = origins(p.bodies[at], value)
        if at == name:
            return found
        # Inside a closure: what it captured, or the item a library iterator hands it.
        place = CLOSURE.search(Graph.type(p.bodies[at], 1)).group(1)
        made = [s for b in body.blocks.values() for s in b['statements'] if 'closure@' + place + '}' in s]
        used = [b for b in body.blocks.values() if b['kind'] == 'call' and any(place in a['type'] for a in b['arguments'])]
        if len(made) != 1 or len(used) != 1:
            return {(0, None)}
        captured, up = re.findall(r'\w+: ((?:move|copy) _\d+)', made[0].split('} {', 1)[-1]), set()
        for local, field in found:
            if local == 1 and field is not None and field < len(captured):
                up |= origins(body, captured[field])
            elif local == 2 and not (used[0].get('local_callee') or str(used[0].get('canonical_callee')).startswith('fairing')):
                for a in used[0]['arguments']:
                    if place not in a['type']:
                        up |= origins(body, a['value'])
            else:
                up.add((0, None))
        return up
    calls = [(n, b) for n in names for b in p.bodies[n].blocks.values()
             if b['kind'] == 'call' and p.bodies[n].callee(b) == body.body['canonical_id']]
    # Through a library: everything of the value it is handed is a proper part.
    through = {(n, at) for (n, _), out in graph.edges.items() if n in names
               for to, at, how in out if to[0] in names and how == 'library'}
    if through:
        handed = [parts(n, a['value']) for n, at in through for a in p.bodies[n].blocks[at].get('arguments', ())]
        return not calls and len(names) == 1 and bool(handed) and all(handed) and all(
            local == 1 and field is not None for got in handed for local, field in got)
    return bool(calls) and any(all((got := parts(n, b['arguments'][i]['value'])) and all(
        local == i + 1 and field is not None for local, field in got) for n, b in calls)
        for i in range(body.body['argument_count']))


def kinds(body, local):
    """The named types a parameter is of."""
    return {re.sub(r'<.*', '', w) for w in re.findall(r'(\w+)(?:<|$)', Graph.type(body, local))} - {'mut'}


def counted(p, names):
    """The function hands itself a depth one larger, and leaves at once past a constant one."""
    if len(names) != 1:
        return False
    body = p.bodies[next(iter(names))]
    entry = body.blocks[0]
    calls = [b for b in body.blocks.values() if b['kind'] == 'call' and body.callee(b) == body.body['canonical_id']]
    for i in range(body.body['argument_count']):
        guard = [m.group(1) for s in entry['statements']
                 if (m := re.fullmatch(r'(_\d+) = Gt\(copy _%d, const [\w:]+\)' % (i + 1), s))]
        if entry['kind'] != 'switch' or not guard or entry['terminator'].split(')')[0] != 'switchInt(move ' + guard[0]:
            continue
        below = [b['target'] for b in entry['branches'] if str(b['value']) == '0']
        if body.defs.get(i + 1) or len(below) != 1 or entry['otherwise'] == below[0]:
            continue
        up = r'\(?(?:Add|AddWithOverflow)\(a%d, 1_usize\)(?:\.0)?\)?' % (i + 1)
        if calls and all(below[0] in body.dominators[b['block']] and re.fullmatch(up, summed(body, b['arguments'][i]['value']))
                         for b in calls) and not body.reaches(
                             {'successors': [entry['otherwise']]}, {'block': below[0]}):
            return True
    return False


def summed(body, value):
    """An argument with the locals of a sum written out."""
    while (hit := re.search(r'(?:move|copy) \(?(_(\d+))(\.0: usize\))?', value)) and int(hit.group(2)) in body.defs:
        made = body.defs[int(hit.group(2))]
        if len(made) != 1 or not isinstance(made[0], str):
            return ''
        value = value[:hit.start()] + made[0] + ('.0' if hit.group(3) else '') + value[hit.end():]
    return re.sub(r'(?:copy|move) _(\d+)', r'a\1', value).replace('const ', '')


def other_case(p, names):
    """One of two functions calls the other only on one case of an enum, and is called back with
    another case made on the spot."""
    if len(names) != 2:
        return False
    for first, second in (sorted(names), sorted(names, reverse=True)):
        one, two = p.bodies[first], p.bodies[second]
        there, back = one.calls(two.body['canonical_id']), two.calls(one.body['canonical_id'])
        cases = [set(re.findall(r'\(_1 as (\w+)\)', ' '.join(b['statements']))) for b in there]
        made = [re.match(r'([\w:<>\']+)::(\w+)\(', two.value(b['arguments'][0]['value'])) for b in back]
        if there and back and all(len(c) == 1 for c in cases) and all(made) and not one.defs.get(1) and all(
                m.group(2) not in c for m in made for c in cases):
            return True
    return False


def asked_once(p, names, graph):
    """What a lock put off is taken out before it is launched, and nothing on the way back to
    asking puts anything in: launched from there, a launch finds nothing left to ask."""
    shell = 'fairing::shell::'
    ask = shell + 'authentication::<impl shell::Shell>::ask_after_lock'
    if ask not in names:
        return False
    slot = r'\(\(?\*_\d+\)\.%d: std::option::Option<\(access::Gate, ' % [
        f['id'].rsplit('::', 1)[1] for f in p.types[shell + 'Shell']['fields']].index('after_lock')
    fills = {n for n, b in p.bodies.items() if n != ask for block in b.blocks.values() for s in block['statements']
             if re.search(r'&(mut|raw mut) ' + slot, s) or re.match(slot, s) and not b.value(s.split(' = ', 1)[1]).endswith('::None')}
    # An earlier value moved in by a call shows as the destination of the call.
    fills |= {n for n, b in p.bodies.items() for block in b.blocks.values()
              if block['kind'] == 'call' and re.match(slot, block['terminator'])}
    steps = defaultdict(set)
    for (name, _), out in graph.edges.items():
        steps[name] |= {(to[0], at) for to, at, _ in out}
    reach, todo = set(fills), list(fills)
    back = defaultdict(set)
    for name, out in steps.items():
        for to, _ in out:
            back[to].add(name)
    while todo:
        for name in back[todo.pop()] - reach - {ask}:
            reach.add(name)
            todo.append(name)
    require(fills, 'Nothing puts off a launch: ' + ask)
    body = p.bodies[ask]
    took = [b for b in body.blocks.values() if b['kind'] == 'call' and str(b.get('callee')).endswith('Option::<T>::take')
            and any(re.search(r'&mut ' + slot, s) for s in b['statements'])]
    if len(took) != 1:
        return False
    for name in names:
        body = p.bodies[name]
        for to, at in steps[name]:
            if to not in names:
                continue
            if name == ask and not body.before(took[0], body.blocks[at]):
                return False
            for other, first in steps[name]:
                if other in reach and body.reaches(body.blocks[first], body.blocks[at]) and (
                        name != ask or body.reaches(took[0], body.blocks[first])):
                    return False
            if name in fills:
                return False
    # Every way round goes through the asking.
    left = names - {ask}
    while True:
        done = {n for n in left if not any(to in left for to, _ in steps[n])}
        if not done:
            return not left
        left -= done


def recursion(p):
    """Every cycle of calls ends."""
    graph = Graph(p)
    for cycle in {frozenset(a[0] for a, *_ in part) for part in graph.cycles()}:
        require(into_itself(p, cycle, graph) or counted(p, cycle) or other_case(p, cycle) or asked_once(p, cycle, graph),
                'A recursion may not end: ' + ', '.join(sorted(cycle)))

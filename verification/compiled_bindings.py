#!/usr/bin/env python3
"""What the compiled product does with the functions the proofs are about.

The proofs cover leaf functions. Whether the product reaches its state only through them, and
hands them the fields they are specified on, used to be checked by looking for text in the
sources, which a comment or dead code satisfies. This reads the MIR of the same build the
mediation analysis uses: where a value comes from, who calls what, and what runs before what.
"""
from pathlib import Path
import re

from panics import panics
from recursion import recursion
from validation import require

ATOMIC = 'core::sync::atomic::Impl::'
SEQ = 'std::sync::atomic::Ordering::SeqCst'


def split(text, at=','):
    """Split at top-level commas: brackets and angle brackets nest."""
    parts, depth, start = [], 0, 0
    for i, c in enumerate(text):
        if c in '([{<':
            depth += 1
        elif c in ')]}' or (c == '>' and text[i - 1] != '-'):
            depth -= 1
        elif c == at and depth == 0:
            parts.append(text[start:i].strip())
            start = i + 1
    tail = text[start:].strip()
    return parts + [tail] if tail else parts


def closing(text, start):
    depth = 0
    for i in range(start, len(text)):
        depth += text[i] == '('
        depth -= text[i] == ')'
        if depth == 0:
            return i
    raise AssertionError('Unbalanced MIR place: ' + text)


class Body:
    """One compiled function: where each local comes from, and what its blocks dominate."""

    def __init__(self, name, body):
        self.name, self.body = name, body
        self.blocks = {b['block']: b for b in body['blocks'] if not b['cleanup']}
        self.defs = {}
        for block in self.blocks.values():
            for statement in block['statements']:
                found = re.match(r'_(\d+) = (.*)$', statement, re.S)
                if found:
                    self.defs.setdefault(int(found.group(1)), []).append(found.group(2))
            if block['kind'] == 'call':
                target = block['destination_value']
                if target['kind'] == 'place' and not target['projections']:
                    self.defs.setdefault(target['local'], []).append(block)
        self.dominators = self.dominance()

    def dominance(self):
        blocks = sorted(self.blocks)
        before = {b: set() for b in blocks}
        for b in blocks:
            for s in self.blocks[b]['successors']:
                if s in before:
                    before[s].add(b)
        dom = {b: set(blocks) for b in blocks}
        dom[0] = {0}
        changed = True
        while changed:
            changed = False
            for b in blocks[1:]:
                new = {b} | (set.intersection(*(dom[p] for p in before[b])) if before[b] else set())
                if new != dom[b]:
                    dom[b], changed = new, True
        return dom

    def callee(self, block):
        # A call through a pointer names no callee.
        name = block.get('canonical_callee') or ''
        return name if block.get('local_callee') or name.startswith('core::sync::atomic') else block.get('callee') or ''

    def call(self, block, seen=()):
        return self.callee(block) + '(' + ', '.join(self.operand(a['value'], seen) for a in block['arguments']) + ')'

    def local(self, index, seen):
        if 1 <= index <= self.body['argument_count']:
            return f'a{index}'
        if index in seen:
            return 'loop'
        seen = seen + (index,)
        found = sorted({self.call(d, seen) if isinstance(d, dict) else self.value(d, seen)
                        for d in self.defs.get(index, [])})
        return found[0] if len(found) == 1 else 'phi(' + ' | '.join(found) + ')' if found else f'_{index}'

    def place(self, text, seen):
        text = text.strip()
        if re.fullmatch(r'_\d+', text):
            return self.local(int(text[1:]), seen)
        require(text.startswith('('), 'Unread MIR place: ' + text)
        end = closing(text, 0)
        inner, rest = text[1:end], text[end + 1:]
        if inner.startswith('*'):
            term = '*' + self.place(inner[1:], seen)
        else:
            stop = closing(inner, 0) + 1 if inner.startswith('(') else re.match(r'_\d+', inner).end()
            base, tail = self.place(inner[:stop], seen), inner[stop:]
            field = re.match(r'\.(\d+): ', tail)
            term = base + '.' + field.group(1) if field else base + tail
        return term + rest

    def value(self, text, seen=()):
        text = text.strip().removeprefix('no_retag ')
        for prefix, mark in (('copy ', ''), ('move ', ''), ('&mut ', '&'), ('&raw const ', '&'), ('&', '&')):
            if text.startswith(prefix):
                return mark + self.place(text[len(prefix):], seen)
        if text.startswith('const '):
            return text[len('const '):]
        if text.startswith('(') and text.endswith(')') and closing(text, 0) == len(text) - 1 and len(
                split(text[1:-1])) > 1 and ': ' not in split(text[1:-1])[0]:
            return '(' + ', '.join(self.operand(part, seen) for part in split(text[1:-1])) + ')'

        whole = re.fullmatch(r'([\w:<>\', ]+?) \{ (.*) \}', text, re.S)
        if whole:
            fields = (f.split(': ', 1) for f in split(whole.group(2)))
            return whole.group(1) + '{' + ', '.join(f'{name}: {self.operand(v, seen)}' for name, v in fields) + '}'
        called = re.fullmatch(r'([\w:<>\', ]+)\((.*)\)', text, re.S)
        if called:
            return called.group(1) + '(' + ', '.join(self.operand(a, seen) for a in split(called.group(2))) + ')'
        return text

    def operand(self, text, seen=()):
        text = text.strip()
        return self.value(text, seen) if re.match(r'(copy|move|const|no_retag|&)', text) else self.place(
            text, seen) if re.fullmatch(r'_\d+', text) else self.value(text, seen)

    def calls(self, callee):
        return [b for b in self.blocks.values() if b['kind'] == 'call' and self.callee(b) == callee]

    def one(self, callee):
        found = self.calls(callee)
        require(len(found) == 1, f'{self.name} calls {callee} {len(found)} times, not once')
        return found[0]

    def before(self, first, second):
        """Every way to `second` has run `first`."""
        return first['block'] in self.dominators[second['block']] and first is not second

    def reaches(self, first, second):
        """Some way from `first` runs `second` afterwards."""
        seen, todo = set(), list(first['successors'])
        while todo:
            block = todo.pop()
            if block not in seen and block in self.blocks:
                seen.add(block)
                todo += self.blocks[block]['successors']
        return second['block'] in seen

    def returned(self):
        return self.local(0, ())


class Product:
    def __init__(self, crates):
        self.bodies = {d['crate'] + '::' + b['id']: Body(d['crate'] + '::' + b['id'], b)
                       for d in crates for b in d['bodies']}
        self.crates = crates
        self.types = {t['id']: t for d in crates for t in d['storage_schema']}
        self.owners = {}
        for name, body in self.bodies.items():
            self.owners.setdefault(body.body['canonical_id'], []).append(name)

    def body(self, name):
        require(name in self.bodies, 'No compiled body: ' + name)
        return self.bodies[name]

    def field(self, owner, name):
        """A field's index, and that nothing outside `owner`'s module can name it."""
        require(owner in self.types, 'No compiled type: ' + owner)
        fields = self.types[owner]['fields']
        index = [f['id'].rsplit('::', 1)[1] for f in fields].index(name)
        require(fields[index]['visibility'] == owner.rsplit('::', 1)[0],
                f'{owner}::{name} is visible outside its module')
        return index

    def callers(self, callee):
        """Each compiled body that calls `callee`, with how often."""
        found = {}
        for name, body in self.bodies.items():
            count = len(body.calls(callee))
            if count:
                found[name] = count
        return found

    def within(self, module):
        return {n: b for n, b in self.bodies.items() if n.startswith(module + '::')}


def session(p):
    """The published session changes only by the proved transitions, on its own fields, and a
    reader decides by the proved functions on one reading of those fields."""
    module = 'fairing::access::session_shared'
    rules = 'fairing::access::session_rules::'
    shared = module + '::Shared'
    revision, revoked, until, grants = (p.field(shared, n) for n in ('revision', 'revoked', 'until', 'grants'))
    base, temporary = (p.field(module + '::GrantCell', n) for n in ('base', 'temporary'))

    def load(place):
        return f'{ATOMIC}load(&{place}, {SEQ})'

    state = (f'access::session_rules::ControlState{{revision: {load(f"*a1.{revision}")}, '
             f'revoked: {load(f"*a1.{revoked}")}}}')
    revoke = f'{rules}transition({state}, access::session_rules::ControlEvent::Revoke)'
    prepared = f'{rules}prepare_publication({state}, a2, {load(f"*a1.{until}")}) as Some.0'
    pair = ('*std::iter::Iterator::next(&std::iter::IntoIterator::into_iter(std::iter::Iterator::zip('
            f'core::slice::<impl [T]>::iter(std::ops::Deref::deref(&*a1.0.{grants})), a1.2))) as Some.0')
    begin, write = (module + "::WritingPublication::<'a>::" + n for n in ('begin', 'write'))
    # Every atomic write in the module: the body that makes it, the field, and the value.
    expected = {
        shared + '::revoke': [(f'&*a1.{revoked}', revoke + '.1')],
        begin: [(f'&*a1.{revision}', prepared + '.0')],
        write: [(f'&*a1.0.{until}', 'a2'), (f'&{pair}.0.{base}', f'{pair}.1.0'),
                (f'&{pair}.0.{temporary}', f'{pair}.1.1')],
        module + "::WrittenPublication::<'_>::commit": [(f'&*a1.0.{revision}', 'a1.1')],
    }
    stores = {}
    for name, body in p.within(module).items():
        for block in sorted(body.blocks.values(), key=lambda b: b['block']):
            if block['kind'] != 'call' or not body.callee(block).startswith('core::sync::atomic'):
                continue
            values = [body.operand(a['value']) for a in block['arguments']]
            if body.callee(block) == ATOMIC + 'new':
                continue
            require(body.callee(block) in (ATOMIC + 'store', ATOMIC + 'load') and values[-1] == SEQ,
                    'A session field is reached another way: ' + name)
            if body.callee(block) == ATOMIC + 'store':
                stores.setdefault(name, []).append(tuple(values[:2]))
    require(stores == expected, 'Session fields are written otherwise: ' + str(
        {n: v for n, v in stores.items() if expected.get(n) != v} or sorted(set(expected) - set(stores))))
    # The revision a publication commits is the one the proved step handed out, and no other
    # body makes a publication up.
    require(f'commit_revision: {prepared}.1,' in p.body(begin).returned()
            and p.body(write).returned().endswith('commit_revision: a1.1}'),
            'The committed revision is not the prepared one')
    made = {name for name, body in p.bodies.items() for block in body.blocks.values()
            for statement in block['statements']
            if re.search(r'session_shared::Writ(ing|ten)Publication(::<[^>]*>)? \{', statement)}
    require(made == {begin, write}, 'A publication is made up in ' + str(sorted(made)))
    require(p.callers(rules + 'transition') == {shared + '::revoke': 1, rules + 'prepare_publication': 1}
            and p.callers(rules + 'prepare_publication') == {begin: 1},
            'The control transitions are called from elsewhere')
    # A reader: the revision, the grant, the deadline, the revocation, the revision again.
    allows = p.body(shared + '::allows')
    loads = sorted(allows.calls(ATOMIC + 'load'), key=lambda b: b['block'])
    cell = f'*core::slice::<impl [T]>::get(std::ops::Deref::deref(&*a1.{grants}), a2) as Some.0'
    places = [f'*a1.{revision}', f'{cell}.{base}', f'{cell}.{temporary}', f'*a1.{until}', f'*a1.{revoked}',
              f'*a1.{revision}']
    require([allows.call(b) for b in loads] == [load(place) for place in places]
            and all(allows.before(a, b) for a, b in zip(loads, loads[1:])),
            'A session read does not take its fields in the proved order')
    read = [load(place) for place in places]
    observe = allows.one(rules + 'observe')
    require(allows.call(observe) == f'{rules}observe({read[4]}, {read[0]}, {read[5]}, a3, {read[3]})'
            and allows.before(loads[-1], observe), 'A session read is judged on other values')
    decide = allows.one(rules + 'permission_allows')
    live = decide['arguments'][0]['value'].split('_')[1]
    require(allows.call(decide) == f'{rules}permission_allows(phi(false | true), a3, {read[1]}, {read[2]})'
            and allows.returned() == f'phi({allows.call(decide)} | false)',
            'A session permission is decided otherwise')
    # Live only past the proved observation, on its `Ok`, with the revision the caller expects.
    source = allows.defs[int(live)]
    require(len(source) == 1, 'The live reading has more than one source')
    held = int(re.fullmatch(r'copy _(\d+)', source[0]).group(1))
    yes = [b for b in allows.blocks.values() if f'_{held} = const true' in b['statements']]
    require(len(yes) == 1, 'A session read is live in more than one way')
    judged = allows.blocks[observe['successors'][0]]
    require(judged['kind'] == 'switch' and {'value': '0', 'target': yes[0]['block']} in judged['branches']
            and allows.value(judged['statements'][-1].split(' = ', 1)[1]) == f'discriminant({allows.call(observe)})',
            'A session read is live without the proved observation')
    gate = [b for b in allows.blocks.values() if b['kind'] == 'switch' and observe['block'] in b['successors']]
    require(len(gate) == 1 and allows.value(gate[0]['discriminant']) == f'Eq({read[0]}, a4)'
            and gate[0]['otherwise'] == observe['block'], 'A session read ignores the revision it was issued for')


def variants(p, enum):
    """An enum's variants by discriminant, from its compiled `Debug`."""
    body = p.body(f'fairing::<{enum} as std::fmt::Debug>::fmt')
    switch = body.blocks[0]
    require(switch['kind'] == 'switch' and switch['statements'] == ['_4 = discriminant((*_1))'],
            'Unread Debug of ' + enum)
    names = {}
    for branch in switch['branches']:
        named = re.fullmatch(r'_3 = const "(\w+)"', body.blocks[branch['target']]['statements'][0])
        names[named.group(1)] = branch['value']
    return names


def back(p):
    """Back classifies the shell's own fields, dispatches on that, and each verdict runs its one
    action: the proofs of `classify` and `dispatch` are about what the shell does."""
    shell = 'fairing::shell::Shell'
    at = {name: i for i, name in enumerate(f['id'].rsplit('::', 1)[1] for f in p.types[shell]['fields'])}
    body = p.body('fairing::shell::navigation::<impl shell::Shell>::back_in')
    route = 'fairing::shell::back_route::'
    # A feature that is off has a slot of its own, with the same readings.
    overlay, osk = (next(m for m in ('with_' + n, 'without_' + n)
                         if f'fairing::shell::slots::{m}::Impl::{f}' in p.owners)
                    for n, f in (('overlay', 'is_closed'), ('osk', 'is_shown')))
    state = ('shell::back_route::BackState{' + ', '.join((
        f'faulted: *a1.{at["faulted"]}',
        f'prompt: fairing::access::prompt::Impl::is_open(&*a1.{at["prompt"]})',
        f'lock: fairing::access::prompt::Impl::is_lock_screen(&*a1.{at["prompt"]})',
        f'info: fairing::desktop::render::Impl::info_open(&*a1.{at["desktop"]})',
        f'overlay: Not(fairing::shell::slots::{overlay}::Impl::is_closed(&*a1.{at["overlay"]}))',
        f'keyboard: fairing::shell::slots::{osk}::Impl::is_shown(&*a1.{at["osk"]})',
        f'overview: fairing::workspace::overview_flow::Impl::is_overview_open(&*a1.{at["workspace"]})',
        f'home: fairing::workspace::Impl::is_home(&*a1.{at["workspace"]})')) + '}')
    dispatch = body.one(route + 'dispatch')
    require(body.call(dispatch) == f'{route}dispatch({route}classify({state}))'
            and p.callers(route + 'classify') == {body.name: 1} and p.callers(route + 'dispatch') == {body.name: 1},
            'Back does not dispatch on the specified projection')
    # Nothing but the eight readings runs before the verdict.
    early = [body.callee(b) for b in body.blocks.values()
             if b['kind'] == 'call' and body.before(b, dispatch)]
    require(len(early) == 8, 'Back acts before it has a verdict: ' + str(early))
    switch = body.blocks[dispatch['successors'][0]]
    require(switch['kind'] == 'switch'
            and body.value(switch['statements'][-1].split(' = ', 1)[1]) == f'discriminant({body.call(dispatch)})',
            'Back does not branch on the verdict')
    arm = {b['value']: b['target'] for b in switch['branches']}

    def runs(start):
        seen, todo = set(), [start]
        while todo:
            block = todo.pop()
            if block not in seen and block in body.blocks:
                seen.add(block)
                todo += body.blocks[block]['successors']
        return sorted(body.callee(body.blocks[b]) for b in seen if body.blocks[b]['kind'] == 'call')

    one = {
        'Ignore': [],
        'CancelPrompt': ['fairing::shell::authentication::Impl::cancel_prompt'],
        'CloseInfo': ['fairing::desktop::render::Impl::close_info'],
        'CloseOverlay': [f'fairing::shell::slots::{overlay}::Impl::close'],
        'HideKeyboard': [f'fairing::shell::slots::{osk}::Impl::hide'],
        'CloseOverview': ['fairing::workspace::overview_flow::Impl::close_overview'],
    }
    names = variants(p, 'shell::back_route::BackTarget')
    require(set(names) == set(one) | {'Workspace'} and set(names.values()) == set(arm)
            and body.blocks[switch['otherwise']]['kind'] == 'unreachable', 'Back has another verdict')
    for name, calls in one.items():
        require(runs(arm[names[name]]) == calls, f'Back on {name} runs {runs(arm[names[name]])}')
    # Only the last verdict reaches a screen.
    screens = runs(arm[names['Workspace']])
    require(any(c.endswith('::with_parts') for c in screens), 'Back never reaches a screen')


def writes(p, owner, name):
    """Every compiled write of one private field: the body, the value, and each `&mut` of it."""
    index = p.field(owner, name)
    place = re.compile(r'\(\(\*_1\)\.%d: ' % index)
    stored, lent = {}, {}
    for where, body in p.bodies.items():
        if body.body['impl_owner'] != owner:
            continue
        for block in body.blocks.values():
            for statement in block['statements']:
                target, _, value = statement.partition(' = ')
                if place.match(target):
                    stored.setdefault(where, []).append(body.value(value))
                elif re.match(r'&mut \(\(\*_1\)\.%d: ' % index, value):
                    lent[where] = lent.get(where, 0) + 1
    return stored, lent


def challenge(p):
    """The pending request changes as the proved lifecycle says: a fresh identity when one is
    issued, none when it is dropped, and what the proved response step leaves on an answer."""
    here = 'fairing::shell::authentication::<impl shell::Shell>::'
    auth = 'fairing::access::auth::'
    pending = 'shell::authentication::PendingAuthorization'
    stored, lent = writes(p, 'fairing::shell::Shell', 'pending_auth')
    none = [f'std::option::Option::<{pending}>::None']
    issued = stored.pop(here + 'new_auth_request', None)
    require(stored == {name: none for name in (
        'fairing::shell::Shell::quarantine', here + 'cancel_prompt', here + 'end_session',
        here + 'set_authenticator_in')} and lent == {here + 'receive_auth_response': 1},
        'The pending request is written otherwise: ' + str(stored) + str(lent))
    require(issued is not None and len(issued) == 1 and re.fullmatch(
        r'std::option::Option::<T>::map\(' + re.escape(auth) + r'Impl::issue\(fairing::shell::Impl::session_time'
        r'\(&\*a1\)\), \{closure@[^}]*\} \{ target: move _2 \}\)', issued[0]),
        'A request is issued otherwise: ' + str(issued))
    require(p.body(here + 'new_auth_request::{closure#0}').returned() == pending + '{request: a2, target: a1.0}',
            'The pending request is not the issued one')
    # An identity is the old counter value of one checked increment, and nothing else makes one.
    issue = p.body(auth + 'AuthRequestId::issue')
    made = {name for name, body in p.bodies.items() for block in body.blocks.values()
            for statement in block['statements'] if 'access::auth::AuthRequestId(' in statement}
    p.field(auth + 'AuthRequestId', '0')
    counter = issue.blocks[0]
    require(made == {issue.name + '::{closure#1}'}
            and p.body(issue.name + '::{closure#1}').returned() == 'access::auth::AuthRequestId(a2, *a1.0)'
            and p.body(issue.name + '::{closure#0}').returned() == 'core::num::<impl usize>::checked_add(a2, 1_usize)'
            and counter['kind'] == 'call' and counter['callee'].endswith('::fetch_update')
            and re.fullmatch(r'std::option::Option::<T>::map\(std::result::Result::<T, E>::ok\(.*fetch_update.*\), '
                             r'\{closure@[^}]*\} \{ now: move _\d+ \}\)', issue.returned()),
            'A request identity is not a fresh count: ' + issue.returned())
    require(p.callers(auth + 'Impl::issue') == {here + 'new_auth_request': 1}, 'An identity is issued elsewhere')
    respond = p.body(auth + 'AuthRequestId::transition')
    require(respond.returned().startswith('fairing::access::rules::transition_response(') and respond.returned().endswith(
        ', a1.0, a3, a4)') and p.callers('fairing::access::rules::transition_response') == {respond.name: 1},
        'A response is not judged by the proved step')
    # An answer: the slot is emptied, the proved step decides, and only what it hands back returns.
    receive = p.body('fairing::shell::authentication::authorization::receive')
    answer = p.body(here + 'receive_auth_response')
    require(p.callers(receive.name) == {answer.name: 1} and answer.call(answer.one(receive.name)).startswith(
        f'{receive.name}(&*a1.{p.field("fairing::shell::Shell", "pending_auth")}, '), 'An answer reaches another slot')
    step = receive.one(auth + 'Impl::transition')
    decided = receive.call(step)
    require(decided.startswith(f'{auth}Impl::transition(a3.0, std::option::Option::<T>::map('
                               'std::option::Option::<T>::take(a1), ')
            and p.callers(auth + 'Impl::transition') == {receive.name: 1},
            'An answer is not decided by the proved step: ' + decided[:200])
    back_in = {block['block']: receive.value(s.split(' = ', 1)[1]) for block in receive.blocks.values()
               for s in block['statements'] if s.startswith('(*_1) = ')}
    require(len(back_in) == 2 and all(receive.before(step, receive.blocks[b]) and decided in value
                                      for b, value in back_in.items()),
            'An answer leaves something the proved step did not hand back')
    # Which write is which event of the lifecycle model (`challenge_step` in verus/access.py).
    #   Issue       new_auth_request, when the counter gives an identity
    #   Invalidate  new_auth_request when it does not, and the four writers of nothing above
    #   Answer      receive, with request = the identity in the answer, current and terminal as it computes them
    #   Other       every other body: none writes or borrows the slot (`writes` above)
    # Issue: `last_issued` grows. The counter is a static no other function can name, and the
    # identity is the value it held before one checked increment.
    require([item for crate in p.crates for item in crate['skipped_non_functions']
             if item.startswith('access::auth::') and ':Static' in item]
            == ['access::auth::AuthRequestId::issue::NEXT:Static { safety: Safe, mutability: Not, nested: false }']
            and len([s for b in issue.blocks.values() for s in b['statements'] if 'Atomic<usize>' in s]) == 1
            and not any('Atomic<usize>' in s for name, body in p.within('fairing::access::auth').items()
                        if name != issue.name for b in body.blocks.values() for s in b['statements']),
            'The identity counter can be reached outside the issuing function')
    # Answer: the model compares the first field of an identity, and so does the product.
    request = p.field('fairing::shell::authentication::PendingAuthorization', 'request')
    held = receive.call(receive.blocks[step['block'] - 1]) if receive.blocks[step['block'] - 1]['kind'] == 'call' else ''
    pairs = [n for n in p.bodies if n.startswith(receive.name + '::{closure#') and p.body(n).returned()
             == '(fairing::shell::authentication::Impl::request(&a2), a2)']
    require(p.body(respond.name + '::{closure#0}').returned() == '(a2.0.0, a2.1)'
            and respond.returned() == 'fairing::access::rules::transition_response(std::option::Option::<T>::map(a2, '
            + respond.returned().split('map(a2, ', 1)[1].split(')', 1)[0] + '), a1.0, a3, a4)'
            and p.body('fairing::shell::authentication::PendingAuthorization::request').returned() == f'*a1.{request}'
            and held.startswith('std::option::Option::<T>::map(std::option::Option::<T>::take(a1), ZeroSized: {closure@')
            and len(pairs) == 1 and decided.startswith(f'{auth}Impl::transition(a3.0, {held}, '),
            'An answer is judged on another identity')
    # Answer: `active` afterwards is what the step retains: the pending request on Ignored,
    # the same request on Waiting, nothing on Completed.
    chosen = receive.blocks[step['successors'][0]]
    arm = {}
    for branch in chosen.get('branches', []):
        block = receive.blocks[branch['target']]
        kind = re.match(r'_\d+ = move \(\(_\d+ as (\w+)\)\.0: ', block['statements'][0])
        if kind:
            arm[kind.group(1)] = block
    kept = {kind: {b: value for b, value in back_in.items() if b == block['block'] or receive.reaches(block, receive.blocks[b])}
            for kind, block in arm.items()}

    def past(start, write):
        """Whether the function can return from `start` without passing the block `write`."""
        seen, todo = set(), [start]
        while todo:
            at = todo.pop()
            if at in seen or at == write or at not in receive.blocks or receive.blocks[at]['cleanup']:
                continue
            seen.add(at)
            if receive.blocks[at]['kind'] == 'return':
                return True
            todo += receive.blocks[at]['successors']
        return False
    some = 'std::option::Option::<shell::authentication::PendingAuthorization>::Some('
    require(chosen['kind'] == 'switch' and set(arm) == {'Ignored', 'Waiting', 'Completed'}
            and list(kept['Ignored'].values()) == [decided + ' as Ignored.0']
            and list(kept['Waiting'].values()) == [some + decided + ' as Waiting.0)']
            and kept['Completed'] == {}
            and not any(past(arm[kind]['block'], next(iter(kept[kind]))) for kind in ('Ignored', 'Waiting')),
            'An answer does not leave what the proved step retains: ' + str({k: list(v.values()) for k, v in kept.items()})[:300])


def authority(p):
    """A token session answers by the proved rule, on a reading taken after the host's policy
    ran; a queued operation leaves its queue only through the live check; one controller ends
    its session when it goes."""
    access, rules = 'fairing::access::', 'fairing::access::session_rules::'
    at = {f['id'].rsplit('::', 1)[1]: i for i, f in enumerate(p.types[access + 'Access']['fields'])}
    for name in ('quarantined', 'token', 'token_now', 'policy'):
        p.field(access + 'Access', name)
    readers = (access + 'Access::allows', access + 'Access::allows_name',
               access + "credential_kernel::CredentialGuard::<'_>::allows")
    # The credential guard is compiled only with its feature.
    readers = tuple(name for name in readers if name in p.bodies)
    require(len(readers) >= 2 and p.callers(rules + 'authorize') == dict.fromkeys(readers, 1),
            'The session rule is called from elsewhere: ' + str(p.callers(rules + 'authorize')))
    for name in readers[:2]:
        body = p.body(name)
        decide = body.one(rules + 'authorize')
        gate = 'fairing::access::Impl::as_str(a2)' if name == readers[0] else 'a2'
        issued = f'{access}token_permission(std::option::Option::<T>::as_ref(&*a1.{at["token"]}), ' \
                 f'*a1.{at["token_now"]}, {gate})'
        policies = body.calls(access + 'AccessPolicy::allows')
        permission = body.defs[int(decide['arguments'][1]['value'].split('_')[1])]
        require(body.call(decide).startswith(f'{rules}authorize(*a1.{at["quarantined"]}, {issued}, phi(')
                and len(permission) == 1 and isinstance(permission[0], dict)
                and body.before(permission[0], decide)
                and not any(body.reaches(permission[0], policy) for policy in policies)
                and any(body.reaches(policy, permission[0]) for policy in policies),
                name + ' does not read the token again after the policy')
        # With a token session there is no other answer but refusal.
        sessions = body.blocks[2]
        require(body.blocks[0]['statements'] == [f'_3 = copy ((*_1).{at["quarantined"]}: bool)']
                and sessions['statements'] == [f'_4 = copy ((*_1).{at["token_sessions"]}: bool)']
                and sessions['kind'] == 'switch' and all(
                    body.before(body.blocks[sessions['otherwise']], body.blocks[b]) or b == sessions['otherwise']
                    for b in body.blocks if body.reaches(body.blocks[sessions['otherwise']], body.blocks[b])
                    and body.blocks[b]['kind'] != 'return')
                and not body.reaches(body.blocks[sessions['branches'][0]['target']], decide),
                name + ' has a way past the session rule')
    # A queued operation.
    queue = access + 'operation_admission::Queued::<T>::redeem'
    redeem, live = p.body(queue), p.body(queue + '::{closure#0}')
    made = {name for name, body in p.bodies.items() for block in body.blocks.values()
            for statement in block['statements'] if re.search(r'operation_admission::Admitted::<\w+> \{', statement)}
    p.field(access + 'operation_admission::Admitted', 'payload')
    out = redeem.returned()
    tokens = redeem.blocks[redeem.one(access + 'Impl::uses_session_tokens')['successors'][0]]
    checked = redeem.one('std::option::Option::<T>::is_some_and')
    require(made == {queue} and re.fullmatch(
        r'core::bool::<impl bool>::then_some\(phi\(std::option::Option::<T>::is_some_and\(std::option::Option::<T>::'
        r'as_ref\(&a1\.1\), \{closure@[^}]*\} \{ access: copy _2 \}\) \| true\), access::operation_admission::'
        r'Admitted::<T>\{payload: a1\.0, admission: a1\.1\}\)', out)
            and tokens['kind'] == 'switch' and redeem.reaches(redeem.blocks[tokens['otherwise']], checked)
            and not redeem.reaches(redeem.blocks[tokens['branches'][0]['target']], checked),
            'A queued operation leaves its queue otherwise: ' + out)
    # How many kinds of request there are goes by the features.
    require(set(p.callers(access + 'operation_admission::Impl::redeem')) == {
        'fairing::shell::navigation::<impl shell::Shell>::process_requests'},
        'A queued operation is released elsewhere')
    require(live.returned() == f'phi({access}Impl::still_allows_operation(a1.0, a2) | false)'
            and p.body(queue + '::{closure#0}::{closure#0}').returned() == f'{access}Impl::allows_name(a1.0, a2)'
            and live.blocks[1]['kind'] == 'switch' and live.blocks[live.blocks[1]['branches'][0]['target']][
                'statements'] == ['_0 = const false'],
            'A queued operation is not checked against the live session')
    # One controller, and its end.
    controller = 'access::session::SessionController'
    require(not any(f'<{controller} as std::clone::Clone>' in name for name in p.bodies)
            and p.callers(access + 'session_shared::Impl::revoke').get(
                f'fairing::<{controller} as std::ops::Drop>::drop') == 1, 'A controller does not end its session')
    issue = p.body(access + 'session::SessionController::issue')
    require(any(issue.callee(b).endswith('::fetch_update') and issue.call(b).endswith(
        f', {SEQ}, {SEQ}, access::session_rules::next_identity)') for b in issue.blocks.values()
        if b['kind'] == 'call'), 'A session identity is not the proved successor')
    require(p.callers(access + 'rules::grant_allowed') == {
        'fairing::shell::authentication::<impl shell::Shell>::apply_auth_completion': 1},
        'A legacy grant is judged elsewhere')


def latches(p):
    """Nothing is carried from one decision to the next: the proofs about one call of a pure
    function are about each decision the product makes."""
    # A frame defers ordinary input on this frame's readings, and that is the only writer.
    shell = 'fairing::shell::Shell'
    stored, lent = writes(p, shell, 'region_frame_deferred')
    reader = 'fairing::shell::render::<impl shell::Shell>::read_gestures'
    body = p.body(reader)
    decide = body.one('fairing::shell::input_route::defer_ordinary_ui')
    require(stored == {reader: [body.call(decide)]} and not lent
            and f'a1.{p.field(shell, "region_frame_deferred")}' not in body.call(decide)
            and p.callers('fairing::shell::input_route::defer_ordinary_ui') == {reader: 1},
            'Deferred input is carried between frames: ' + str(stored))
    # A protected call is admitted on the context of that call. An element holds no answer.
    dispatch, mediation = 'fairing::access::protected_dispatch::', 'fairing::access::mediation::'
    allows = p.body(mediation + "Admission::<'_>::allows")
    require(p.callers(dispatch + 'admitted') == {allows.name: 1} and allows.call(allows.one(dispatch + 'admitted')) ==
            f'{dispatch}admitted(fairing::screen::cx::Impl::token_mode(a2), '
            'phi(fairing::screen::cx::Impl::allows_gate(a2, *&*a1 as Gate.0) | false))',
            'A protected call is admitted on something other than its own context')
    invoke = p.body(mediation + 'invoke')
    require(p.callers(dispatch + 'invoke') == {invoke.name: 1} and invoke.call(invoke.one(dispatch + 'invoke')).startswith(
        f'{dispatch}invoke({mediation}Impl::allows(&a1, &*a2), '), 'A protected call runs on a kept admission')
    held = [f['type'] for f in p.types[mediation + 'Admission']['fields']]
    require(all(kind.startswith("&'a access::") for kind in held), 'An admission holds ' + str(held))


def cleared_prompt(p):
    """The joint-state proof stands `Open::clear` in as "nothing typed is left". The product's
    body empties every field of the prompt that holds what was typed, on its one path."""
    owner = 'fairing::access::prompt::Open'
    fields = [(f['id'].rsplit('::', 1)[1], f['type']) for f in p.types[owner]['fields']]
    typed = {i for i, (_, kind) in enumerate(fields) if kind in ('std::string::String', 'std::vec::Vec<u8>')}
    require({fields[i][0] for i in typed} == {'pin', 'pattern', 'user', 'secret', 'wedge'},
            'The prompt holds typed input in other fields: ' + str(sorted(fields[i][0] for i in typed)))
    clear, wedge = p.body(owner + '::clear'), p.body(owner + '::reset_wedge')
    emptied = set()
    for body in (clear, wedge):
        require(all(b['kind'] in ('call', 'return') for b in body.blocks.values()), body.name + ' has more than one path')
        for block in body.blocks.values():
            done = re.fullmatch(r'std::(string::String|vec::Vec::<T, A>|vec::Vec::<u8>)::clear\(&\*a1\.(\d+)\)',
                                body.call(block)) if block['kind'] == 'call' else None
            if done:
                emptied.add(int(done.group(2)))
    require(emptied == typed and clear.call(clear.one('fairing::access::prompt::Impl::reset_wedge')).endswith('(a1)'),
            'A cleared prompt keeps what was typed: ' + str(sorted(fields[i][0] for i in typed - emptied)))


def reached(p, start):
    """Every compiled body of the product that `start` can run: what it calls, and their closures."""
    seen, todo = set(), [start]
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.add(name)
        body = p.body(name)
        todo += [other for other in p.bodies if other.startswith(name + '::{closure')]
        for block in body.blocks.values():
            if block['kind'] == 'call':
                todo += p.owners.get(block['canonical_callee'], [])
    return seen


def touched(p, name, owner, fields):
    """Where a body writes, or lends for writing, one of `fields` of a value of type `owner`."""
    body = p.body(name)
    short = owner.removeprefix('fairing::')
    held = {str(local['local']) for local in body.body['locals']
            if local['type'] in (short, '&mut ' + short, '&' + short)}
    found = []
    for block in body.blocks.values():
        for statement in block['statements']:
            target, _, value = statement.partition(' = ')
            for text, lends in ((target, False), (value, True)):
                place = re.match(r'(&mut |&raw mut )?\(*\*?_(\d+)\)?\.(\d+): ', text)
                if place and place.group(2) in held and int(place.group(3)) in fields and (
                        not lends or place.group(1)):
                    whole = text.count('(') == text.count(')') and re.fullmatch(
                        r'(&mut |&raw mut )?\(\(?\*?_\d+\)?\.\d+: [^()]*(\([^()]*\))?[^()]*\)', text) is not None
                    found.append((block['block'], bool(lends), whole, statement))
    return found


def stubs(p):
    """The joint-state harness puts stubs in for these helpers and assumes each leaves the
    modelled state alone. Here that is checked of all each can run in the compiled product."""
    osk, workspace = 'fairing::osk::Osk', 'fairing::workspace::Workspace'
    if osk + '::release_press' in p.bodies:
        keyboard = {p.field(osk, name) for name in (
            'shown', 'manual', 'dismissed', 'lost_focus_at', 'press_held_while_dismissed',
            'press_while_dismissed', 'height', 'y')}
        for helper in ('release_press', 'flush_composer', 'invalidate_labels', 'revoke_edits', 'pointer_edges',
                       'height_for'):
            for name in reached(p, f'{osk}::{helper}'):
                wrote = touched(p, name, osk, keyboard)
                require(not wrote, f'A stubbed helper writes modelled state: {helper} in {name}: {wrote[:1]}')
        # The one thing the stub of `release_press` does: the key comes up, on every path.
        release = p.body(osk + '::release_press')
        up = release.one('fairing_widgets::motion::Animated::<T>::snap')
        require(release.call(up) == f'fairing_widgets::motion::Animated::<T>::snap(&*a1.{p.field(osk, "press")}, 0f32)'
                and all(up['block'] in release.dominators[b] for b, block in release.blocks.items()
                        if block['kind'] == 'return'), 'A released press does not let the key go')
    overview = p.field(workspace, 'overview')
    ends = {name for name in p.bodies if re.search(
        r'::(go_back|drop_overview|close_overview|finish_overview_return)$|workspace::overview::Overview::open$', name)}
    require(len(ends) == 5, 'The bodies that end an overview changed: ' + str(sorted(ends)))
    for helper in ('fairing::workspace::overview_flow::<impl workspace::Workspace>::close_card',
                   workspace + '::queue_focused', workspace + '::resume_focused'):
        can = reached(p, helper)
        require(not can & ends, f'A stubbed helper ends the overview: {helper}: {sorted(can & ends)}')
        for name in can:
            body = p.body(name)
            for block, lends, whole, statement in touched(p, name, workspace, {overview}):
                # Changing what is inside the overview is the business of the overview's own proofs.
                inside = not whole or lends and any(
                    b['kind'] == 'call' and b['callee'].endswith('::as_mut') and b['arguments'][0]['value'] ==
                    'move ' + statement.split(' = ')[0] for b in [body.blocks[block]])
                require(inside, f'A stubbed helper replaces the overview: {helper} in {name}: {statement}')


def auth_shell(p):
    """The bodies in kani_auth_shell.rs are the only ones that write the authentication state of
    the routed shell, and the rest of the product enters them only as operations proved there
    from every consistent shell."""
    template = (Path(__file__).resolve().parent / 'kani_auth_shell.rs').read_text()
    shell, prompt, access = 'fairing::shell::Shell', 'fairing::access::prompt::Prompt', 'fairing::access::Access'
    homes = {'crates/fairing/src/shell/authentication.rs': 'fairing::shell::authentication::',
             'crates/fairing/src/access/prompt.rs': 'fairing::access::prompt::',
             'crates/fairing/src/access/mod.rs': 'fairing::access::Access::'}
    marked = {(homes[path], name) for path, name in re.findall(
        r'/\*@ (\S+) :: .*?:: .*?fn (\w+)', template) if path in homes}
    proved = {name for name in p.bodies if any(
        name.startswith(home) and re.sub(r'(::\{closure#\d+\})+$', '', name).rsplit('::', 1)[1] == fn
        for home, fn in marked)}
    whole = 'fairing::shell::authentication::authorization::'
    proved |= {name for name in p.bodies if name.startswith(whole)}
    # A quarantined shell has no request and no token. The clock is set before the shell exists.
    # A drawn frame ends a lapsed lockout, the one statement of it that the proof takes.
    apart = {shell + '::quarantine': {'pending_auth'}, access + '::quarantine': {'token'},
             access + '::start_clock': {'session'}, prompt + '::ui_placed': {'open', 'locked_until'},
             'fairing::shell::render::<impl shell::Shell>::draw_chrome': {'prompt'},
             'fairing::shell::render::<impl shell::Shell>::draw_late': {'prompt'}}
    option = 'std::option::Option<%s>'
    fields = [(shell, 'pending_auth', option % 'shell::authentication::PendingAuthorization'),
              (shell, 'after_lock', option % '(access::Gate, std::option::Option<screen::LaunchAction>)'),
              (shell, 'prompt', 'access::prompt::Prompt'),
              (prompt, 'open', option % 'access::prompt::Open'),
              (prompt, 'request', option % 'access::auth::AuthRequestId'),
              (prompt, 'lockout', option % '(std::time::Instant, std::string::String)'),
              ('fairing::access::prompt::Open', 'purpose', 'access::prompt::Purpose'),
              ('fairing::access::prompt::Open', 'locked_until', option % 'std::time::Instant'),
              (access, 'session', 'access::Session'), (access, 'token', option % 'access::session::SessionToken'),
              (access, 'subject_change', option % 'access::Level'), (access, 'initial', 'access::Subject'),
              (access, 'unlock_mode', 'access::UnlockMode'), (access, 'token_sessions', 'bool')]
    seen = set()
    for owner, field, kind in fields:
        place = f'.{p.field(owner, field)}: {kind})'
        module = owner.rsplit('::', 1)[0] + '::'
        for name, body in p.bodies.items():
            # A type as common as these two is told by the module that alone can name the field.
            if kind in ('bool', option % 'std::time::Instant') and not (
                    name.startswith(module) and field in ('locked_until', 'token_sessions')
                    and (module.removeprefix('fairing::') + owner.rsplit('::', 1)[1])
                    in ' '.join(local['type'] for local in body.body['locals'])):
                continue
            for block in body.blocks.values():
                for statement in block['statements']:
                    target, _, value = statement.partition(' = ')
                    if place in target or re.match(r'&(raw )?mut ', value) and place in value:
                        seen.add((name, field))
                if place in block['terminator'].partition(' = ')[0] and block['kind'] == 'call':
                    seen.add((name, field))
    for name, field in sorted(seen):
        require(name in proved or field in apart.get(name, ()),
                f'The authentication of the shell is written outside its proofs: {field} in {name}')
    require({(name, field) for name, held in apart.items() for field in held} <= seen
            and {field for _, field, _ in fields} - {field for _, field in seen} == {'initial', 'unlock_mode', 'token_sessions'},
            'The proofs of the shell no longer meet its state: ' + str(sorted(seen)))
    # A shell starts consistent: nothing pending or waiting, no prompt, nobody signed in.
    nothing = {'pending_auth', 'after_lock', 'open', 'request', 'lockout', 'token', 'subject_change', 'elevation'}
    made = {}
    for name, body in p.bodies.items():
        for block in body.blocks.values():
            for statement in block['statements']:
                kind, _, rest = statement.partition(' = ')[2].partition(' {')
                if kind in ('shell::Shell', 'access::Access', 'access::prompt::Prompt', 'access::Session'):
                    for field, value in re.findall(r'(\w+): ((?:move|copy|const) [^,}]*)', rest):
                        if field in nothing:
                            made.setdefault(name, {})[field] = body.value(value.strip()).rsplit('::', 1)[1]
    copied = made.pop('fairing::<access::Session as std::clone::Clone>::clone', None)
    require(copied == {'elevation': 'clone(&*a1.3)'} and set().union(*made.values()) == nothing
            and set(made) == {'fairing::shell::builder::ShellBuilder::build', access + '::from_config',
                              'fairing::access::Session::new', 'fairing::<access::prompt::Prompt as std::default::Default>::default'}
            and all(value in ('None', 'default()') for held in made.values() for value in held.values()),
            'A shell does not start with nothing pending: ' + str(made))
    # What the rest of the product may enter, or name: the operations the proofs start.
    started = set(re.findall(r'\bshell\.(?:access\.|prompt\.)?(\w+)\(', template.split('/// The lock retires what', 1)[1]))
    writers = {name.removeprefix('fairing::'): name for name in proved if '{closure' not in name and any(
        local['local'] == 1 and local['type'].startswith('&mut ') for local in p.body(name).body['locals'])}
    named = re.compile('|'.join(re.escape(short) + r'(?!\w)' for short in sorted(writers, key=len, reverse=True)))
    inside, outside = {}, {}
    for name, body in p.bodies.items():
        if name in apart:
            continue
        for block in body.blocks.values():
            for text in (*block['statements'], block['terminator']):
                for short in named.findall(text):
                    (inside if name in proved else outside).setdefault(writers[short], set()).add(name)
    require(outside.get(access + '::install_authenticator') == {'fairing::shell::builder::ShellBuilder::build'},
            'An authenticator is installed elsewhere')
    # One that neither writes this state nor runs a body that does is nobody's concern.
    writing = {name for name, _ in seen}
    while more := {re.sub(r'(::\{closure#\d+\})+$', '', by) for name in writing for by in inside.get(name, ())} - writing:
        writing |= more
    outside = {name: callers for name, callers in outside.items() if name in writing}
    # Back takes away an unlock prompt only (`back`), and its proof starts from no other.
    require(outside.pop('fairing::shell::authentication::<impl shell::Shell>::cancel_prompt', None)
            == {'fairing::shell::navigation::<impl shell::Shell>::back_in'}, 'A prompt is put away elsewhere')
    for name, callers in sorted(outside.items()):
        require(name.rsplit('::', 1)[1] in started, f'{name} is entered with no proof of it, from {sorted(callers)}')


def workspace(p):
    """The product changes what is on show only by the calls that `workspace/reachable` makes: its
    searches start every operation, and what is not one of them is required to move nothing."""
    owner, home = 'fairing::workspace::Workspace', 'fairing::workspace::'
    state = {p.field(owner, name): name for name in (
        'view', 'tasks', 'panes', 'home', 'stack', 'closing_task', 'leaving_task', 'graveyard', 'clearing', 'clear_fade',
        'focus', 'split', 'overview', 'covered', 'lift', 'switch', 'quick', 'swap', 'next_id')}
    whole = lambda name: re.sub(r'(::\{closure#\d+\})+$', '', name)
    writing = {whole(name) for name in p.bodies if touched(p, name, owner, set(state))}
    require(len(writing) > 40 and all(name.startswith(home) for name in writing),
            'The workspace is written outside its module: ' + str(sorted(n for n in writing if not n.startswith(home))))
    # Called, or named: a function handed over as a value is entered by whoever calls the value.
    named = {name.removeprefix('fairing::'): name for name in p.bodies if name.startswith(home) and '{closure' not in name}
    words = re.compile('|'.join(re.escape(short) + r'(?!\w)' for short in sorted(named, key=len, reverse=True)))
    runs, enters = {}, {}
    for name, body in p.bodies.items():
        for block in body.blocks.values():
            called = p.owners.get(block.get('canonical_callee'), ()) if block['kind'] == 'call' else ()
            said = [named[short] for text in (*block['statements'], block['terminator']) for short in words.findall(text)]
            for other in (*called, *said):
                (runs if name.startswith(home) else enters).setdefault(whole(other), set()).add(whole(name))
    direct = set(writing)
    while more := {by for name in writing for by in runs.get(name, ())} - writing:
        writing |= more
    # What the searches start: the operations, and the calls that must leave every state alone.
    source = Path(__file__).resolve().parents[1] / 'crates/fairing/src/workspace/reachable'
    text = source.with_suffix('.rs').read_text()
    asked = text[text.index('fn bring_to_end('):text.index('fn at_rest(')] + text[
        text.index('fn launch('):text.index('fn asked(')]
    asked = {'tick'} | set(re.findall(r'\bws\.(\w+)\(', asked))
    steps = (source / 'consistent.rs').read_text()
    still = set(re.findall(r'\bws\.(\w+)\(', steps[steps.index('fn stays('):steps.index('    /// `op` asked of `before`')]))
    started = {name for name in writing if name.rsplit('::', 1)[1] in asked | still}

    def composed(name, seen=()):
        """Writes nothing itself, and runs no writer but operations the searches start."""
        inner = {other for other, by in runs.items() if other in writing and name in by}
        return name in started or name not in direct and name not in seen and bool(inner) and all(
            composed(other, seen + (name,)) for other in inner)

    # These lend an instance; `queue`, the one thing of it that is state here, is the module's alone.
    lends = {owner + '::active_task_mut', owner + '::instance_mut'}
    queue = 'fairing::workspace::instance::Instance::queue'
    require(queue in p.bodies and not enters.get(queue), 'A screen is told where it stands from outside: ' + str(enters.get(queue)))
    draws = 'fairing::workspace::render::<impl workspace::Workspace>::ui'
    for name in sorted(name for name in writing if enters.get(name)):
        require(name in lends or name == draws or composed(name),
                f'{name} is entered with no search of it, from {sorted(enters[name])}')
    # Drawing, short of the operations it hands on, finds its way to what it draws and tells it a
    # size, a place or a finger: it stores nothing of the state and calls nothing that could.
    finds = {'first_mut', 'get_mut', 'iter_mut', 'last_mut', 'top_mut', 'deref_mut', 'as_mut', 'as_deref_mut', 'next', 'nth', 'find',
             'position', 'and_then', 'is_some_and', 'map', 'or',
             # Of a screen, the split and the cards; the last two are the joint-state proofs'.
             'ui', 'set_layer_slot', 'keep_size', 'next_closure_event', 'note_back', 'drag', 'even', 'release', 'end_drag'}
    held = re.compile(r'&mut .*workspace::(task::Task|Pane|transition::\w+|instance::Instance|swap::Swap|split::Split|'
                      r'overview::Overview|gesture_nav::\w+)(?!\w)')
    seen, todo = set(), [draws]
    while todo:
        name = todo.pop()
        if name in seen or name in started:
            continue
        seen.add(name)
        # Its own helpers are read too; a method of what it draws is one of those above or refused.
        inner = {other for other, by in runs.items() if name in by and other.startswith(home) and not any(
            local['local'] == 1 and local['type'].startswith('&mut workspace::')
            and not local['type'].endswith('::Workspace') for local in p.body(other).body['locals'])}
        todo += inner
        for part in (part for part in p.bodies if whole(part) == name):
            body = p.body(part)
            require(all(lent for _, lent, _, _ in touched(p, part, owner, set(state))), 'Drawing changes what is on show: ' + part)
            types = {str(local['local']): local['type'] for local in body.body['locals']}
            for block in body.blocks.values():
                stored = [place for place in (re.match(r'\(+\*_(\d+)\)', statement) for statement in block['statements'])
                          if place and held.match(types[place.group(1)])]
                given = [types[local] for value in block.get('arguments', ()) if block['kind'] == 'call'
                         for local in re.findall(r'^(?:move|copy) _(\d+)$', value['value'])]
                callee = body.callee(block).rsplit('::', 1)[-1] if block['kind'] == 'call' else ''
                require(not stored and (callee in finds or inner & set(map(whole, p.owners.get(block.get('canonical_callee'), ())))
                                        or not any(held.search(kind) for kind in given)),
                        f'Drawing changes what is on show: {part}, {callee or stored}')
    require(len(seen) > 5 and any(name.endswith('::draw_panes') for name in seen), 'Drawing is not read')


def writer(p):
    """The premises of the writer machine (verus/session.py): one writer, which runs begin,
    the payload stores and commit in that order, on a session no other controller holds."""
    shared, session = 'fairing::access::session_shared::', 'fairing::access::session::'
    held = '&mut access::session::SessionController'
    publish = p.body(shared + 'Shared::publish')
    # Every function that stores is entered with the controller held exclusively.
    entries = {**p.callers(shared + 'Impl::publish'), **p.callers(shared + 'Impl::revoke')}
    begin = shared + "WritingPublication::<'a>::begin"
    require(set(entries) == {session + 'SessionController::replace_grants', session + 'SessionController::revoke',
                             'fairing::<access::session::SessionController as std::ops::Drop>::drop', begin}
            and all(p.body(name).body['locals'][1]['type'] == held for name in entries if name != begin)
            and all(p.callers(shared + 'Impl::' + stage) == {publish.name: 1} for stage in ('begin', 'write', 'commit')),
            'The session is stored to without the controller held exclusively: ' + str(sorted(entries)))
    # One publication: begin, then the payload, then commit, and nothing after a refusal.
    first, second, third = (publish.one(shared + 'Impl::' + stage) for stage in ('begin', 'write', 'commit'))
    began = publish.blocks[first['successors'][0]]
    opened = f'{shared}Impl::begin(a1, a2, a4) as Some.0'
    refused = publish.blocks[began['branches'][1]['target']] if began['kind'] == 'switch' else None
    require(refused is not None and publish.blocks[began['branches'][0]['target']] is second
            and publish.call(second) == f'{shared}Impl::write({opened}, a3)'
            and publish.call(third) == f'{shared}Impl::commit({shared}Impl::write({opened}, a3))'
            and second['successors'][0] == third['block']
            and refused['statements'] == ['_0 = const false'] and not publish.reaches(refused, second)
            and not publish.reaches(refused, third), 'A publication does not run begin, write and commit in that order')
    # No two controllers hold one session: the controller is made in one place, around a session made there.
    issue = p.body(session + 'SessionController::issue')
    text = [s for b in issue.blocks.values() for s in b['statements']]
    made = {kind: [(name, s) for name, body in p.bodies.items() for b in body.blocks.values() for s in b['statements']
                   if re.match(rf'_\d+ = access::{kind} \{{', s)]
            for kind in ('session::SessionController', 'session::SessionInner', 'session_shared::Shared')}
    fresh = issue.one('std::sync::Arc::<T>::new')
    cell = issue.one(shared + 'Impl::new')['destination_value']['local']
    copy = [b for b in issue.calls('std::clone::Clone::clone')
            if f"inner: move _{b['destination_value']['local']}," in made['session::SessionController'][0][1]]
    require([name for name, _ in made['session::SessionController']] == [issue.name]
            and [name for name, _ in made['session::SessionInner']] == [issue.name]
            and [name for name, _ in made['session_shared::Shared']] == [shared + 'Shared::new']
            and p.callers(shared + 'Impl::new') == {issue.name: 1}
            and made['session::SessionInner'][0][1].endswith(f'shared: move _{cell} }}')
            and fresh['arguments'][0]['value'] == 'move _' + made['session::SessionInner'][0][1].split(' = ')[0][1:]
            and len(copy) == 1 and f"{copy[0]['arguments'][0]['value'].split()[-1]} = &_{fresh['destination_value']['local']}" in text
            and writes(p, session + 'SessionController', 'inner') == ({}, {}),
            'A controller can hold a session another controller holds')


def closure(p, kind, seen=None):
    """Every product type a value of this type can hold, with the types of its fields."""
    seen = {} if seen is None else seen
    short = {name.split('::', 1)[1]: name for name in p.types}
    for owner in {short.get(word) for word in re.findall(r'[A-Za-z_][\w:]*', kind)} - {None}:
        if owner not in seen and owner.startswith(('fairing::', 'fairing_widgets::')):
            seen[owner] = [field['type'] for field in p.types[owner]['fields']]
            for held in seen[owner]:
                closure(p, held, seen)
    return seen


def drained(body, source, sync, got):
    """The switch on a received item, reached only from the session read that follows `source`."""
    received = body.blocks[body.one(source)['successors'][0]]
    read = body.blocks[next(b['target'] for b in received['branches'] if b['value'] == got)]
    if read['kind'] != 'call' or body.callee(read) != sync or body.call(read) != sync + '(a1, a2)':
        return None
    arms = body.blocks[read['successors'][0]]
    before = [b['block'] for b in body.blocks.values() if arms['block'] in b['successors']]
    return arms if arms['kind'] == 'switch' and len(arms['branches']) > 1 and before == [read['block']] else None


def deferred(p):
    """Work that waits: where it is held, that it holds neither an executable nor a verdict,
    and that each drain reads the session before it looks at an item. Stamped work is
    released only by redeeming it (challenge and registration check that); the rest is
    handed to the operation that decides, and to nothing else."""
    shell, nav = 'fairing::shell::', 'fairing::shell::navigation::<impl shell::Shell>::'
    request, command = 'screen::cx::CxRequest', 'shell::handle::Command'
    admission = 'access::operation_admission::'
    held = {}
    for owner, kind in p.types.items():
        if owner.startswith(('fairing::', 'fairing_widgets::')):
            for field in kind['fields']:
                for work in (request, command, admission + 'Queued', admission + 'OperationAdmission',
                             admission + 'Admitted'):
                    if work in field['type']:
                        held.setdefault(work.rsplit('::', 1)[1], set()).add(field['id'].removeprefix('fairing::'))
    queued = {f for f in held.get('Queued', ()) if not f.startswith(request + '::')}
    stamps = held.get('OperationAdmission', set()) - {'access::credential_kernel::CredentialGuard::admission'}
    require(held.get('CxRequest') == {'screen::cx::Cx::requests', 'screen::cx::CxParts::requests', 'shell::Shell::requests'}
            and held.get('Command') == {'shell::Shell::rx', 'shell::handle::ShellHandle::tx'}
            and not queued and 'Admitted' not in held
            and stamps == {admission + 'Admitted::admission', admission + 'Queued::admission',
                           'shell::setting_write::Source::User::admission'},
            'Waiting work is held somewhere unreviewed: ' + str(sorted(set().union(*held.values()))))
    bad = sorted((owner, kind) for work in (request, command) for owner, kinds in closure(p, work).items()
                 for kind in kinds if re.search(r'dyn |fn\(|Callback|Admitted|Approved|Authorized|Protected', kind))
    require(not bad, 'Waiting work can hold an executable or a verdict: ' + str(bad[:3]))
    sync = shell + 'authentication::Impl::sync_session'
    requests, commands = p.body(nav + 'process_requests'), p.body(nav + 'drain_commands')
    taken = {(name, body.callee(block)) for name, body in p.bodies.items() for block in body.blocks.values()
             if block['kind'] == 'call' and any('Vec<screen::cx::CxRequest>' in a['type'] for a in block['arguments'])
             and not body.callee(block).endswith(('::push', '::is_empty'))}
    require(taken == {(requests.name, 'std::mem::take'), (requests.name, 'std::iter::IntoIterator::into_iter')}
            and set(p.callers('fairing::inbox::bounded::Impl::try_recv')) == {
                commands.name, 'fairing::inbox::bounded::BoundedInbox::<T>::drain_up_to::{closure#0}',
                'fairing::inbox::configured::ConfiguredInbox::<T>::try_recv'},
            'Waiting work is taken out somewhere else: ' + str(sorted(taken)))
    require(drained(requests, 'std::iter::Iterator::next', sync, '1') is not None,
            'A request is looked at before the session is read')
    require(drained(commands, 'fairing::inbox::bounded::Impl::try_recv', sync, '0') is not None,
            'A command is looked at before the session is read')

    def hands(body):
        return {body.callee(b).removeprefix('fairing::') for b in body.blocks.values()
                if b['kind'] == 'call' and not b.get('cleanup') and body.callee(b).startswith('fairing')}
    flow = 'workspace::split_flow::Impl::'
    core = {admission + 'Impl::into_parts', admission + 'Impl::redeem', 'shell::Impl::knock',
            'shell::authentication::Impl::sync_session', 'shell::navigation::Impl::close_instance',
            'shell::navigation::Impl::launch_in', 'shell::settings_dispatch::Impl::set_setting_from_callback',
            'workspace::Impl::instance_mut', 'workspace::instance::Impl::set_chrome'} | {
        flow + name for name in ('focus_pane_of', 'focused_pane', 'hold_back_gesture', 'pane_holding',
                                 'resume_back_gesture', 'return_focus')}
    settings = {'access::Impl::apply_admin', 'access::Impl::mark_credentials_dirty', 'screen::registry::Impl::screen'}
    require(core <= hands(requests) <= core | settings,
            'A request is handed to an operation outside the reviewed set: ' + str(sorted(hands(requests) - core - settings)))
    rail = 'shell::rail_alarm::Impl::'
    operations = {'access::Impl::set_subject_at', 'desktop::page_state::Impl::set_badge', 'inbox::bounded::Impl::stats',
                  'inbox::bounded::Impl::try_recv', 'notify::toast::Impl::push', 'shell::Impl::dismiss_notification',
                  'shell::Impl::notify', 'shell::Impl::set_motion', 'shell::authentication::Impl::end_session',
                  'shell::authentication::Impl::observe_subject_change', 'shell::authentication::Impl::request_unlock',
                  'shell::authentication::Impl::sync_session', 'shell::navigation::Impl::back_in',
                  'shell::navigation::Impl::close_instance', 'shell::navigation::Impl::home',
                  'shell::navigation::Impl::launch_in', 'shell::render::Impl::toggle_overlay',
                  'shell::settings_dispatch::Impl::set_setting'} | {
        rail + name for name in ('acknowledge_alarm_in', 'rail_set_badge', 'set_machine_status', 'raise_alarm')}
    require(hands(commands) == operations,
            'A command is handed to an operation outside the reviewed set: ' + str(sorted(hands(commands) ^ operations)))
    # What follows a lock: stored by the request for it, dropped wherever a session or a prompt
    # ends, and taken once, by the body that then asks the access rule and launches or asks again.
    auth = shell + 'authentication::<impl shell::Shell>::'
    stored, lent = writes(p, shell + 'Shell', 'after_lock')
    kept = {name for name, values in stored.items() if any(not value.endswith('::None') for value in values)}
    after = p.body(auth + 'ask_after_lock')
    slot = f"std::option::Option::<T>::take(&*a1.{p.field(shell + 'Shell', 'after_lock')})"
    asked = [after.call(b) for b in sorted(after.blocks.values(), key=lambda b: b['block'])
             if b['kind'] == 'call' and not b.get('cleanup') and after.callee(b).startswith('fairing')]
    place = re.compile(r'\(\(\*_1\)\.%d: ' % p.field(shell + 'Shell', 'after_lock'))

    def dropped_first(name, callee):
        # No way from the entry to that call goes round every block that drops it.
        body = p.body(auth + name)
        drops = {b['block'] for b in body.blocks.values() if any(place.match(s) for s in b['statements'])}
        seen, todo = set(), [0]
        while todo:
            at = todo.pop()
            if at in seen or at in drops or at not in body.blocks:
                continue
            seen.add(at)
            todo.extend(body.blocks[at]['successors'])
        return bool(drops) and not any(b['block'] in seen for b in body.calls(callee))
    require(kept == {auth + 'request_unlock'} and lent == {after.name: 1}
            and dropped_first('end_session', 'fairing::access::Impl::reset')
            and {auth + name for name in ('lock_now', 'show_lock', 'cancel_authorization_for_decl')} <= set(stored)
            and asked[:2] == [f'fairing::access::Impl::allows(&*a1.{p.field(shell + "Shell", "access")}, &{slot} as Some.0.0)',
                              f'fairing::shell::navigation::Impl::launch_in(a1, {slot} as Some.0.1 as Some.0, a2)']
            and len(asked) == 3 and asked[2].startswith(f'fairing::shell::authentication::Impl::request_unlock(a1, {slot} as Some.0.0, '),
            'What follows a lock is kept past the session or run without the access rule')


def lockout(p):
    """The built-in table keeps its attempt count by the steps of the proved machine
    (verus/access.py): a locked table answers before it compares anything, a wrong
    attempt counts by the proved rule and locks at the limit with the count emptied, a
    right one of the highest level sets the count aside, and a refused grant puts it back and counts."""
    table, rules = 'fairing::access::auth::PinTable', 'fairing::access::rules::'
    failures, cleared, until, limit, lock = (p.field(table, name) for name in (
        'failures', 'cleared', 'locked_until', 'attempt_limit', 'lock'))
    check, fail = p.body(table + '::check'), p.body(table + '::fail')
    refused = p.body('fairing::<access::auth::PinTable as access::auth::Authenticator>::refused')
    never = 'std::option::Option::<std::time::Instant>::None'
    length = f'std::option::Option::<T>::unwrap_or(*a1.{lock}, access::auth::DEFAULT_LOCK)'
    ends = f'std::option::Option::<std::time::Instant>::Some(std::option::Option::<T>::unwrap_or(std::time::Instant::checked_add(&a2, {length}), a2))'
    taken = f'core::num::<impl u32>::saturating_add(*a1.{failures}, std::mem::take(&*a1.{cleared}))'
    require(writes(p, table, 'failures') == ({refused.name: [taken], fail.name: [f'{rules}next_failure(*a1.{failures})', '0_u32']},
                                             {check.name: 1})
            and writes(p, table, 'cleared') == ({check.name: ['0_u32', f'std::mem::take(&*a1.{failures})']}, {refused.name: 1})
            and writes(p, table, 'locked_until') == ({check.name: [never], fail.name: [ends]}, {})
            and set(p.callers('fairing::access::auth::Impl::fail')) == {check.name, refused.name},
            'The attempt count is not kept as proved')
    # A wrong attempt: count, ask the limit rule about the new count, and only at the limit lock and empty.
    counted, asked = fail.one(rules + 'next_failure'), fail.one(rules + 'lockout_reached')
    decided = fail.blocks[asked['successors'][0]]
    locks = [b for b in fail.blocks.values() if any(re.match(r'\(\(\*_1\)\.(%d|%d): ' % (until, failures), s) and b is not asked
                                                    for s in b['statements'])]
    require(counted['block'] == 0 and counted['successors'] == [asked['block']]
            and fail.call(asked) == f'{rules}lockout_reached(*a1.{failures}, *a1.{limit})'
            and decided['kind'] == 'switch' and [b['value'] for b in decided['branches']] == ['0']
            and len(locks) == 1 and fail.reaches(fail.blocks[decided['otherwise']], locks[0])
            and not fail.reaches(fail.blocks[decided['branches'][0]['target']], locks[0]),
            'The attempt count is not kept as proved')
    # A check: the set-aside count is dropped first, and a table still locked answers at once.
    first = check.blocks[0]
    compares = check.calls('std::iter::Iterator::fold')
    misses, sets = check.one('fairing::access::auth::Impl::fail'), check.one('std::mem::take')
    early = check.one('std::cmp::PartialOrd::lt')
    waits = check.blocks[early['successors'][0]]
    require(first['statements'][0] == f'((*_1).{cleared}: u32) = const 0_u32' and first['kind'] == 'switch'
            and check.blocks[next(b['target'] for b in first['branches'] if b['value'] == '1')] is early
            and check.call(early) == f'std::cmp::PartialOrd::lt(&a3, &*a1.{until} as Some.0)'
            and waits['kind'] == 'switch' and [b['value'] for b in waits['branches']] == ['0']
            and len(compares) == 2
            and not any(check.reaches(check.blocks[waits['otherwise']], b) for b in (*compares, misses, sets)),
            'A locked table can still compare a credential')
    # A right credential: the count is set aside only where the level granted is the highest
    # the table holds, and that level is the one in the subject it answers with.
    top = p.body(table + '::highest')
    pins, patterns = p.field(table, 'pins'), p.field(table, 'patterns')
    levels = 'std::iter::Iterator::map(core::slice::<impl [T]>::iter(std::ops::Deref::deref(&*a1.%d)), ZeroSized: {closure@'
    same, subject = check.calls('std::cmp::PartialEq::eq'), [
        m for b in check.blocks.values() for s in b['statements']
        for m in re.findall(r'= access::Subject \{ id: move _\d+, level: copy (_\d+), attrs: move _\d+ \}', s)]
    require(len(same) == 1, 'A credential below the highest level empties the attempt count')
    asked = same[0]
    chosen = check.blocks[asked['successors'][0]]
    require(re.fullmatch(re.escape('std::iter::Iterator::max(std::iter::Iterator::chain(' + levels % pins) + r'[^}]*\}\), '
                         + re.escape(levels % patterns) + r'[^}]*\}\)\)\)', top.returned())
            and all(p.body(f'{top.name}::{{closure#{n}}}').returned() == '*&*a2.0' for n in (0, 1))
            and len(subject) == 1 and check.call(asked) == (
                'std::cmp::PartialEq::eq(&fairing::access::auth::Impl::highest(&*a1), '
                f'&std::option::Option::<access::Level>::Some({check.value("copy " + subject[0])}))')
            and chosen['kind'] == 'switch' and [b['value'] for b in chosen['branches']] == ['0']
            and chosen['otherwise'] == sets['block']
            and not check.reaches(check.blocks[chosen['branches'][0]['target']], sets),
            'A credential below the highest level empties the attempt count')
    require(check.call(misses).startswith('fairing::access::auth::Impl::fail(a1, a3, ')
            and refused.call(refused.one('fairing::access::auth::Impl::fail')) == 'fairing::access::auth::Impl::fail(a1, a2, "")'
            and refused.before(refused.one('core::num::<impl u32>::saturating_add'), refused.one('fairing::access::auth::Impl::fail')),
            'The attempt count is not kept as proved')


def cycles(body, nodes):
    """The strongly connected parts of `nodes` that can go round."""
    order, low, stack, held, found = {}, {}, [], set(), []
    for root in nodes:
        if root in order:
            continue
        work = [(root, iter(body.blocks[root]['successors']))]
        order[root] = low[root] = len(order)
        stack.append(root)
        held.add(root)
        while work:
            at, following = work[-1]
            for to in following:
                if to not in nodes:
                    continue
                if to not in order:
                    order[to] = low[to] = len(order)
                    stack.append(to)
                    held.add(to)
                    work.append((to, iter(body.blocks[to]['successors'])))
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
                    if len(part) > 1 or at in body.blocks[at]['successors']:
                        found.append(part)
    return found


# Iterators of the standard library that end when what they were made from does.
FINITE = re.compile(r'&mut (std::(ops::Range(Inclusive)?|slice::(Iter|IterMut|Chunks|Windows)|array::IntoIter|'
                    r'vec::(IntoIter|Drain)|str::(Bytes|Lines)|collections::(btree_map::(Iter|IntoIter)|hash_map::ValuesMut)|'
                    r'iter::(Enumerate|Zip|FlatMap|Chain|Map|Copied|Take|Rev|Filter|Skip|Flatten|FilterMap)))<')
ENDLESS = re.compile(r'RangeFrom|Repeat|Cycle|Successors|FromFn')
# Loops over an iterator the caller hands over: they end when the caller's iterator does.
HANDED = {'fairing::access::prompt::choice_row_need',
          'fairing::shell::settings_dispatch::<impl shell::Shell>::restore_settings'}
# What each remaining loop uses up on every way round: a parent of a borrowed path, an item of
# its own list, a lower tier, a counter, or another thread's success.
SPENT = {
    'fairing::access::mediation::AuthorityPath::<\'a>::allows_access': 'parent',
    'fairing::access::operation_admission::OperationAdmission::new': 'parent',
    'fairing_widgets::kernel::admits': 'parent',
    'fairing::brand::abyss::Abyss::bake': 'fairing::brand::abyss::demote',
    'fairing::inbox::bounded::BoundedSender::<T>::reserve': '::compare_exchange',
    'fairing_widgets::memory::FixedPool::<T, N>::new': '::compare_exchange',
    'fairing::notify::toast::ToastQueue::try_push': '::reclaim_oldest',
    'fairing::notify::toast::ToastQueue::try_push_text': '::reclaim_oldest',
    'fairing::workspace::instance::Instance::flush_lifecycle': '::pop_front',
    'fairing::workspace::lifecycle::<impl workspace::Workspace>::bury_task': '::pop',
    'fairing::workspace::lifecycle::<impl workspace::Workspace>::close_matching': '::pop',
    'fairing_widgets::icons::painter::IconCache::try_get': '::remove',
    'fairing_widgets::memory::display::prepared_warning': 'count',
}


def spends(p, body, block, part):
    """Whether going through `block` uses up something no way round `part` puts back."""
    name = body.callee(block) if block['kind'] == 'call' else ''
    if re.search(r'::(next|next_back)$', name):
        given = block['arguments'][0]
        kind = given['type']
        bare = re.sub(r"(std::iter::Zip<)std::ops::RangeFrom<\w+>, ", r'\1', kind)
        handed = body.name in HANDED and re.match(r'&mut (<?impl (Into)?Iterator<)', kind)
        if not handed and (not FINITE.match(kind) or ENDLESS.search(bare)):
            return False
        # The iterator itself is made outside the loop: one made anew each time never ends.
        source, seen = given['value'].split()[-1], set()
        while source not in seen:
            seen.add(source)
            made = [s.partition(' = ')[2] for b in body.blocks.values() for s in b['statements']
                    if s.startswith(source + ' = ')]
            if len(made) != 1:
                return False
            through = re.fullmatch(r'(?:&mut |copy |move )\(?\*?(_\d+)\)?', made[0])
            if not through:
                return False
            source = through.group(1)
            if re.fullmatch(r'&mut _\d+', made[0]):
                break
        return not any(s.startswith(source + ' = ') for n in part for s in body.blocks[n]['statements']) and not any(
            body.blocks[n]['kind'] == 'call' and body.blocks[n]['destination_value'].get('local') == int(source[1:])
            for n in part)
    if name.endswith('MapAccess::next_key'):
        return True
    way = SPENT.get(body.name)
    if way == 'parent':
        # The cursor takes the parent of the very ancestor it held, and nothing else.
        text = '\n'.join(block['statements'])
        step = re.search(r'^(_\d+) = copy \(\(\*(_\d+)\)\.\d+: std::option::Option<&[^\n]*\n(_\d+) = move \1$', text, re.M)
        within = [s for n in part for s in body.blocks[n]['statements']]
        return bool(step) and sum(s.startswith(step.group(3) + ' = ') for s in within) == 1 and [
            s for s in within if s.startswith(step.group(2) + ' = copy ((%s as Some).0: ' % step.group(3))] == [
            s for b in body.blocks.values() for s in b['statements'] if s.startswith(step.group(2) + ' = ')]
    if way == 'count':
        for s in block['statements']:
            up = re.fullmatch(r'_\d+ = (?:Add|Sub)(?:WithOverflow)?\(copy (_\d+), const 1_usize\)', s)
            if up and sum(t.startswith(up.group(1) + ' = ') for n in part for t in body.blocks[n]['statements']) <= 1:
                return True
        return False
    if way in ('::pop', '::pop_front', '::remove') and name.endswith(way):
        # Taken from a list nothing on the way round puts back into.
        taken = body.value(block['arguments'][0]['value'])
        return not any(
            body.blocks[n]['kind'] == 'call' and re.search(r'::(push|push_back|push_front|insert|append|extend)$', body.callee(body.blocks[n]))
            and body.value(body.blocks[n]['arguments'][0]['value']) == taken for n in part)
    return bool(way) and name.endswith(way)


def goes_round(p, body, part):
    """Whether some way round `part` spends nothing, however its inner loops end."""
    spent = {n for n in part if spends(p, body, body.blocks[n], part)}
    return not spent or any(goes_round(p, body, inner) for inner in cycles(body, part - spent))


def avoids(body, start, stops):
    """Whether a normal way from `start` to the return misses every block in `stops`."""
    seen, todo = set(), [start]
    while todo:
        at = todo.pop()
        block = body.blocks.get(at)
        if at in seen or at in stops or block is None or block.get('cleanup'):
            continue
        seen.add(at)
        if block['kind'] == 'return':
            return True
        todo += block['successors']
    return False


def progress(p):
    """Every loop of the product uses something up each time round, and every update and every
    frame goes through all of its stages, whatever each stage finds."""
    looping = set()
    for name, body in p.bodies.items():
        for part in cycles(body, {n for n, b in body.blocks.items() if not b.get('cleanup')}):
            looping.add(name)
            require(not goes_round(p, body, part), 'A loop can go round without using anything up: ' + name)
    gone = sorted((set(SPENT) | HANDED) & set(p.bodies) - looping)
    require(not gone, 'A reviewed loop is gone: ' + ', '.join(gone))
    shell = 'fairing::shell::'
    auth, nav, back, draw = (shell + part + '::Impl::' for part in ('authentication', 'navigation', 'background', 'render'))
    frame = p.body(shell + 'render::<impl shell::Shell>::frame_inner')
    ready, state = frame.one(draw + 'fonts_ready'), frame.one(back + 'frame_state')
    asked = frame.blocks[ready['successors'][0]]
    require(asked['kind'] == 'switch' and not avoids(frame, 0, {ready['block']})
            and not avoids(frame, asked['otherwise'], {state['block']}),
            'A frame can end before its state is updated')
    stages = {
        frame.name: (state['block'], (
            draw + 'update_chrome', draw + 'current_layout', shell + 'update::Impl::open_rail_home',
            shell + 'gesture_regions::Impl::finish_region_guards', shell + 'gesture_regions::Impl::paint_regions',
            draw + 'finish_frame', draw + 'paint_display_notice', shell + 'Impl::trim_events')),
        shell + 'background::<impl shell::Shell>::poll_state': (0, (
            draw + 'rebuild_registry', auth + 'observe_subject_change', auth + 'expire_access', nav + 'drain_commands',
            shell + 'settings_dispatch::Impl::reconcile_pending_bools', auth + 'tick_access')),
        shell + 'background::<impl shell::Shell>::logic_at': (0, (
            back + 'advance_wall_time', back + 'poll_state', back + 'settle_requests', shell + 'Impl::trim_events',
            back + 'schedule_logic')),
        shell + 'background::<impl shell::Shell>::settle_requests': (0, (nav + 'process_requests', shell + 'Impl::flush_lifecycle')),
    }
    for name, (start, order) in stages.items():
        body = p.body(name)
        for stage in order:
            blocks = {b['block'] for b in body.calls(stage)}
            require(blocks and not avoids(body, start, blocks), f'A stage can be skipped: {name} {stage}')
            start_at = next(iter(blocks)) if len(blocks) == 1 else None
            if start_at is not None:
                start = start_at


def held(p):
    """The subject and the temporary unlock of a session change only by the steps of the
    proved machine (verus/access.py): an unlock the grant rule allowed, a reset to the start,
    the end of a temporary unlock at its time, and the integrator naming the subject."""
    access, shell = 'fairing::access::Access', 'fairing::shell::Shell'
    session, mode, length, start = (p.field(access, name) for name in ('session', 'unlock_mode', 'temporary', 'initial'))
    whole = re.compile(r'&mut \(\(\*_\d+\)\.\d+: access::Session\)$|^\(\(\*_\d+\)\.\d+: access::Session\) = ')
    part = re.compile(r'access::Session\)\.(0|3): [^=]*$')
    stored, lent = {}, {}
    for where, body in p.bodies.items():
        for block in body.blocks.values():
            for statement in block['statements']:
                target, _, value = statement.partition(' = ')
                require(not whole.search(statement), 'A whole session is written or lent: ' + where)
                found = part.search(target)
                if found:
                    stored.setdefault(where, []).append((found.group(1), body.value(value)))
                elif re.match(r'&mut .*access::Session\)\.(0|3): ', value):
                    lent[where] = lent.get(where, 0) + 1
    none = ('3', 'std::option::Option::<access::Elevation>::None')
    ends = f'std::option::Option::<T>::unwrap_or(std::time::Instant::checked_add(&a3, *a1.{length}), a3)'
    first = (re.escape(f'std::option::Option::<T>::map_or_else(std::option::Option::<T>::take(&*a1.{session}.3), ')
             + r'\{closure@[^}]*\} \{ self: move _\d+ \}, ZeroSized: \{closure@[^}]*\}\)')
    unlock, tick = p.body(access + '::unlock'), p.body(access + '::tick')
    kept = stored.pop(unlock.name, [('', '')] * 4)
    require(stored == {
        access + '::install_session': [('0', 'std::clone::Clone::clone(fairing::access::session::Impl::subject('
                                              '&fairing::access::session::Impl::snapshot(&a2, a3) as Ok.0))'), none],
        access + '::reset': [none, ('0', f'std::clone::Clone::clone(&*a1.{start})')],
        access + '::set_subject_at': [('0', 'a2'), none],
        tick.name: [('0', f'std::ops::Try::branch(std::option::Option::<T>::take(&*a1.{session}.3)) as Continue.0.0')],
    } and lent == {tick.name: 1, unlock.name: 1}
        and kept[:2] == [none, ('0', 'a2')] and kept[3:] == [('0', 'a2')] and kept[2][0] == '3'
        and re.fullmatch(re.escape('std::option::Option::<access::Elevation>::Some(access::Elevation{restore: ')
                         + first + re.escape(f', until: {ends}}})'), kept[2][1]),
        'The held level is written otherwise than proved')
    # An unlock: by the mode, and under a temporary one the level that comes back is the one
    # already waiting, or the one held now where none is.
    by_mode = unlock.blocks[0]
    require(by_mode['kind'] == 'switch' and unlock.value(by_mode['discriminant']) == f'discriminant(((*_1).{mode}: access::UnlockMode))'
            and p.body(unlock.name + '::{closure#0}').returned() == 'std::clone::Clone::clone(a1.0)'
            and p.body(unlock.name + '::{closure#1}').returned() == 'a2.0'
            and unlock.returned() == f'*a1.{session}.0.1',
            'The held level is written otherwise than proved')
    arms = {b['value']: unlock.blocks[b['target']] for b in by_mode['branches']}
    waiting = unlock.one('std::option::Option::<T>::map_or_else')
    require(set(arms) == {'0', '1'} and unlock.reaches(arms['1'], waiting) and not unlock.reaches(arms['0'], waiting),
            'The held level is written otherwise than proved')
    # The end of a temporary unlock: asked of its own time, at or past it.
    over = [b for b in tick.calls('std::option::Option::<T>::is_some_and') if tick.call(b).startswith(
        f'std::option::Option::<T>::is_some_and(std::option::Option::<T>::as_ref(&*a1.{session}.3), ')]
    taken = tick.one('std::option::Option::<T>::take')
    require(len(over) == 1 and p.body(tick.name + '::{closure#1}').returned() == 'std::cmp::PartialOrd::ge(a1.0, &*a2.1)'
            and [tick.value('copy ' + local) for local in re.findall(r'\{ now: move (_\d+) \}', tick.call(over[0]))] == ['&a2']
            and tick.blocks[over[0]['successors'][0]]['otherwise'] == taken['block']
            and not tick.reaches(tick.blocks[tick.blocks[over[0]['successors'][0]]['branches'][0]['target']], taken),
            'A temporary unlock does not end at its time')
    # The shell takes a grant only past the proved rule, asked of the level held and the level granted.
    apply = p.body('fairing::shell::authentication::<impl shell::Shell>::apply_auth_completion')
    asked, takes = apply.one('fairing::access::rules::grant_allowed'), apply.one('fairing::access::Impl::unlock')
    kernel = p.field(shell, 'access')
    parts = 'fairing::shell::authentication::authorization::Impl::into_parts(a3)'
    ruled = apply.blocks[asked['successors'][0]]
    require(set(p.callers('fairing::access::Impl::unlock')) == {apply.name}
            and apply.call(asked) == (
                f'fairing::access::rules::grant_allowed(Not(std::option::Option::<T>::is_none(&fairing::access::Impl::get('
                f'fairing::access::Impl::table(&*a1.{kernel}), {parts}.1 as Granted.0.1))), '
                f'fairing::shell::authentication::Impl::is_lock(&{parts}.0), '
                f'*fairing::access::Impl::session(&*a1.{kernel}).0.1.0, {parts}.1 as Granted.0.1.0)')
            and apply.call(takes).startswith(f'fairing::access::Impl::unlock(&*a1.{kernel}, {parts}.1 as Granted.0, ')
            and ruled['kind'] == 'switch' and [b['value'] for b in ruled['branches']] == ['0']
            and apply.before(asked, takes)
            and not apply.reaches(apply.blocks[ruled['branches'][0]['target']], takes),
            'A grant is taken without the grant rule')


def idle(p):
    """A session past its timeout is ended, the idle lock is asked for once per quiet
    stretch, and each update ends overdue sessions before it drains, ticks or draws."""
    access, shell = 'fairing::access::Access', 'fairing::shell::'
    session, timeout, after, flag = (p.field(access, name) for name in ('session', 'session_timeout', 'idle_lock', 'idle_locked'))
    quiet = f'std::time::Instant::saturating_duration_since(&a2, *a1.{session}.2)'
    tick = p.body(access + '::tick')
    aged = [b for b in tick.calls('std::option::Option::<T>::is_some_and') if tick.call(b).startswith(
        f'std::option::Option::<T>::is_some_and(*a1.{timeout}, ')]
    ends, away = tick.one('fairing::access::Impl::reset'), tick.one('fairing::access::Impl::away_from_start')
    require(len(aged) == 1 and tick.call(tick.one('std::time::Instant::saturating_duration_since')) == quiet
            and [tick.value('copy ' + local) for local in re.findall(r'\{ idle: move (_\d+) \}', tick.call(aged[0]))] == ['&' + quiet]
            and p.body(access + '::tick::{closure#0}').returned() == 'std::cmp::PartialOrd::ge(a1.0, &a2)'
            and tick.blocks[aged[0]['successors'][0]]['otherwise'] == away['block']
            and tick.blocks[away['successors'][0]]['otherwise'] == ends['block']
            and tick.call(ends) == 'fairing::access::Impl::reset(a1, a2, access::auth::SessionEnd::Timeout)',
            'A session past its timeout is not ended')
    # A touch from later than now is read as now, before anything else is asked.
    seen, touched = tick.blocks[0], re.compile(r'\(\(\(\*_1\)\.%d: access::Session\)\.2: ' % session)
    asks = tick.blocks[seen['successors'][0]]
    stamped = [(n, tick.value(t.partition(' = ')[2])) for n, b in tick.blocks.items() for t in b['statements'] if touched.match(t)]
    require(seen['kind'] == 'call' and tick.call(seen) == f'std::cmp::PartialOrd::gt(&*a1.{session}.2, &a2)'
            and asks['kind'] == 'switch' and [b['value'] for b in asks['branches']] == ['0']
            and stamped == [(asks['otherwise'], 'a2')],
            'A touch from later than now puts the timeout off')
    # The shell's clock only goes forward, and it is the one the stages above are given.
    here, clock = shell + 'background::<impl shell::Shell>::', p.field('fairing::shell::Shell', 'mono')
    onward = 'std::option::Option::<T>::unwrap_or(std::time::Instant::checked_add(&*a1.%d, %%s), *a1.%d)' % (clock, clock)
    wall = p.field('fairing::shell::Shell', 'clock_wall')
    require(writes(p, 'fairing::shell::Shell', 'mono') == ({
                here + 'advance_frame_time': [onward % 'a2'],
                here + 'advance_wall_time': [onward % f'std::time::Instant::saturating_duration_since(&a2, *a1.{wall})']}, {}),
            'The clock of the shell can go back')
    for name in ('poll_state', 'frame_state'):
        body = p.body(here + name)
        given = body.one(shell + 'authentication::Impl::expire_access')
        require(body.call(given).endswith(f'expire_access(a1, *a1.{clock})'), 'Overdue sessions are asked on another clock')
    due = p.body(access + '::idle_lock_due')
    stored, lent = writes(p, access, 'idle_locked')
    late = due.one('std::cmp::PartialOrd::lt')
    sets = [b for b in due.blocks.values() if f'((*_1).{flag}: bool) = const true' in b['statements']]
    held = due.blocks[next(b['target'] for b in due.blocks[0]['branches'] if b['value'] == '1')]
    require(due.returned() == 'phi(false | true)' and not lent
            and {name for name, values in stored.items() if values != ['false'] * len(values)} == {due.name}
            and stored[due.name] == ['true'] and len(sets) == 1
            and held['kind'] == 'switch' and due.value(held['discriminant']) == f'*a1.{flag}'
            and due.call(late) == f'std::cmp::PartialOrd::lt(&{quiet}, &*a1.{after} as Some.0)'
            and due.blocks[late['successors'][0]]['branches'] == [{'value': '0', 'target': sets[0]['block']}]
            and not due.reaches(due.blocks[held['otherwise']], sets[0]),
            'The idle lock is not asked for once per quiet stretch')
    auth, nav, back = shell + 'authentication::Impl::', shell + 'navigation::Impl::', shell + 'background::Impl::'
    expire = auth + 'expire_access'
    poll, inner = p.body(shell + 'background::<impl shell::Shell>::poll_state'), p.body(shell + 'render::<impl shell::Shell>::frame_inner')
    first, state = poll.one(expire), inner.one(back + 'frame_state')
    early = {inner.callee(b) for b in inner.blocks.values() if b['kind'] == 'call' and not b.get('cleanup')
             and inner.callee(b).startswith(shell) and state['block'] not in inner.dominators[b['block']]}
    require(set(p.callers('fairing::access::Impl::tick')) == set(p.callers('fairing::access::Impl::idle_lock_due')) == {
                shell + 'authentication::<impl shell::Shell>::expire_access'}
            and set(p.callers(nav + 'drain_commands')) == set(p.callers(auth + 'tick_access')) == {poll.name}
            and all(poll.before(first, poll.one(later)) for later in (
                nav + 'drain_commands', shell + 'settings_dispatch::Impl::reconcile_pending_bools', auth + 'tick_access'))
            and p.body(shell + 'background::<impl shell::Shell>::frame_state').one(expire)
            and set(p.callers(back + 'frame_state')) == {inner.name}
            and early == {shell + 'render::Impl::fonts_ready', shell + 'update::Impl::resolve_scale',
                          shell + 'Impl::check_added_nav_items', shell + 'Impl::check_script',
                          back + 'advance_frame_time', shell + 'update::Impl::update_cursor'},
            'An update does something before it ends overdue sessions')


def session_ends(p):
    """A token that says it is over is taken out of the shell, a reading on another clock is
    refused before the session is looked at, and a shell with token sessions never treats its
    levels as open or grants by the legacy rule."""
    access, session = 'fairing::access::', 'fairing::access::session::'
    at = {f['id'].rsplit('::', 1)[1]: i for i, f in enumerate(p.types[access + 'Access']['fields'])}
    # The shell's own reading of its token.
    sync = p.body(access + 'Access::sync_token')
    read = sync.one(session + 'Impl::snapshot_at')
    require(sync.call(read) == f'{session}Impl::snapshot_at(std::ops::Try::branch(std::option::Option::<T>::as_ref('
            f'&*a1.{at["token"]})) as Continue.0, a2)', 'The shell reads another token: ' + sync.call(read))
    judged = sync.blocks[sync.blocks[read['successors'][0]]['branches'][1]['target']]
    require(judged['kind'] == 'switch' and judged['statements'] == [
        '_10 = discriminant(((_9 as Err).0: access::session::SessionReadError))'], 'The shell does not judge the error')
    arm = {b['value']: sync.blocks[b['target']] for b in judged['branches']}
    kinds = variants(p, 'access::session::SessionReadError')
    require(set(kinds) == {'ClockMismatch', 'Revoked', 'Expired', 'Updating'}, 'A session read fails otherwise')
    for name, value in kinds.items():
        ends = arm[value]['kind'] == 'call' and sync.call(arm[value]) == \
            f'{access}Impl::reset(a1, a2, access::auth::SessionEnd::Expired)'
        require(ends == (name != 'Updating'), 'A token that is ' + name + ' is ' + ('kept' if not ends else 'dropped'))
    reset = p.body(access + 'Access::reset')
    taken = [b for b in reset.calls('std::option::Option::<T>::take')
             if reset.call(b) == f'std::option::Option::<T>::take(&*a1.{at["token"]})']
    require(len(taken) == 1 and all(
        taken[0]['block'] in reset.dominators[b] for b, block in reset.blocks.items() if block['kind'] == 'return'),
        'A reset leaves the token in place')
    # A reading on another clock.
    token = p.body(session + 'SessionToken::snapshot')
    same = token.one(session + 'Impl::matches_clock')
    gate, inner = token.blocks[same['successors'][0]], token.one(session + 'Impl::snapshot_at')
    origin = p.field(session + 'SessionInner', 'origin')
    require(p.body(session + 'SessionToken::matches_clock').returned() ==
            f'Eq(*std::ops::Deref::deref(&*a1.0).{origin}.{p.field(session + "SessionTime", "clock")}, '
            f'a2.{p.field(session + "SessionTime", "clock")})'
            and token.call(same) == f'{session}Impl::matches_clock(a1, a2)' and gate['kind'] == 'switch'
            and token.reaches(token.blocks[gate['otherwise']], inner) | (gate['otherwise'] == inner['block'])
            and not token.reaches(token.blocks[gate['branches'][0]['target']], inner)
            and token.blocks[gate['branches'][0]['target']]['statements'][0] ==
            '_4 = access::session::SessionReadError::ClockMismatch',
            'A reading on another clock reaches the session')
    # Token sessions: no open levels, no legacy grant.
    levels = p.body(access + 'Access::levels_open')
    first = levels.blocks[0]
    require(first['statements'] == [f'_2 = copy ((*_1).{at["token_sessions"]}: bool)'] and first['kind'] == 'switch'
            and levels.blocks[first['otherwise']]['statements'] == ['_0 = const false']
            and levels.blocks[first['otherwise']]['kind'] == 'goto', 'Token sessions can have open levels')
    done = p.body('fairing::shell::authentication::<impl shell::Shell>::apply_auth_completion')
    grant, unlock = done.one(access + 'rules::grant_allowed'), done.one(access + 'Impl::unlock')
    tokens = [done.blocks[b['successors'][0]] for b in done.calls(access + 'Impl::uses_session_tokens')
              if grant['block'] in done.blocks[b['successors'][0]]['successors']]
    allowed = done.blocks[grant['successors'][0]]
    require(len(tokens) == 1 and tokens[0]['kind'] == 'switch'
            and tokens[0]['branches'] == [{'value': '0', 'target': grant['block']}]
            and len([b for b in done.blocks.values() if grant['block'] in b['successors']]) == 1
            and allowed['kind'] == 'switch' and allowed['otherwise'] in done.dominators[unlock['block']]
            and allowed['branches'][0]['target'] == tokens[0]['otherwise']
            and p.callers(access + 'Impl::unlock') == {done.name: 1},
            'A legacy grant is given with token sessions, or without the level rule')


def declared(p):
    """What the bindings above take from the types: who can name a field."""
    session = 'fairing::access::session::'
    for owner, fields in ((session + 'SessionToken', ['0']), (session + 'SessionController', ['inner', 'waker']),
                          (session + 'SessionDeadline', ['0']), (session + 'SessionTime', ['clock', 'now']),
                          ('fairing::shell::authentication::PendingAuthorization', ['request', 'target'])):
        require([f['id'].rsplit('::', 1)[1] for f in p.types[owner]['fields']] == fields,
                owner + ' is declared otherwise')
        for name in fields:
            p.field(owner, name)
    # A protected value holds its requirement and its body, and no answer.
    guard = 'fairing::access::mediation::protected::'
    for owner, fields in ((guard + 'Protected', {'binding': 'access::mediation::protected::PermissionBinding<P>', 'body': 'T'}),
                          (guard + 'PermissionBinding', {'required': 'P', 'gate': 'access::Gate'})):
        require({f['id'].rsplit('::', 1)[1]: f['type'] for f in p.types[owner]['fields']} == fields,
                owner + ' is declared otherwise')
        for name in fields:
            p.field(owner, name)
    # Its answer is asked of the calling context each time: token mode, then the gate it holds.
    allows = p.body(guard + 'PermissionBinding::<P>::allows')
    mode = allows.one('fairing::screen::cx::Impl::token_mode')
    asked = allows.blocks[mode['successors'][0]]
    require(allows.returned() == 'phi(fairing::screen::cx::Impl::allows_gate(a2, '
            f'&*a1.{p.field(guard + "PermissionBinding", "gate")}) | false)'
            and allows.call(mode) == 'fairing::screen::cx::Impl::token_mode(a2)' and asked['kind'] == 'switch'
            and allows.blocks[asked['branches'][0]['target']]['statements'] == ['_0 = const false']
            and allows.blocks[asked['otherwise']] is allows.one('fairing::screen::cx::Impl::allows_gate'),
            'A protected value answers without asking the calling context')
    kinds = [f['type'] for f in p.types['fairing::shell::authentication::PendingAuthorization']['fields']]
    require(kinds == ['access::auth::AuthRequestId', 'shell::authentication::AuthorizationTarget'],
            'A pending request does not hold its identity and its target: ' + str(kinds))
    # A declaration that goes takes the request made for it.
    cancel = 'fairing::shell::authentication::Impl::cancel_authorization_for_decl'
    require(p.callers(cancel) == {'fairing::shell::Shell::add': 1, 'fairing::shell::Shell::remove': 1}
            and len(p.callers('fairing::shell::authentication::Impl::references_declaration')) == 1,
            'A replaced or removed declaration keeps its pending request')


CALLBACK = re.compile(r'kernel::Callback|dyn (for<[^>]*> )?std::ops::Fn')


def carries(p, kind, seen=()):
    """Whether a value of this type can hold a host callback, by the fields the compiler lists."""
    if CALLBACK.search(kind):
        return True
    short = {name.split('::', 1)[1]: name for name in p.types}
    return any(carries(p, field['type'], seen + (owner,))
               for owner in {short.get(word) for word in re.findall(r'[A-Za-z_][\w:]*', kind)} - {None, *seen}
               for field in p.types[owner]['fields'])


def builder(p):
    """A protected shell is built only with token sessions and only from a builder none of
    whose fields holds a host callback; nothing lends the shell inside it out."""
    make = 'fairing::shell::builder::'
    short = {name.split('::', 1)[1]: name for name in p.types}
    hooks = p.body(make + 'ShellBuilder::validate_protected_hooks')
    fine = [b for b in hooks.blocks.values() if any('::Ok(const ())' in s for s in b['statements'])]
    require(len(fine) == 1, 'The hook review passes in more than one place')
    tests = set()
    for index, field in enumerate(p.types[make + 'ShellBuilder']['fields']):
        kind, name = field['type'], field['id'].rsplit('::', 1)[1]
        inner = short.get(kind)
        if 'kernel::Callback' in kind:
            tests.add(f'std::option::Option::<T>::is_some(&*a1.{index})')
        elif inner and all(k['type'].startswith('std::option::Option<fairing_widgets::kernel::Callback<')
                           for k in p.types[inner]['fields']):
            tests |= {f'std::option::Option::<T>::is_some(&*&*a1.{index}.{at})'
                      for at in range(len(p.types[inner]['fields']))}
        elif kind == 'std::option::Option<desktop::Wallpaper>':
            tests.add(f'std::option::Option::<T>::is_some_and(std::option::Option::<T>::as_ref(&*a1.{index}), '
                      'shell::builder::wallpaper_has_callback)')
        elif kind == 'std::option::Option<fairing_widgets::widgets::WidgetPainters>':
            tests.add(f'std::option::Option::<T>::is_some(&*a1.{index})')
        else:
            require(not carries(p, kind), 'A builder field can hold a callback the hook review does not know: ' + name)
    asked = {hooks.call(b): b for b in hooks.blocks.values() if b['kind'] == 'call' and 'is_some' in hooks.callee(b)}
    require(set(asked) == tests, 'The hook review does not ask about ' + ', '.join(sorted(tests ^ set(asked))))
    for term, block in asked.items():
        gate = hooks.blocks[block['successors'][0]]
        set_ = hooks.blocks[gate['otherwise']] if gate['kind'] == 'switch' else None
        require(set_ is not None and block['block'] in hooks.dominators[fine[0]['block']]
                and set_ is not fine[0] and not hooks.reaches(set_, fine[0])
                and gate['branches'][0]['value'] == '0', 'A set hook passes the review: ' + term)
    # A wallpaper holds a callback when its variant does, or when either half of a themed pair does.
    paper = p.body(make + 'wallpaper_has_callback')
    kinds = {}
    for field in p.types['fairing::desktop::Wallpaper']['fields']:
        kinds.setdefault(field['id'].rsplit('::', 2)[1], []).append(field['type'])
    first = paper.blocks[0]
    require(first['kind'] == 'switch' and first['statements'] == ['_2 = discriminant((*_1))']
            and len(first['branches']) == len(kinds), 'A wallpaper is not judged by its variant')
    again = paper.calls(make + 'wallpaper_has_callback')
    for (name, held), branch in zip(kinds.items(), first['branches']):
        arm = paper.blocks[branch['target']]
        if any(CALLBACK.search(kind) for kind in held):
            require(arm['statements'] == ['_0 = const true'] and arm['kind'] == 'goto',
                    'A wallpaper that paints passes the review: ' + name)
        elif any('desktop::Wallpaper' in kind for kind in held):
            halves = [b for b in again if paper.reaches(arm, b)]
            left = paper.blocks[halves[0]['successors'][0]] if len(halves) == 2 else None
            require(left is not None and len(again) == 2 and len(held) == 2
                    and [re.search(r'as \w+\.(\d)', paper.call(b)).group(1) for b in halves] == ['0', '1']
                    and left['kind'] == 'switch'
                    and paper.blocks[left['otherwise']]['statements'] == ['_0 = const true']
                    and paper.reaches(paper.blocks[left['branches'][0]['target']], halves[1])
                    and (halves[1]['destination_value']['local'], halves[1]['destination_value']['projections']) == (0, []),
                    'A themed wallpaper is not reviewed on both halves')
        else:
            require(not any(carries(p, kind) for kind in held), 'A wallpaper can hold an unreviewed callback: ' + name)
    # Token sessions first, then the review, then the shell.
    build = p.body(make + 'ShellBuilder::build_protected')
    config = p.field(make + 'ShellBuilder', 'config')
    access = [f['id'].rsplit('::', 1)[1] for f in p.types['fairing::config::ShellConfig']['fields']].index('access')
    tokens = [f['id'].rsplit('::', 1)[1] for f in p.types['fairing::config::AccessConfig']['fields']].index('session_tokens')
    first, review, made = build.blocks[0], build.one(make + 'Impl::validate_protected_hooks'), build.one(make + 'Impl::build')
    tried = build.blocks[build.blocks[review['successors'][0]]['successors'][0]]
    wrapped = build.one('std::result::Result::<T, E>::map')
    require(first['kind'] == 'switch' and first['statements'][-1] ==
            f'_3 = copy (((_1.{config}: config::ShellConfig).{access}: config::AccessConfig).{tokens}: bool)'
            and build.blocks[first['otherwise']] is review and not build.reaches(build.blocks[first['branches'][0]['target']], made)
            and build.call(review) == make + 'Impl::validate_protected_hooks(&a1)'
            and tried['kind'] == 'switch' and tried['statements'] == ['_10 = discriminant(_7)']
            and build.blocks[tried['branches'][0]['target']] is made
            and not build.reaches(build.blocks[tried['branches'][1]['target']], made)
            and len([b for b in build.blocks.values() if made['block'] in b['successors']]) == 1
            and build.call(wrapped) == f'std::result::Result::<T, E>::map({make}Impl::build(a1, a2), '
            'shell::protected::ProtectedShell::new)',
            'A protected shell is built without token sessions or past the hook review')
    # The shell inside.
    guarded = 'shell::protected::ProtectedShell'
    p.field('fairing::' + guarded, 'inner')
    for name, body in p.bodies.items():
        made_here = any(re.search(guarded + r' \{', s) for b in body.blocks.values() for s in b['statements'])
        named = any(guarded + '::new' in a['value'] for b in body.blocks.values() for a in b.get('arguments') or [])
        called = any(body.callee(b).endswith('shell::protected::Impl::new') or body.callee(b).endswith(guarded + '::new')
                     for b in body.blocks.values() if b['kind'] == 'call')
        require(not made_here or name == 'fairing::' + guarded + '::new', 'A protected shell is made in ' + name)
        require(not (named or called) or name == build.name,
                'A protected shell is wrapped in ' + name)
        lent = re.fullmatch(r'&(mut )?shell::Shell', body.body['locals'][0]['type'])
        require(not (lent and guarded in body.body['locals'][1]['type'])
                and not re.search(r'<' + guarded + r' as std::(ops::Deref|convert::As|borrow::Borrow)', name),
                'The shell inside a protected shell is lent out by ' + name)


def registration(p):
    """What a protected shell is given is registered behind its requirement, a factory body
    is asked for and run under the same requirement, a protected callback gets stores of its
    own, and a deferred setting is sent with the authority it was asked under."""
    guard, shell = 'fairing::access::mediation::protected::', 'fairing::shell::protected::'
    # The requirement comes from the value the application hands over.
    bind = p.body(guard + 'PermissionBinding::<P>::new')
    require(bind.returned() == f'access::mediation::protected::PermissionBinding::<P>{{required: a1, gate: {guard}'
            'PermissionValue::grant(a1)}', 'A binding does not take its gate from the value it is given')
    for name, body in p.bodies.items():
        require(name == bind.name or not any(re.search(r'PermissionBinding::<\w+> \{', s)
                for b in body.blocks.values() for s in b['statements']), 'A binding is made in ' + name)
    # Registration.
    add = p.body(shell + 'ProtectedShell::add')
    require(add.call(add.one('fairing::shell::Impl::add')) == f'fairing::shell::Impl::add(&*a1.0, {guard}Impl::into_decl(a2))'
            and add.body['locals'][2]['type'].startswith('access::mediation::protected::Protected<'),
            'A protected shell registers what is not protected')
    for name, body in p.within('fairing::shell::protected').items():
        for block in body.blocks.values():
            if block['kind'] == 'call' and body.callee(block).startswith('fairing::shell::Impl::') and name != add.name:
                require(not any(re.search(r'Decl\b|dyn screen::Screen|ElementTree', a['type']) for a in block['arguments']),
                        name + ' registers past the protected entry')
    declared = 'fairing::access::mediation::declared::declared'
    none = 'std::option::Option::<std::rc::Rc<std::cell::Cell<P>>>::None'
    for name, term in (
            ('add_elements', f'{shell}Impl::add_screen(a1, a2, fairing::elements::Impl::root_key(&a3), a3)'),
            ('add_screen', f'{shell}Impl::add(a1, {guard}Impl::new(a3, {declared}(a2, a4, a3, {none})))'),
            ('add_tracked_screen', f'{shell}Impl::add(a1, {guard}Impl::new(std::cell::Cell::<T>::get(std::ops::Deref::deref(&a3)), '
             f'{declared}(a2, a4, std::cell::Cell::<T>::get(std::ops::Deref::deref(&a3)), '
             'std::option::Option::<std::rc::Rc<std::cell::Cell<P>>>::Some(a3))))')):
        body = p.body(shell + 'ProtectedShell::' + name)
        last = [b for b in body.blocks.values() if b['kind'] == 'call' and body.callee(b).startswith(shell)]
        require(len(last) == 1 and body.call(last[0]) == term, name + ' registers otherwise: ' + body.call(last[0]))
    # A tile panel put behind a binding.
    panel = p.bodies.get('fairing::overlay::tiles::TileDecl::protect_panel')
    if panel:
        run = 'fairing::access::mediation::execution::Impl::required'
        kept = panel.one('std::cell::RefCell::<T>::new')
        require(panel.call(kept) == f'std::cell::RefCell::<T>::new({run}(std::cell::RefCell::<T>::into_inner('
                'std::option::Option::<T>::take(&a1.1) as Some.0), a2))'
                and any(s.startswith('(_1.1: std::option::Option<std::cell::RefCell<') and s.endswith('= move _10')
                        for b in panel.blocks.values() for s in b['statements'])
                and len([s for b in panel.blocks.values() for s in b['statements'] if s.startswith('(_1.1:')]) == 1,
                'A protected tile panel keeps a body without its requirement')
    # A factory: asked for under the requirement, then run under it again.
    run = 'fairing::access::mediation::execution::ScreenStorage::invoke'
    gate = 'fairing::access::mediation::invoke'
    admit = 'fairing::access::mediation::Impl::admission'
    tails = ('', '::{closure#0}', '::{closure#0}::{closure#1}', '::{closure#0}::{closure#1}::{closure#0}')
    require(all(run + tail in p.bodies for tail in tails), 'A screen made by a factory runs without its requirement asked again')
    outer, made, inner, body = (p.body(run + tail) for tail in tails)
    first, second = outer.call(outer.one(gate)), inner.call(inner.one(gate))
    family = {n: b for n, b in p.bodies.items() if n.startswith(run)}
    require(first.startswith(f'{gate}({admit}(a2), a3, {{closure@') and 'requirement: copy _2,' in first
            and '_15 = no_retag copy (_1.2: &access::mediation::Requirement)' in made.blocks[8]['statements']
            and 'requirement: copy _15,' in made.call(made.blocks[8])
            and second.startswith(f'{gate}({admit}(a1.0), a1.1, {{closure@')
            and [n for n, b in family.items() if b.calls('fairing_widgets::kernel::Callback::<F>::call2')] == [body.name]
            and [n for n, b in family.items() if b.calls('std::ops::FnMut::call_mut')] == [run + '::{closure#0}::{closure#0}']
            and all(len(b.calls(gate)) == (n in (outer.name, inner.name)) for n, b in family.items()),
            'A screen made by a factory runs without its requirement asked again')
    # Stores of its own.
    lend = p.body("fairing::screen::cx::Cx::<'a>::with_protected_resources")
    at = {f['id'].rsplit('::', 1)[1]: i for i, f in enumerate(p.types['fairing::screen::cx::Cx']['fields'])}
    text = [s for b in lend.blocks.values() for s in b['statements']]
    scoped = [s for s in text if re.match(r"_\d+ = screen::cx::Cx::<'_> \{", s)]
    fresh = {}
    for callee, name in (('fairing_widgets::icons::IconSet::new', 'icons'),
                         ('fairing_widgets::widgets::WidgetPainters::new', 'widget_painters')):
        local = lend.one(callee)['destination_value']['local']
        lent = re.search(rf'\b{name}: copy _(\d+)', scoped[0]) if len(scoped) == 1 else None
        fresh[name] = lent and f'_{lent.group(1)} = &mut _{local}' in text
    require(all(fresh.values()) and len(scoped) == 1 and re.search(r'\{ binding: move _(\d+),', scoped[0])
            and any(re.fullmatch(r"_\d+ = screen::cx::ProtectedBinding::<'_> \{ security: move _\d+, path: copy _2 \}", s)
                    for s in text)
            and not re.search(rf'\(\*_1\)\.({at["icons"]}|{at["widget_painters"]}|{at["binding"]}):', ' '.join(text)),
            'A protected callback is lent the stores of the shell')
    # A deferred setting.
    settings = 'fairing::shell::settings_dispatch::'
    queue = p.body('fairing::shell::navigation::<impl shell::Shell>::process_requests')
    parts = re.escape('fairing::access::operation_admission::Impl::into_parts(fairing::access::operation_admission::Impl::redeem(')
    sent = queue.call(queue.one(settings + 'Impl::set_setting_from_callback'))
    require(re.fullmatch(rf'{re.escape(settings)}Impl::set_setting_from_callback\(a1, ({parts}.*\) as Some\.0\))\.0\.0, '
                         r'\1\.0\.1, \1\.1\)', sent) is not None, 'A queued setting is applied with another admission: ' + sent)
    accept = p.body(settings + '<impl shell::Shell>::accept_bool_target')
    origin = p.field('fairing::shell::PendingBool', 'origin')
    again = p.body(settings + '<impl shell::Shell>::reconcile_bool')
    require(all(accept.call(b) == f'{settings}Impl::send_bool_target(a1, a2, a3, a4)' for b in accept.calls(settings + 'Impl::send_bool_target'))
            and [s for b in accept.blocks.values() for s in b['statements'] if re.match(rf'\(_\d+\.{origin}: ', s)]
            == [f'(_15.{origin}: shell::setting_write::WriteOrigin) = move _16']
            and accept.local(16, ()) == 'std::clone::Clone::clone(a4)'
            and all(again.call(b).endswith(f', &a3.{origin})') for b in again.calls(settings + 'Impl::send_bool_target'))
            and set(p.callers(settings + 'Impl::send_bool_target')) == {accept.name, again.name},
            'A deferred setting is sent under another origin')
    # The controller refuses another clock before anything else.
    session = 'fairing::access::session::'
    clock = p.field(session + 'SessionTime', 'clock')
    replace = p.body(session + 'SessionController::replace_grants')
    test = replace.blocks[1]
    wrong = replace.blocks[test['otherwise']] if test['kind'] == 'switch' else None
    late = p.body(session + 'deadline::{closure#0}')
    start = late.blocks[0]
    require(wrong is not None and replace.blocks[0]['kind'] == 'call' and replace.blocks[0]['successors'][0] == 1
            and replace.blocks[0]['statements'][-2] == f'_6 = copy (_4.{clock}: u64)'
            and test['statements'] == [f'_7 = copy (((*_8).{p.field(session + "SessionInner", "origin")}: '
                                       f'access::session::SessionTime).{clock}: u64)', '_5 = Ne(move _6, move _7)']
            and wrong['statements'][0] == '_10 = access::session::SessionError::ClockMismatch'
            and not any(b['kind'] == 'call' and not b['cleanup'] for b in replace.blocks.values()
                        if b is wrong or replace.reaches(wrong, b))
            and start['kind'] == 'switch' and start['statements'][-1] == '_4 = Ne(move _5, move _6)'
            and start['statements'][:4] == ['_3 = copy (_2.0: access::session::SessionTime)', f'_5 = copy (_3.{clock}: u64)',
                                            '_17 = no_retag copy (_1.0: &u64)', '_6 = copy (*_17)']
            and late.blocks[start['otherwise']]['statements'][0] == '_7 = access::session::SessionError::ClockMismatch'
            and late.blocks[start['otherwise']]['kind'] == 'goto',
            'The controller takes a time from another clock')


CHECKS = (recursion, session, back, challenge, authority, latches, cleared_prompt, stubs, session_ends, declared, builder,
          registration, writer, auth_shell, workspace, deferred, lockout, idle, held, progress, panics)


def check(profile, crates):
    """Both profiles compile every function the bindings name, but for the credential guard."""
    product = Product(crates)
    for binding in CHECKS:
        binding(product)
    return len(CHECKS)


if __name__ == '__main__':
    import json
    import sys
    out = Path(__file__).resolve().parents[1] / 'target/mediation'
    for profile in sys.argv[1:] or ('all', 'minimal'):
        print(profile, check(profile, [json.loads((out / profile / (c + '.json')).read_text())
                                       for c in ('fairing', 'fairing_widgets')]))

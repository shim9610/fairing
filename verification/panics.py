"""No stage of the product panics.

Reads the MIR both profiles compile to, with overflow checks on. Every way the compiler makes a
body panic is either shown impossible from the values it is about, or refused: an assertion, a
call that never returns, and a library function that can panic. A library function nobody has
reviewed is refused too (`panic-calls.json`).
"""
import json
from pathlib import Path
import re

from validation import require

CALLS = Path(__file__).with_name('panic-calls.json')
BITS = {'u8': (0, 8), 'u16': (0, 16), 'u32': (0, 32), 'u64': (0, 64), 'usize': (0, 64), 'u128': (0, 128),
        'i8': (1, 8), 'i16': (1, 16), 'i32': (1, 32), 'i64': (1, 64), 'isize': (1, 64), 'i128': (1, 128)}
# No object in memory is longer than this (`isize::MAX`): the certificate is for a 64-bit target.
LONGEST = 2 ** 63 - 1
ITERATOR = 'core::iter::traits::iterator::Iterator::'


def whole(kind):
    """Every value of an integer type."""
    kind = kind.strip()
    if kind == 'bool':
        return 0, 1
    if kind == 'char':
        return 0, 0x10FFFF
    if kind not in BITS:
        return None
    signed, bits = BITS[kind]
    return (-2 ** (bits - 1), 2 ** (bits - 1) - 1) if signed else (0, 2 ** bits - 1)


def corners(op, a, b):
    found = [op(x, y) for x in a for y in b]
    return min(found), max(found)


def truncated(x, y):
    return abs(x) // abs(y) * (1 if (x < 0) == (y < 0) else -1)


class Ranges:
    """What values an integer of one body can hold, from where it is made. A value that is not
    understood can be anything its type allows."""

    def __init__(self, body, split, closing, constants):
        self.body, self.split, self.closing, self.constants = body, split, closing, constants
        self.types = {x['local']: x['type'] for x in body.body['locals']}
        self.known = {}

    def kind(self, place):
        """The type of a MIR place."""
        place = place.strip()
        if re.fullmatch(r'_\d+', place):
            return self.types[int(place[1:])]
        if place.startswith('(') and self.closing(place, 0) == len(place) - 1:
            inner = place[1:-1]
            if inner.startswith('*'):
                return self.kind(inner[1:]).removeprefix('&').removeprefix('mut ')
            stop = self.closing(inner, 0) + 1 if inner.startswith('(') else re.match(r'_\d+', inner).end()
            typed = re.match(r'\.\d+: (.*)$', inner[stop:], re.S)
            return typed.group(1) if typed else ''
        return ''

    def fixed(self, text):
        """The one value a place holds for the whole call, named by where it first comes from;
        None where something may write it in between."""
        text = re.sub(r'^(no_retag )?(copy|move) ', '', text.strip())
        if text.startswith('const '):
            return text
        local = re.fullmatch(r'_(\d+)', text)
        if local:
            index = int(local.group(1))
            made = self.body.defs.get(index, [])
            if index in self.shared():
                return None
            if 1 <= index <= self.body.body['argument_count']:
                return None if made else text
            if len(made) != 1:
                return None
            copied = isinstance(made[0], str) and re.fullmatch(r'copy (.*)', made[0], re.S)
            return (self.fixed(copied.group(1)) or text) if copied else text
        # Behind a shared reference that is an argument, and through no other pointer.
        root = re.match(r'\(+\*_(\d+)\)', text)
        if root and text.count('*') == 1 and int(root.group(1)) <= self.body.body['argument_count'] and re.match(
                r"&(?!mut )('\w+ )?(?!.*Cell<)", self.types[int(root.group(1))]) and not self.body.defs.get(
                int(root.group(1))):
            return text
        return None

    def facts(self, block):
        """Comparisons of fixed values that hold wherever this block runs."""
        found = []
        for number in self.body.dominators[block]:
            switch = self.body.blocks[number]
            if switch['kind'] != 'switch':
                continue
            tested = re.fullmatch(r'(?:copy|move) _(\d+)', switch['discriminant'])
            made = self.body.defs.get(int(tested.group(1)), []) if tested else []
            compared = len(made) == 1 and isinstance(made[0], str) and re.fullmatch(
                r'(Lt|Le|Gt|Ge)\((.*)\)', made[0], re.S)
            if not compared:
                continue
            no = [b['target'] for b in switch['branches'] if b['value'] == '0']
            sides = {False: no[0] if no else None, True: switch['otherwise']}
            for truth, target in sides.items():
                if target is None or sides[not truth] == target or target not in self.body.dominators[block]:
                    continue
                if sum(target in b['successors'] for b in self.body.blocks.values()) != 1:
                    continue
                a, b = (self.fixed(x) for x in self.split(compared.group(2)))
                op = compared.group(1)
                if not truth:
                    op = {'Lt': 'Ge', 'Le': 'Gt', 'Gt': 'Le', 'Ge': 'Lt'}[op]
                if op in ('Gt', 'Ge'):
                    a, b, op = b, a, {'Gt': 'Lt', 'Ge': 'Le'}[op]
                if a and b:
                    found.append((a, op == 'Lt', b))
        return found

    def within(self, text, block):
        """The range of an operand where `block` runs."""
        value, name = self.operand(text), self.fixed(text)
        if value is None or name is None:
            return value
        low, high = value
        for a, strict, b in self.facts(block):
            if a == name and self.operand(b):
                high = min(high, self.operand(b)[1] - strict)
            if b == name and self.operand(a):
                low = max(low, self.operand(a)[0] + strict)
        return low, high

    def operand(self, text, seen=()):
        text = text.strip().removeprefix('no_retag ')
        if text.startswith('const '):
            return self.constant(text[len('const '):])
        return self.place(re.sub(r'^(copy|move) ', '', text), seen)

    def constant(self, text):
        literal = re.fullmatch(r'(-?\d+)_(\w+)', text)
        if literal:
            return int(literal.group(1)), int(literal.group(1))
        if text in ('true', 'false'):
            return int(text == 'true'), int(text == 'true')
        limit = re.fullmatch(r'core::num::<impl (\w+)>::(MAX|MIN|BITS)', text)
        if limit:
            low, high = whole(limit.group(1))
            value = {'MAX': high, 'MIN': low, 'BITS': BITS[limit.group(1)][1]}[limit.group(2)]
            return value, value
        value = number(text, self.constants)
        return (int(value), int(value)) if value and re.fullmatch(r'-?\d+', value) else None

    def place(self, text, seen=()):
        kind = whole(self.kind(text))
        if re.fullmatch(r'_\d+', text):
            index = int(text[1:])
            if index in self.known:
                return self.known[index]
            if index in seen or 1 <= index <= self.body.body['argument_count'] or not self.body.defs.get(index):
                return kind
            # A place written through a projection or a borrow is not only what its definitions say.
            if index in self.shared():
                return kind
            found = [self.made(d, seen + (index,), kind) for d in self.body.defs[index]]
            if any(f is None for f in found):
                return kind
            result = min(f[0] for f in found), max(f[1] for f in found)
            if kind:
                result = max(result[0], kind[0]), min(result[1], kind[1])
            if not seen:
                self.known[index] = result
            return result
        pair = re.fullmatch(r'\(_(\d+)\.0: \w+\)', text)
        if pair:
            made = self.body.defs.get(int(pair.group(1)), [])
            checked = [re.fullmatch(r'(Add|Sub|Mul)WithOverflow\((.*)\)', d, re.S) for d in made if isinstance(d, str)]
            if len(made) == 1 and checked and checked[0]:
                # Past the assertion that follows it, the result is the exact one.
                exact = self.arithmetic(checked[0].group(1), checked[0].group(2), seen)
                return (max(exact[0], kind[0]), min(exact[1], kind[1])) if exact else kind
        some = re.fullmatch(r'\(\(_(\d+) as Some\)\.0: \w+\)', text)
        if some:
            return self.drawn(int(some.group(1)), seen) or kind
        step = re.fullmatch(r'\(\(\(_(\d+) as Some\)\.0: \(usize, .*\)\)\.0: usize\)', text, re.S)
        if step:
            return self.drawn(int(step.group(1)), seen, counted=True) or kind
        return kind

    def shared(self):
        """Locals that a statement writes in part or lends out to be written."""
        if not hasattr(self, 'lent'):
            text = '\n'.join(s for b in self.body.blocks.values() for s in b['statements'])
            self.lent = {int(x) for x in re.findall(r'&(?:mut|raw mut) (?:\(+)?\*?_(\d+)', text)}
        return self.lent

    def made(self, definition, seen, kind):
        if isinstance(definition, dict):
            return self.returned(definition, seen, kind)
        text = definition.strip()
        cast = re.fullmatch(r'((?:copy|move|const) .*) as (\w+) \(IntToInt\)', text, re.S)
        if cast:
            value, limit = self.operand(cast.group(1), seen), whole(cast.group(2))
            return value if value and limit and limit[0] <= value[0] and value[1] <= limit[1] else limit
        if re.match(r'(copy|move|const) ', text):
            return self.operand(text, seen)
        called = re.fullmatch(r'(\w+)\((.*)\)', text, re.S)
        if not called:
            return None
        if called.group(1) == 'PtrMetadata':
            size = self.array(called.group(2))
            return (size, size) if size is not None else (0, LONGEST)
        return self.arithmetic(called.group(1), called.group(2), seen)

    def array(self, text):
        """The length of the array a slice is all of, where the compiler knows it."""
        local = re.fullmatch(r'(?:copy|move) _(\d+)', text)
        made = self.body.defs.get(int(local.group(1)), []) if local else []
        cast = len(made) == 1 and isinstance(made[0], str) and re.fullmatch(
            r'(?:copy|move) (_\d+) as &(?:mut )?\[.*\] \(PointerCoercion\(Unsize, \w+\)\)', made[0])
        size = re.fullmatch(r'&(?:mut )?\[.*; (\d+)\]', self.kind(cast.group(1))) if cast else None
        return int(size.group(1)) if size else None

    def arithmetic(self, op, text, seen=(), block=None):
        parts = [self.operand(x, seen) if block is None else self.within(x, block) for x in self.split(text)]
        if any(x is None for x in parts) or len(parts) != 2:
            return None
        a, b = parts
        if op in ('Add', 'Sub', 'Mul'):
            return corners({'Add': int.__add__, 'Sub': int.__sub__, 'Mul': int.__mul__}[op], a, b)
        if op == 'Div' and (b[0] > 0 or b[1] < 0):
            return corners(truncated, a, b)
        if op == 'Rem' and b[0] > 0:
            return (0 if a[0] >= 0 else 1 - b[1]), min(b[1] - 1, max(a[1], 0))
        return None

    def returned(self, block, seen, kind):
        """What a library function gives back, by what it is documented to compute."""
        name = block.get('canonical_callee') or ''
        # Arguments of the call, each with the type the compiler gives it.
        values = [a['value'] for a in block['arguments']]

        def at(i):
            return self.operand(values[i], seen)
        last = name.rsplit('::', 1)[-1]
        if last == 'len' and name.startswith(('core::slice::', 'core::str::', 'alloc::', 'std::')) or name == ITERATOR + 'count':
            return 0, LONGEST
        if name.startswith('core::cmp::Ord::') and last in ('min', 'max', 'clamp'):
            parts = [at(i) for i in range(len(values))]
            if last == 'clamp' and parts[1] and parts[2]:
                return parts[1][0], parts[2][1]
            if any(x is None for x in parts):
                # One side alone still bounds the result.
                known = [x for x in parts if x is not None]
                return None if not known or not kind or last == 'clamp' else (
                    (kind[0], min(x[1] for x in known)) if last == 'min' else (max(x[0] for x in known), kind[1]))
            pick = min if last == 'min' else max
            return pick(x[0] for x in parts), pick(x[1] for x in parts)
        if name == 'core::convert::From::from' and whole(block['arguments'][0]['type']):
            return at(0)
        if name.startswith('core::num::') and kind:
            if last == 'saturating_sub' or last == 'saturating_add':
                a, b = at(0), at(1)
                if a and b:
                    low, high = corners(int.__add__ if last.endswith('add') else int.__sub__, a, b)
                    return max(low, kind[0]), min(max(high, kind[0]), kind[1])
            if last in ('div_euclid', 'rem_euclid', 'div_ceil'):
                a, b = at(0), at(1)
                if a and b and b[0] > 0:
                    if last == 'rem_euclid':
                        return 0, b[1] - 1
                    return corners((lambda x, y: x // y) if last == 'div_euclid' else (lambda x, y: -(-x // y)), a, b)
        return kind

    def drawn(self, option, seen, counted=False):
        """An element of a counted range lies between its ends. An `enumerate` counts its steps from
        zero, one at a time: it does not get further than the longest object has bytes."""
        made = self.body.defs.get(option, [])
        if len(made) != 1 or not isinstance(made[0], dict) or made[0].get('canonical_callee') != ITERATOR + 'next':
            return None
        text = made[0]['arguments'][0]['value']
        for _ in range(9):
            local = re.fullmatch(r'(?:copy|move) _(\d+)', text)
            made = self.body.defs.get(int(local.group(1)), []) if local else []
            if len(made) != 1 or self.written(int(local.group(1))):
                return None
            made = made[0]
            if isinstance(made, dict):
                called = made.get('canonical_callee') or ''
                if counted and called == ITERATOR + 'enumerate':
                    return 0, LONGEST
                if not counted and called.endswith('range::Impl::new') and 'RangeInclusive' in made['callee']:
                    low, high = (self.operand(a['value'], seen) for a in made['arguments'])
                    return (low[0], high[1]) if low and high and high[1] >= low[0] else None
                if called != 'core::iter::traits::collect::IntoIterator::into_iter' and called != ITERATOR + 'rev':
                    return None
                text = made['arguments'][0]['value']
                continue
            ends = re.fullmatch(r'std::ops::Range::<\w+> \{ start: (.*), end: (.*) \}', made, re.S)
            if ends and not counted:
                low, high = (self.operand(x, seen) for x in ends.groups())
                return (low[0], high[1] - 1) if low and high and high[1] > low[0] else None
            lent = re.fullmatch(r'&mut (?:\(\*)?(_\d+)\)?', made)
            text = 'copy ' + lent.group(1) if lent else made
        return None

    def written(self, index):
        """Whether a statement writes into part of this local."""
        return any(re.match(rf'\(+_{index}\.[^=]*\) = ', s) for b in self.body.blocks.values()
                   for s in b['statements'])


def assertion(ranges, block):
    """Whether this compiled assertion holds whatever the values are."""
    parts = re.match(r'assert\((!?)(?:move|copy) (.*?), "([^"]*)"(.*)\) -> ', block['terminator'], re.S)
    require(parts, 'Unread assertion: ' + block['terminator'])
    message = parts.group(3)
    values = ranges.split(parts.group(4))[1:]
    if 'pointer' in message or 'null reference' in message:
        return True
    over = re.search(r'`\{\} ([-+*/%]|<<|>>) \{\}`, which would overflow', message)
    if 'by zero' in message or 'divisor of zero' in message:
        local = int(parts.group(2)[1:])
        test = [re.fullmatch(r'Eq\((.*), const 0_\w+\)', d, re.S) for d in ranges.body.defs.get(local, [])
                if isinstance(d, str)]
        divisor = ranges.operand(test[0].group(1)) if len(test) == 1 and test[0] else None
        return bool(divisor) and (divisor[0] > 0 or divisor[1] < 0)
    if message.startswith('index out of bounds'):
        length, index = (ranges.operand(v) for v in values)
        return bool(length and index) and 0 <= index[0] and index[1] < length[0]
    if over and over.group(1) in ('+', '-', '*'):
        pair = re.fullmatch(r'\(_(\d+)\.1: bool\)', parts.group(2))
        kind = ranges.types[int(pair.group(1))].strip('()').split(',')
        exact = ranges.arithmetic({'+': 'Add', '-': 'Sub', '*': 'Mul'}[over.group(1)], ', '.join(values),
                                  block=block['block'])
        if over.group(1) == '-' and exact and exact[0] < 0:
            a, b = (ranges.fixed(v) for v in values)
            if a and b and any((b, a) == (x, y) for x, _, y in ranges.facts(block['block'])):
                exact = 0, max(exact[1], 0)
        limit = whole(kind[0])
        return bool(exact and limit) and limit[0] <= exact[0] and exact[1] <= limit[1]
    if over and over.group(1) in ('/', '%'):
        a, b = (ranges.operand(v) for v in values)
        kind = ranges.kind(re.sub(r'^(copy|move) ', '', values[0]))
        return bool(b) and (b[0] > -1 or b[1] < -1) or bool(a and whole(kind)) and a[0] > whole(kind)[0]
    if message.startswith('attempt to shift'):
        shift = ranges.within(values[0], block['block'])
        typed = [s for s in block['statements'] if re.match(re.escape(parts.group(2)) + r' = Lt\(', s)]
        width = re.search(r'const (\d+)_\w+\)$', typed[0]) if typed else None
        return bool(shift and width) and 0 <= shift[0] and shift[1] < int(width.group(1))
    return False


def number(text, constants):
    """What a named constant holds, also under a name it is exported again by."""
    if text in constants:
        return constants[text]
    module, _, last = text.rpartition('::')
    found = {v for n, v in constants.items() if n.startswith(module + '::') and n.endswith('::' + last)} if module else ()
    return next(iter(found)) if len(found) == 1 else None


def real(text, constants):
    """A float written in the source, or None."""
    text = text.strip().removeprefix('const ')
    if re.fullmatch(r'core::f(32|64)::<impl f\1>::EPSILON', text):
        return 2.0 ** -23 if '32' in text else 2.0 ** -52
    literal = re.fullmatch(r'(-?[\d.]+(?:e[-+]?\d+)?)_?f(?:32|64)', text)
    value = literal.group(1) if literal else number(text, constants)
    return float(value) if value is not None and re.fullmatch(r'-?[\d.]+(e[-+]?\d+)?', value) else None


def bare(text):
    """A place without the borrows it is handed on by."""
    while text.startswith('&*'):
        text = text[2:]
    return text.removeprefix('&')


class Calls:
    """The library functions that can panic, each with what keeps it from doing so."""

    def __init__(self, name, ranges, everything):
        self.name, self.ranges, self.body, self.everything = name, ranges, ranges.body, everything

    def argument(self, block, i):
        return self.body.operand(block['arguments'][i]['value'])

    def makers(self, text):
        """The call a value is made by, through copies of it."""
        for _ in range(9):
            local = re.fullmatch(r'(?:no_retag )?(?:copy|move) _(\d+)', text.strip())
            made = self.body.defs.get(int(local.group(1)), []) if local else []
            if len(made) != 1:
                return None
            if isinstance(made[0], dict):
                return made[0]
            text = made[0]
        return None

    def written(self, text):
        """What a value is a copy of."""
        for _ in range(9):
            local = re.fullmatch(r'(?:copy|move) _(\d+)', text.strip())
            made = self.body.defs.get(int(local.group(1)), []) if local else []
            if len(made) != 1 or isinstance(made[0], dict):
                break
            text = made[0]
        return text

    def quiet(self, first, second):
        """Nothing between these two calls can change a list."""
        after, todo = set(), list(first['successors'])
        while todo:
            number = todo.pop()
            if number in self.body.blocks and number not in after and number not in (first['block'], second['block']):
                after.add(number)
                todo += self.body.blocks[number]['successors']
        between = [self.body.blocks[b] for b in after if self.body.reaches(self.body.blocks[b], second)]
        harmless = ('core::cmp::Ord::', 'core::num::Impl::', 'alloc::vec::Impl::len', 'core::slice::Impl::len')
        return self.body.before(first, second) and not any(
            b['kind'] == 'call' and not (b.get('canonical_callee') or '').startswith(harmless)
            or b['kind'] == 'drop' or any(s.startswith('(*') or s.startswith('((*') for s in b['statements'])
            for b in between)

    def length_of(self, text, listed, block):
        """Whether this value is the length `listed` still has."""
        made = self.makers(text)
        if made:
            return (made.get('canonical_callee') or '') in ('alloc::vec::Impl::len', 'core::slice::Impl::len') and \
                bare(self.argument(made, 0)) == bare(listed) and self.quiet(made, block)
        read = re.fullmatch(r'PtrMetadata\((.*)\)', self.body.operand(text), re.S)
        return bool(read) and bare(read.group(1)) == bare(listed)

    def no_longer(self, text, listed, block):
        """Whether this value is at most the length of `listed`."""
        made = self.makers(text)
        name = (made or {}).get('canonical_callee')
        if name == 'core::cmp::Ord::min':
            return any(self.length_of(a['value'], listed, block) for a in made['arguments'])
        return name == 'core::num::Impl::saturating_sub' and self.length_of(
            made['arguments'][0]['value'], listed, block)

    def positive(self, block):
        divisor = self.ranges.operand(block['arguments'][1]['value'])
        return bool(divisor) and divisor[0] > 0

    def ordered(self, block):
        low, high = (a['value'] for a in block['arguments'][1:])
        if block['canonical_callee'] == 'core::cmp::Ord::clamp':
            low, high = self.ranges.operand(low), self.ranges.operand(high)
            return bool(low and high) and low[1] <= high[0]
        low, high = (real(self.written(x), self.ranges.constants) for x in (low, high))
        return low is not None and high is not None and low <= high

    def inside(self, block):
        """`Vec::remove` behind a comparison with the length of the same list, or of the first
        element where the list has just been found not empty."""
        listed, index = self.argument(block, 0), self.ranges.fixed(block['arguments'][1]['value'])
        if index == 'const 0_usize':
            for number in self.body.dominators[block['block']]:
                switch = self.body.blocks[number]
                asked = self.makers(switch['discriminant']) if switch['kind'] == 'switch' else None
                if asked and asked.get('canonical_callee') == 'alloc::vec::Impl::is_empty' and bare(
                        self.argument(asked, 0)) == bare(listed) and self.quiet(asked, block):
                    no = [b['target'] for b in switch['branches'] if b['value'] == '0']
                    if no and no[0] in self.body.dominators[block['block']] and switch['otherwise'] != no[0] and sum(
                            no[0] in b['successors'] for b in self.body.blocks.values()) == 1:
                        return True
            return False
        return index is not None and any(
            a == index and strict and self.length_of('copy ' + b, listed, block)
            for a, strict, b in self.ranges.facts(block['block']) if b.startswith('_'))

    def front(self, block):
        return self.argument(block, 1) == '0_usize'

    def part(self, block):
        """`drain(..)`, or up to an index that is not past the end."""
        text = block['arguments'][1]['value']
        if text.strip() == 'const std::ops::RangeFull':
            return True
        local = re.fullmatch(r'move _(\d+)', text)
        made = self.body.defs.get(int(local.group(1)), []) if local else []
        if made == ['std::ops::RangeFull']:
            return True
        end = len(made) == 1 and isinstance(made[0], str) and re.fullmatch(
            r'std::ops::RangeTo::<usize> \{ end: (.*) \}', made[0])
        return bool(end) and self.no_longer(end.group(1), self.argument(block, 0), block)

    def upto(self, block):
        return self.no_longer(block['arguments'][1]['value'], self.argument(block, 0), block)

    def slots(self, block):
        """`swap` on an array, both places inside it."""
        size = self.ranges.array(block['arguments'][0]['value'])
        places = [self.ranges.operand(a['value']) for a in block['arguments'][1:]]
        return size is not None and all(x and 0 <= x[0] and x[1] < size for x in places)

    def literal(self, block):
        return all(re.fullmatch(r'const \d+_\w+', a['value']) for a in block['arguments'][-1:])

    def order(self, block):
        """An atomic access with an ordering its kind allows."""
        orders = [self.argument(block, i).rsplit('::', 1)[-1] for i, a in enumerate(block['arguments'])
                  if a['type'].endswith('atomic::Ordering')]
        last = block['canonical_callee'].rsplit('::', 1)[1]
        refused = {'load': ('Release', 'AcqRel'), 'store': ('Acquire', 'AcqRel')}.get(last)
        if refused is None:
            return bool(orders) and orders[-1] in ('Relaxed', 'Acquire', 'SeqCst')
        return bool(orders) and orders[0] in ('Relaxed', 'Acquire', 'Release', 'AcqRel', 'SeqCst') and \
            orders[0] not in refused

    def floats(self, block):
        """Arithmetic through a trait on types that do not overflow."""
        kinds = [re.sub(r"^&('\w+ )?(mut )?|<.*", '', a['type']) for a in block['arguments']]
        operator = block['canonical_callee'].split('::')[-2]
        return all(k in ('f32', 'f64') or k.startswith(('egui::', 'emath::')) or any(
            owner == k.rsplit('::', 1)[-1] for owner, _, _ in self.everything.graph.impls[operator]) for k in kinds)

    def summed(self, block):
        kind = self.ranges.types[block['destination_value']['local']]
        return kind in ('f32', 'f64')

    def compared(self, block):
        """A sort by the total order of the standard library."""
        text = block['arguments'][-1]['value']
        if re.fullmatch(r'const (?:std|core)::f32::<impl f32>::total_cmp', text):
            return True
        closure = [x for x in self.everything.closures_given(self.name, block)]
        return len(closure) == 1 and re.match(
            r'(std::cmp::Ord::cmp|std::f32::<impl f32>::total_cmp|core::f32::<impl f32>::total_cmp)\(',
            closure[0].returned()) is not None

    def leaf(self, block):
        """A thread's own cell, borrowed for a closure that borrows no cell and calls nobody's code."""
        return self.everything.borrows_nothing(self.name, block)

    def held(self, block):
        """The scoped policy is read only where `is_set` has just said there is one."""
        return re.fullmatch(r"fairing_widgets::kernel::_::<impl kernel::POLICY<'static>>::with", self.name) \
            is not None and self.everything.policy_is_set()

    def resumed(self, block):
        """A panic that was caught goes on; none starts here."""
        return self.name == 'fairing::runtime::propagate' and self.argument(block, 0) == 'a1 as Err.0'

    def never(self, block):
        return False


def open_assertions(p, split, closing, constants):
    found = []
    for name, body in sorted(p.bodies.items()):
        ranges = Ranges(body, split, closing, constants[name.split('::')[0]])
        for number, block in sorted(body.blocks.items()):
            if block['kind'] == 'assert' and not assertion(ranges, block):
                found.append((name, number, block))
    return found


class Everything:
    """What a rule needs to know beyond one body."""

    def __init__(self, p, graph):
        self.p, self.graph = p, graph

    def closures_given(self, name, block):
        operand = block.get('operand') or ''
        return [self.p.bodies[self.graph.places[x]] for x in re.findall(r'closure@([^}]*)\}', operand)
                if x in self.graph.places]

    def borrows_nothing(self, name, block):
        handed = block['arguments'][-1]['type'] + (block.get('operand') or '')
        closures = [self.graph.places[x] for x in set(re.findall(r'closure@([^}]*)\}', handed))
                    if x in self.graph.places]
        if not closures:
            # `Vec::pop` itself.
            return 'std::vec::Vec::<' in handed and '::pop}' in handed
        seen, todo = set(), [self.graph.node(c, frozenset()) for c in closures]
        while todo:
            node = todo.pop()
            if node in seen:
                continue
            seen.add(node)
            body = self.p.bodies[node[0]]
            for b in body.blocks.values():
                called = b.get('canonical_callee') or ''
                if b['kind'] == 'call' and ('with_borrow' in called or called.startswith('core::ops::function::')):
                    return False
            todo += [to for to, _, _ in self.graph.out(node)]
        return True

    def policy_is_set(self):
        """Every reading of the scoped policy stands behind the true side of `is_set`."""
        policy, readers = 'fairing_widgets::kernel::_::Impl::', 0
        for body in self.p.bodies.values():
            for block in body.blocks.values():
                if block['kind'] != 'call' or body.callee(block) != policy + 'with':
                    continue
                readers += 1
                guarded = False
                for number in body.dominators[block['block']]:
                    switch = body.blocks[number]
                    if switch['kind'] == 'switch' and switch['otherwise'] in body.dominators[block['block']]:
                        local = re.fullmatch(r'(?:copy|move) _(\d+)', switch['discriminant'])
                        made = body.defs.get(int(local.group(1)), []) if local else []
                        guarded |= len(made) == 1 and isinstance(made[0], dict) and body.callee(
                            made[0]) == policy + 'is_set' and [x['value'] for x in switch['branches']] == ['0']
                if not guarded:
                    return False
        return readers > 0


def findings(p):
    """Each place of the product that may panic, and why nothing shows that it does not."""
    from compiled_bindings import closing, split
    from recursion import Graph
    table = json.loads(CALLS.read_text())
    constants = {d['crate']: d['constants'] | {f"{o['crate']}::{n}": v for o in p.crates for n, v in o['constants'].items()}
                 for d in p.crates}
    everything = Everything(p, Graph(p))
    for name, body in sorted(p.bodies.items()):
        ranges = Ranges(body, split, closing, constants[name.split('::')[0]])
        calls = Calls(name, ranges, everything)
        for _, block in sorted(body.blocks.items()):
            called = block.get('canonical_callee') or ''
            place = f"{name}, {block['location']['file']}:{block['location']['line']}"
            if block['kind'] == 'assert':
                if not assertion(ranges, block) and not only_compiled(p, name):
                    yield re.search(r'"([^"]*)"', block['terminator']).group(1), place
            elif block['kind'] == 'call' and called.split('::')[0] in table['checked']:
                module, last = called.rsplit('::', 1)
                if last in table['returns'].get(module, ()):
                    continue
                rule = table['conditions'].get(called)
                if not rule:
                    yield 'not reviewed: ' + called, place
                elif not getattr(calls, rule)(block):
                    yield called, place


def panics(p):
    """No compiled body of the product panics, given that what the host and egui bring returns."""
    found = sorted(set(findings(p)))
    require(not found, 'A stage may panic: ' + '; '.join(f'{what} in {place}' for what, place in found))


def only_compiled(p, name):
    """A private function of its own name that no compiled body names: rustc runs it for a constant,
    and a panic there is a build error. A closure or a trait's method is reached without its name."""
    body, path = p.bodies[name].body, name.split('::', 1)[1]
    return not body['closure'] and not body['impl_owner'] and body['visibility'] != 'public' and re.fullmatch(
        r'[\w:]+', path) is not None and not any(
        path in b['terminator'] or path in ' '.join(b['statements']) or b.get('canonical_callee') == body['canonical_id']
        for other in p.bodies.values() for b in other.blocks.values())

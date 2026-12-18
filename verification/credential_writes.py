"""Check every path into a CredentialAdmin mutation in the compiled operation loop.

Each variant starts with a fresh symbolic environment. The sole-predecessor
condition on every step (including unwind edges) makes the successful trace
necessary on every iteration. Unknown transformations fail closed.
"""
import re
from collections import defaultdict
from validation import require

OWNER = 'fairing::access::Access::apply_admin'
ADMIN = 'fairing::access::auth::CredentialAdmin'
GUARD = "access::CredentialGuard::<'_>::"
PROOF = 'credential-guarded-write'
# variant, method, required successful checks, arguments after receiver
OPS = (
    ('SetSecret', 'set_secret', ('allows', 'in_scope'), ('id', 'credential')),
    ('SetLevel', 'set_level', ('allows', 'in_scope', 'fits'), ('id', 'level')),
    ('Add', 'add', ('allows', 'fits'), ('id', 'level', 'credential')),
    ('Remove', 'remove', ('allows', 'in_scope'), ('id',)),
)


def unique(items, what):
    items = list(items)
    require(len(items) == 1, 'Expected one ' + what)
    return items[0]


def args(block):
    values = []
    for arg, fact in zip(block['arguments'], block['argument_values'], strict=True):
        if fact['kind'] == 'constant':
            value = fact['literal']
            require(arg['value'] == value, 'Changed constant')
        else:
            require(fact['kind'] == 'place' and not fact['projections'], 'Projected argument')
            value = '_' + str(fact['local'])
            require(arg['value'] in ('copy ' + value, 'move ' + value), 'Changed operand')
        values.append(value)
    return values


def dest(block):
    place = block['destination_value']
    require(place['kind'] == 'place' and not place['projections'], 'Projected result')
    return '_' + str(place['local'])


def check(body):
    blocks = body['blocks']
    pred = defaultdict(list)
    for i, b in enumerate(blocks):
        require(b['block'] == i, 'Broken MIR index')
        for j in b['successors']:
            pred[j].append(i)

    def follow(b, edge=0):
        n = b['successors'][edge]
        require(n != 0 and pred[n] == [b['block']] and not blocks[n]['cleanup'],
                'Alternative entry into credential operation')
        return blocks[n]

    def one_call(name):
        return unique((b for b in blocks if b.get('canonical_callee') == name), name)

    def local(ty):
        return '_' + str(unique((l['local'] for l in body['locals'] if l['type'] == ty), ty))

    guard = local("access::CredentialGuard<'_>")
    admin = local('&mut dyn access::auth::CredentialAdmin')
    listing = one_call(ADMIN + '::list')
    entries = dest(listing)
    require(listing['statements'] == [args(listing)[0] + ' = &(*' + admin + ')'],
            'Wrong credential listing receiver')
    # No other definition or mutable borrow of the three roots. Rust
    # initialization rules then bind the list to the same administrator.
    for root, pattern in ((guard, r"access::CredentialGuard::<'_> \{.*\}"),
                          (admin, r'move \(\(_\d+ as Some\).0: &mut dyn access::auth::CredentialAdmin\)'),
                          (entries, None)):
        uses = [s for b in blocks for s in b['statements']
                if re.search(r'(?<!\w)' + root + r'\b', s) and not s.endswith(' = &' + root)
                and not (root == admin and s.endswith(' = &(*' + admin + ')'))]
        writes = [b['block'] for b in blocks if b['kind'] == 'call' and
                  b['destination_value'].get('local') == int(root[1:])]
        if pattern:
            require(not writes and re.fullmatch(root + ' = ' + pattern, unique(uses, root)),
                    'Changed credential root')
        else:
            require(not uses and writes == [listing['block']], 'Changed listing')

    iterator = one_call('core::iter::traits::iterator::Iterator::next')
    some = follow(iterator)
    require(some['kind'] == 'switch' and len(some['statements']) == 1 and
            some['statements'][0].endswith(' = discriminant(' + dest(iterator) + ')'),
            'Expected fresh operation')
    dispatch = follow(some, 1)
    op = local('access::CredentialOp')
    require(dispatch['kind'] == 'switch' and len(dispatch['statements']) == 2 and
            dispatch['statements'][0] == f'{op} = move (({dest(iterator)} as Some).0: access::CredentialOp)'
            and dispatch['statements'][1].endswith(f' = discriminant({op})'), 'Wrong operation')
    for branch, labels in ((some, ['0', '1', 'otherwise']), (dispatch, ['0','1','2','3','otherwise'])):
        discr = branch['statements'][-1].split(' = ')[0]
        arms = ', '.join(f'{label}: bb{n}' for label, n in zip(labels, branch['successors'], strict=True))
        require(branch['terminator'] == f'switchInt(move {discr}) -> [{arms}]', 'Wrong dispatch')

    sites = {}
    for index, (variant, method, checks, payload) in enumerate(OPS):
        b = follow(dispatch, index)
        env = {guard: 'guard', entries: 'entries', admin: 'admin'}
        fields = ['id'] + (['level'] if 'level' in payload else []) + (
            ['secret'] if 'credential' in payload else [])
        gate = f'const "settings.credentials.{method}"'
        expected = {'allows': ['&guard', gate], 'fits': ['&guard', 'level'],
                    'in_scope': ['&guard', 'listing', 'id']}
        passed = []
        path = []
        while True:
            require(b['kind'] == 'call' and b['block'] not in path, 'Missing credential operation')
            path.append(b['block'])
            for s in b['statements']:
                lhs, _, rhs = s.partition(' = ')
                require(re.fullmatch(r'_\d+', lhs) and lhs not in env, 'Credential reassignment')
                field = re.fullmatch(r'(?:copy|move) \(\(' + op + ' as ' + variant +
                                     r'\)\.(\d+): [^)]*\)', rhs)
                if field:
                    require(len(path) == 1 and int(field[1]) < len(fields), 'Wrong variant field')
                    env[lhs] = fields[int(field[1])]
                elif rhs in ('const true', 'const false'):
                    require(body['locals'][int(lhs[1:])]['type'] == 'bool', 'Unexpected drop flag')
                elif rhs.startswith('&') and rhs[1:] in env:
                    env[lhs] = '&' + env[rhs[1:]]
                elif rhs.startswith('move ') and env.get(rhs[5:]) == 'secret':
                    env[lhs] = 'secret'
                else:
                    require(False, 'Unexpected credential transformation: ' + s)
            argv = [env.get(a, a) for a in args(b)]
            name = b['callee']
            out = dest(b)
            require(out not in env, 'Overwritten credential value')
            if name == 'std::ops::Deref::deref':
                require(argv in (['&id'], ['&entries']), 'Unexpected dereference')
                env[out] = 'id' if argv == ['&id'] else 'listing'
            elif name == 'access::NoteLine::new':
                require(not passed and argv[1:] == ['id'] and argv[0].startswith('const "'),
                        'Unexpected note')
            elif name == 'access::Secret::into_credential':
                require(argv == ['secret', 'id'] and tuple(passed) == checks, 'Wrong secret binding')
                env[out] = 'credential'
            elif name.startswith(GUARD):
                test = name.removeprefix(GUARD)
                require(len(passed) < len(checks) and test == checks[len(passed)]
                        and argv == expected[test], 'Wrong guard or arguments: ' + method)
                branch = follow(b)
                require(branch['kind'] == 'switch' and not branch['statements'] and
                        len(branch['successors']) == 2, 'Unchecked guard')
                no, yes = branch['successors']
                require(no != yes and branch['terminator'] ==
                        f'switchInt(move {out}) -> [0: bb{no}, otherwise: bb{yes}]',
                        'Ignored or inverted guard')
                passed.append(test)
                b = follow(branch, 1)
                continue
            else:
                target = ADMIN + '::' + method
                require(b['canonical_callee'] == target and b['canonical_trait'] == ADMIN
                        and b['local_protocol'] and b == one_call(target)
                        and tuple(passed) == checks and argv == ['admin', *payload],
                        'Unbound credential mutation: ' + method)
                sites[b['block'], target] = dict(checks=list(checks), gate=gate, path=path)
                break
            b = follow(b)
    return sites


def partition(profile, bodies, gaps):
    if profile == 'minimal':
        require(OWNER not in bodies, 'Review newly enabled credential administration')
        return gaps, []
    sites = check(bodies[OWNER])
    pending, evidence = [], []
    for gap in gaps:
        site = (gap.get('block'), gap.get('callee'))
        if gap.get('body') == OWNER and gap['kind'] == 'service-or-auth-protocol' and site in sites:
            evidence.append(dict(gap, proof=PROOF, **sites.pop(site)))
        else:
            pending.append(gap)
    require(not sites, 'Missing credential call obligation')
    return pending, evidence

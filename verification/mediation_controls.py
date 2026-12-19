#!/usr/bin/env python3
"""Compile real Rust fixtures and require independent SAT/UNSAT mediation outcomes."""
import json
import os
from pathlib import Path
import subprocess

import install
from validation import require
import mediation as m

def main():
    dest=m.OUT/'fixture';dest.mkdir(parents=True,exist_ok=True)
    channel=install.PINS['kani_toolchain']
    sysroot=Path(subprocess.check_output(['rustup','run',channel,'rustc','--print','sysroot'],text=True).strip())
    env=dict(os.environ,FAIRING_MEDIATION_OUTPUT=str(dest),LD_LIBRARY_PATH=os.pathsep.join([str(sysroot/'lib'),str(sysroot/'lib/rustlib/x86_64-unknown-linux-gnu/lib')]))
    command=[str(m.OUT/'driver'),str(sysroot/'bin/rustc'),'--crate-name','fairing','--crate-type','lib',str(m.ROOT/'verification/fixtures/mediation.rs'),'--emit','metadata','-o',str(dest/'fixture.rmeta')]
    with (dest/'compiler.log').open('w') as log:subprocess.run(command,env=env,cwd=m.ROOT,stdout=log,stderr=subprocess.STDOUT,check=True)
    # No partner crate in this standalone fixture. Its empty inventory is explicit.
    (dest/'fairing_widgets.json').write_text(json.dumps({'crate':'fairing_widgets','mir_keys':0,'skipped_non_functions':[],'bodies':[]})+'\n')
    receipt={'inputs':m.source_hashes(),'profile':'fixture','inventories':{n:m.digest(dest/(n+'.json')) for n in m.CRATES}}
    (dest/'input-receipt.json').write_text(json.dumps(receipt)+'\n')
    graph=m.graph('fixture')
    bodies,nodes,edges,_,sites,_,_,unsupported,_=graph
    require(not unsupported, 'Assurance condition failed: not unsupported')
    results=[]
    for name,expected in [('guarded_only','unsat'),('direct_bypass','sat'),('bypass_after_a_guard','sat'),('pointer_bypass','sat'),('virtual_bypass','sat'),('unreachable_callback','unsat')]:
        root=('fairing::'+name,0)
        require(root in nodes, 'Compiler omitted fixture body '+name)
        result=m.solve('fixture',name,[root],nodes,edges,sites)
        require(result['solver']==expected, (name,result['solver'],expected))
        results.append({'case':name,'expected':expected,'actual':result['solver']})
    import effect_gate as gate
    gaps = gate.obligations(graph, [])
    pending, calculations = gate.classify_calls(graph, gaps, [])
    def proved(proof): return sorted(g['body'] for g in calculations if g['proof'] == proof)
    require(proved('read-only-mir') == ['fairing::duration_value', 'fairing::float_value', 'fairing::local_math'],
            'Read-only proof must accept the pure helper and reject all effectful variants')
    # A closure written in the caller is a call of known product code. It is
    # not a calculation, and what it does is still collected at its own site.
    require(proved(gate.LOCAL_CALL) == ['fairing::callback_math', 'fairing::carries_function', 'fairing::external_math',
                                        'fairing::float_with_write', 'fairing::shared_mutation'],
            'A call of a local closure was mislabelled')
    require(any(g['kind']=='unresolved-dispatch' and g.get('body')=='fairing::callback_math::{closure#0}'
                for g in pending), 'A callback inside a local closure disappeared')
    for name in ('mutating_math', 'foreign_closure', 'bypass_after_a_guard'):
        require(any(g.get('body')=='fairing::'+name for g in pending), 'Lost effect in '+name)
    require(any(g.get('kind')=='system-call' and g.get('body')=='fairing::effect_helper'
                for g in pending), 'A nested system call disappeared')
    results.append({'case':'calculation-and-nested-effects','actual':'distinguished'})
    # A product trait call is credited only when it names one compiled body, when
    # every implementation is local and compiled, or when it hands over values only.
    sealed = 'fairing::sealed::Closed'
    def trait_calls(closed):
        left, credited = gate.classify_calls(graph, gaps, [], closed)
        return ({g['body']: g['proof'] for g in credited if g['proof'] in (gate.IMPL_CALL, gate.CLOSED_CALL, gate.VALUE_CALL)},
                {g.get('body') for g in left})
    credited, left = trait_calls({sealed: 1})
    require(credited == {'fairing::resolved_call': gate.IMPL_CALL, 'fairing::closed_dispatch': gate.CLOSED_CALL,
                         'fairing::value_call': gate.VALUE_CALL}, ('Product trait calls mislabelled', credited))
    require({'fairing::reference_call', 'fairing::virtual_bypass'} <= left, 'A trait call that hands over a reference disappeared')
    for closed in ({}, {sealed: 2}):
        # An open trait, or an implementation without a compiled body, leaves the dispatch open.
        credited, left = trait_calls(closed)
        require('fairing::closed_dispatch' in left and 'fairing::closed_dispatch' not in credited,
                'A dispatch with an unknown implementation was credited')
    results.append({'case':'product-trait-calls','actual':'distinguished'})
    # Receipt integrity must reject inventories whose contents/counts are altered.
    path=dest/'fairing.json';original=path.read_bytes();path.write_bytes(original+b' ')
    rejected=False
    try:m.graph('fixture')
    except AssertionError:rejected=True
    finally:path.write_bytes(original)
    require(rejected, 'Modified compiler inventory was silently accepted')
    results.append({'case':'tampered-compiler-inventory','actual':'rejected'})
    receipt_path=dest/'input-receipt.json';original_receipt=receipt_path.read_bytes()
    stale=json.loads(original_receipt);first=next(iter(stale['inputs']));stale['inputs'][first]='0'*64
    receipt_path.write_text(json.dumps(stale)+'\n');rejected=False
    try:m.graph('fixture')
    except AssertionError:rejected=True
    finally:receipt_path.write_bytes(original_receipt)
    require(rejected, 'Stale source receipt was silently accepted')
    results.append({'case':'stale-source-inventory','actual':'rejected'})
    (dest/'controls.json').write_text(json.dumps(results,indent=2)+'\n')
    print(json.dumps(results,indent=2))

if __name__=='__main__':main()

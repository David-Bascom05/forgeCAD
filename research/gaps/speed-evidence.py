#!/usr/bin/env python3
# research/gaps/speed-gate.md: per gate line, main's and the branch's exact callgrind counts (the
# gate's settings: fixedrandom.so, env -i, taskset, setarch -R, --toggle-collect=BIN::main) and the
# calls into each forge function, to show a rise is inlining or placement only. Binaries: the
# gate's own, both built from /tmp/forge-gate-src (RUSTFLAGS=-C target-cpu=x86-64-v2), copied to
# /tmp/claude-0/gb/{main,br}-{benchparts,regen1}; usage: speed-evidence.py 'KEY|BIN|ARGS' ..
# Per gate line: callgrind (gate's exact settings) of main and branch; call counts per callee and
# inclusive cost per function, to show a delta that is inlining/outlining only.
import re, subprocess, sys, collections, os
G='/tmp/claude-0/g'
def run(side, binname, args, out):
    env='env -i PATH=/usr/bin:/bin HOME=/tmp LD_PRELOAD=%s/fixedrandom.so FORGE_BENCH_PARTS=/home/user/forgeCAD-3d/interface/forge-lang/parts/bench TMPDIR=%s/tmp FORGECAD_CACHE=off'%(G,G)
    cmd='cd / && %s taskset -c 0 setarch -R valgrind --fair-sched=yes --tool=callgrind --cache-sim=no --callgrind-out-file=%s --toggle-collect=%s::main /tmp/claude-0/gb/%s-%s %s'%(env,out,binname,side,binname,args)
    r=subprocess.run(cmd,shell=True,capture_output=True,text=True)
    m=re.search(r'Collected : (\d+)',r.stderr); return int(m.group(1))
def parse(path):
    names={}; calls=collections.Counter(); fn=None; cfn=None
    for line in open(path):
        m=re.match(r'(c?fn)=\((\d+)\)(?: (.*))?',line.strip())
        if m:
            k,i,n=m.groups()
            if n: names[i]=n
            if k=='fn': fn=names.get(i)
            else: cfn=names.get(i)
            continue
        m=re.match(r'calls=(\d+)',line)
        if m and cfn: calls[cfn]+=int(m.group(1))
    return calls
def norm(n):
    # monomorphisation and LLVM's identical-code folding rename, they do not change the work
    n=re.sub(r'::<[^>]*>.*','',n); n=re.sub(r"'\d+",'',n); n=re.sub(r'\{closure#\d+\}','{closure}',n)
    return n
lines=[l.split('|') for l in sys.argv[1:]]
for key,binname,args in lines:
    o={}
    for s in ('main','br'):
        o[s]=run(s,binname,args,'%s/gev-%s-%s.out'%('/tmp/claude-0/gb',key.replace(' ','_'),s))
    cm=parse('/tmp/claude-0/gb/gev-%s-main.out'%key.replace(' ','_')); cb=parse('/tmp/claude-0/gb/gev-%s-br.out'%key.replace(' ','_'))
    alloc=['malloc','free','realloc','calloc']
    adiff={a:sum(v for k,v in cb.items() if k.endswith(a))-sum(v for k,v in cm.items() if k.endswith(a)) for a in alloc}
    # calls into forge code, by normalized callee, both sides
    fm=collections.Counter(); fb=collections.Counter()
    for c,v in cm.items():
        if 'forge_' in c: fm[norm(c)]+=v
    for c,v in cb.items():
        if 'forge_' in c: fb[norm(c)]+=v
    keys=set(fm)|set(fb)
    diff=[(k,fm[k],fb[k]) for k in keys if fm[k]!=fb[k]]
    d=o['br']-o['main']
    print(f"{key}: main {o['main']} branch {o['br']} {d:+d} ({d*100/o['main']:+.4f}%); alloc call deltas {adiff}; forge callees {len(keys)}, with different call counts {len(diff)}")
    for k,a,b in sorted(diff,key=lambda x:-abs(x[2]-x[1]))[:6]:
        print(f"    {b-a:+d} calls  {k[:110]}  (main {a}, branch {b})")

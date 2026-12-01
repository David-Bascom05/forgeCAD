#!/usr/bin/env python3
# research/gaps/rendering-speed.md: per electronics `open` line, main's and #111's exact callgrind
# profiles (opencount.sh keeps them as main.LINE.cg and b.LINE.cg) compared by calls:
#   - every callee whose total call count differs, and functions called on one side only;
#   - totals that show the work is the same (allocations, memcmp, the DRC's geometry calls);
#   - pcb::spacing::inspect's callees and their counts, each side.
# usage: cgcheck.py DIR LINE..   (DIR holds main.LINE.cg and b.LINE.cg)
import collections, re, sys

def edges(path):
    names = {}; e = collections.Counter(); self_ = collections.Counter(); cur = pend = None
    def nm(tok):
        m = re.match(r"\((\d+)\)(?: (.*))?", tok)
        if not m: return tok
        if m.group(2): names[m.group(1)] = m.group(2)
        return names[m.group(1)]
    after_calls = False
    for l in open(path, errors="replace"):
        l = l.rstrip("\n")
        if l.startswith("fn="): cur = nm(l[3:]); after_calls = False
        elif l.startswith("cfn="): pend = nm(l[4:])
        elif l.startswith("calls="): e[(cur, pend)] += int(l[6:].split()[0]); after_calls = True
        elif l and (l[0].isdigit() or l[0] in "+-*"):
            parts = l.split()
            if after_calls: after_calls = False   # the call's inclusive cost line
            elif len(parts) >= 2: self_[cur] += int(parts[1])
    return e, self_

d = sys.argv[1]
for k in sys.argv[2:]:
    (a, sa), (b, sb) = edges(f"{d}/main.{k}.cg"), edges(f"{d}/b.{k}.cg")
    ca, cb = collections.Counter(), collections.Counter()
    for (c, f), n in a.items(): ca[f] += n
    for (c, f), n in b.items(): cb[f] += n
    print(f"== {k} open: self Ir main {sum(sa.values()):,}, #111 {sum(sb.values()):,}")
    same = sum(1 for f in ca if cb.get(f) == ca[f])
    print(f"called functions: main {len(ca)}, #111 {len(cb)}, same count {same}")
    print("call count differs:")
    for f in sorted(set(ca) & set(cb), key=lambda f: -abs(cb[f] - ca[f])):
        if ca[f] != cb[f]: print(f"  {ca[f]:>10,} -> {cb[f]:>10,}  {f[:140]}")
    for side, x, y in (("main", ca, cb), ("#111", cb, ca)):
        print(f"called on {side} only:")
        for f in sorted((f for f in x if f not in y), key=lambda f: -x[f]): print(f"  {x[f]:>10,}  {f[:140]}")
    tot = lambda c, p: sum(n for f, n in c.items() if p in f)
    print("totals (main, #111):")
    for p in ["malloc", "_int_free", "__rust_alloc", "__rust_dealloc", "__rust_realloc", "memcmp",
              "Expr>>::remove", "Hasher>::write", "Shape>::near", "Shape>::within",
              "Board>::copper", "driftsort_main"]:
        print(f"  {tot(ca, p):>12,} {tot(cb, p):>12,}  {p}")
    ins = lambda e: sorted((f, n) for (c, f), n in e.items() if c.endswith("pcb::spacing::inspect"))
    print(f"pcb::spacing::inspect: callees and counts identical: {ins(a) == ins(b)}; "
          f"self Ir {sa['forge_lang::pcb::spacing::inspect'] if 'forge_lang::pcb::spacing::inspect' in sa else '?'}")
    big = sorted(((sb[f] - sa[f], f) for f in set(sa) | set(sb)), key=lambda t: -abs(t[0]))[:12]
    print("largest self-cost moves:")
    for dlt, f in big: print(f"  {dlt:>+12,}  {sa[f]:>13,} -> {sb[f]:>13,}  {f[:110]}")
    print()

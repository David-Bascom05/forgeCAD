#!/usr/bin/env python3
"""Fillet removal against an exact oracle, over .fg parts.

For each part with fillet features: Simplify the part with `--fillets R`, and Simplify the same
part with its fillet features deleted (the features nothing later refers to), with the same rule.
Removing the fillets must give what never making them gives: the same volume (to 1e-7 of the
part's) and the same number of faces. Counted per part:

  right    both simplify, no group refused, same volume (the report's 0.05 mm3 rounding) and faces
  differs  they differ: either a wrong removal (must be 0, each one inspected) or an oracle that
           does not hold (a later feature, a cut or a shell, acts on the fillet's faces)
  none     nothing was removed and the two differ: the oracle does not hold
  partial  some removed, the rest left in place unrecognized (more faces, less material)
  refused  some blend group was refused by name (the part keeps it)
  skipped  the variant without fillets does not build, or the source does not

Usage: fillet_oracle.py FORGECAD R FILE.fg.. [--json OUT] [--kind chamfer]
(--kind chamfer: the same for chamfer features and `--chamfers R`.)
"""
import json, os, re, subprocess, sys, tempfile, time

def run(exe, args, cwd):
    t = time.time()
    p = subprocess.run([exe] + args + ["--json"], cwd=cwd, capture_output=True, text=True)
    try:
        j = json.loads(p.stdout)
    except ValueError:
        j = {"ok": False, "error": p.stdout[-300:] + p.stderr[-300:]}
    return j, time.time() - t

def volume(exe, path, cwd):
    j, _ = run(exe, ["build", path], cwd)
    part = j.get("part") or {}
    return part.get("volume")

KIND = "fillet"
FLAG = {
    "fillet": ["--fillets"],
    "chamfer": ["--chamfers"],
    # every hole rule: holes are deleted whole, with what was patterned from them
    "hole": ["--holes", "--blind-holes", "--counterbores", "--countersinks"],
}

def simplified(exe, src, radius, cwd):
    """Simplify into a scratch document and build it: the result's own volume and face count."""
    d = tempfile.mkdtemp(prefix="oracle-")
    doc = os.path.join(d, "out.fg")
    t = time.time()
    j, _ = run(exe, ["simplify", "create", src] + [w for f in FLAG[KIND] for w in (f, radius)] + ["-o", doc], cwd)
    dt = time.time() - t
    if not j.get("ok"):
        return j, None, dt
    b, _ = run(exe, ["build", doc], d)
    part = b.get("part") or {}
    return j, (part.get("volume"), part.get("faces")), dt

def without_fillets(text):
    lines = text.split("\n")
    names = [(i, m.group(1)) for i, l in enumerate(lines) if (m := re.match(r"\s*(\w+)\s*=\s*%s\(" % KIND, l))]
    keep = set(range(len(lines)))
    if KIND == "hole":
        # holes go whole, and every later line made from them (their patterns), transitively
        gone = set()
        for i, l in enumerate(lines):
            m = re.match(r"\s*(\w+)\s*=", l)
            if m and (re.match(r"\s*\w+\s*=\s*hole\(", l) or any(re.search(r"\b%s\b" % g, l) for g in gone)):
                gone.add(m.group(1)); keep.discard(i)
        return "\n".join(lines[k] for k in sorted(keep)), len(names)
    for i, name in names:
        later = "\n".join(lines[i + 1:])
        if not re.search(r"\b%s\b" % re.escape(name), later):
            keep.discard(i)
    return "\n".join(lines[k] for k in sorted(keep)), len(names)

def main():
    global KIND
    exe, radius, files = sys.argv[1], sys.argv[2], sys.argv[3:]
    if "--kind" in files:
        k = files.index("--kind"); KIND = files[k + 1]; files = files[:k] + files[k + 2:]
    out = None
    if "--json" in files:
        k = files.index("--json"); out = files[k + 1]; files = files[:k] + files[k + 2:]
    rows = []
    for f in files:
        text = open(f).read()
        if KIND + "(" not in text:
            continue
        cwd = os.path.dirname(os.path.abspath(f))
        variant, n = without_fillets(text)
        fd, vpath = tempfile.mkstemp(suffix=".fg", dir=cwd, prefix=".oracle-")
        os.write(fd, variant.encode()); os.close(fd)
        try:
            a, ra, ta = simplified(exe, os.path.abspath(f), radius, cwd)
            b, rb, _ = simplified(exe, vpath, radius, cwd)
            row = {"file": f, "fillet_features": n, "seconds": round(ta, 3)}
            if not a.get("ok") or not b.get("ok") or not ra or not rb or ra[0] is None or rb[0] is None:
                row["label"] = "skipped"
                row["why"] = (a.get("error") or b.get("error") or "no result")[:200]
            else:
                word = {"hole": ("fill", "hole", "bore", "counter")}.get(KIND, (KIND,))
                acts = [c for c in a["changes"] if any(w in c["action"] for w in word) and c["action"] != "include"]
                row["removed"] = sum(1 for c in acts if c["action"].startswith(("remove", "fill")))
                row["refused"] = [c["why"] for c in acts if c["action"].startswith("refuse")]
                row["kept"] = sum(1 for c in acts if c["action"].startswith("keep"))
                row["result"] = (ra, rb)
                close = abs(ra[0] - rb[0]) <= 1e-6 * max(1.0, abs(rb[0])) + 0.051
                if row["refused"]:
                    row["label"] = "refused"
                elif ra[1] == rb[1] and close:
                    row["label"] = "right"
                elif row["removed"] == 0:
                    row["label"] = "none"
                elif ra[1] > rb[1] and ra[0] < rb[0]:
                    # details left in place (not recognized): more faces, less material
                    row["label"] = "partial"
                else:
                    row["label"] = "differs"
            rows.append(row)
            print(json.dumps(row)[:400], flush=True)
        finally:
            os.unlink(vpath)
    tally = {}
    for r in rows:
        tally[r["label"]] = tally.get(r["label"], 0) + 1
    print(json.dumps(tally))
    if out:
        json.dump(rows, open(out, "w"), indent=1)

main()

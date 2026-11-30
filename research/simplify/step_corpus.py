#!/usr/bin/env python3
"""Simplify over STEP parts, with OCCT's defeaturing as an outside oracle.

For each STEP file: `simplify preview F RULES --faces` (timed), then `simplify create` and a build
of the result for its volume. Where details were removed, OCCT (a separate process: this script
run under a Python with OCP) reads the same STEP, finds the removed faces by the points the
preview reports, removes them with BRepAlgoAPI_Defeaturing, and its volume is compared. Labels:

  right     removed, valid, and OCCT's change in volume is ours (1e-6 of the part's)
  occt-off  removed and valid; OCCT's result is invalid, fails, or differs (inspected by hand)
  refused   something within the limits was refused by name (and nothing was wrong)
  none      nothing within the limits was recognized
  error     the source did not import or Simplify failed outright (read the message)

Usage: PYTHON_WITH_OCP step_corpus.py FORGECAD "RULES" OUT.jsonl FILE.step..
No dataset file belongs in the repository: stage them outside it.
"""
import json, os, shlex, subprocess, sys, tempfile, time

def forge(exe, args, cwd):
    p = subprocess.run([exe] + args + ["--json"], cwd=cwd, capture_output=True, text=True, timeout=600)
    try:
        return json.loads(p.stdout)
    except ValueError:
        return {"ok": False, "error": (p.stdout + p.stderr)[-400:]}

def occt(path, points):
    """Volume of the STEP's solid, and of it with the faces nearest each point removed."""
    from OCP.STEPControl import STEPControl_Reader
    from OCP.BRepAlgoAPI import BRepAlgoAPI_Defeaturing
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopAbs import TopAbs_FACE, TopAbs_SOLID
    from OCP.TopoDS import TopoDS
    from OCP.BRepExtrema import BRepExtrema_DistShapeShape
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeVertex
    from OCP.gp import gp_Pnt
    from OCP.GProp import GProp_GProps
    from OCP.BRepGProp import BRepGProp
    from OCP.BRepCheck import BRepCheck_Analyzer
    r = STEPControl_Reader()
    if r.ReadFile(path) != 1:
        return {"occt": "unreadable"}
    r.TransferRoots()
    shape = r.OneShape()
    solids = []
    ex = TopExp_Explorer(shape, TopAbs_SOLID)
    while ex.More():
        solids.append(ex.Current()); ex.Next()
    if not solids:
        return {"occt": "no solid"}
    def vol(s):
        g = GProp_GProps(); BRepGProp.VolumeProperties_s(s, g); return g.Mass()
    faces = []  # (solid, face)
    for k, solid in enumerate(solids):
        ex = TopExp_Explorer(solid, TopAbs_FACE)
        while ex.More():
            faces.append((k, TopoDS.Face(ex.Current()))); ex.Next()
    pick = {}
    for p in points:
        v = BRepBuilderAPI_MakeVertex(gp_Pnt(*p)).Vertex()
        # the report keeps 5 significant digits: the nearest face within that rounding, clearly
        # nearer than any other
        slack = max(0.02, 2e-4 * max(abs(x) for x in p))
        near = []
        for k, (solid, f) in enumerate(faces):
            d = BRepExtrema_DistShapeShape(v, f)
            if d.IsDone() and d.Value() <= slack:
                near.append((d.Value(), k))
        near.sort()
        if not near or (len(near) > 1 and near[1][0] < near[0][0] + slack / 4):
            return {"occt": "face not found" if not near else "face ambiguous"}
        pick.setdefault(faces[near[0][1]][0], set()).add(near[0][1])
    volume0 = sum(vol(s) for s in solids)
    volume, valid = 0.0, True
    for k, solid in enumerate(solids):
        if k not in pick:
            volume += vol(solid)
            continue
        df = BRepAlgoAPI_Defeaturing()
        df.SetShape(solid)
        for i in sorted(pick[k]):
            df.AddFaceToRemove(faces[i][1])
        df.SetRunParallel(False)
        df.Build()
        if not df.IsDone():
            return {"occt": "refused", "volume0": volume0}
        out = df.Shape()
        valid &= BRepCheck_Analyzer(out).IsValid()
        volume += vol(out)
    return {"occt": "done", "valid": valid, "volume0": volume0, "volume": volume}

def main():
    exe, rules, out, files = sys.argv[1], shlex.split(sys.argv[2]), sys.argv[3], sys.argv[4:]
    sink = open(out, "a")
    for f in files:
        f = os.path.abspath(f)
        row = {"file": os.path.basename(f)}
        t = time.time()
        pre = forge(exe, ["simplify", "preview", f] + rules + ["--faces"], os.path.dirname(f))
        row["seconds"] = round(time.time() - t, 3)
        if not pre.get("ok"):
            row["label"] = "error"; row["why"] = str(pre.get("error"))[:300]
        else:
            ch = [c for c in pre["changes"] if c["action"] not in ("include",)]
            row["actions"] = {}
            for c in ch:
                row["actions"][c["action"]] = row["actions"].get(c["action"], 0) + 1
            # each changed part's exact change in volume (the report's include entries)
            row["change"] = sum(c.get("volume_mm3") or 0 for c in pre["changes"] if c["action"] == "include")
            removed = [c for c in ch if c["action"].startswith(("remove", "fill"))]
            refused = [c for c in ch if c["action"].startswith("refuse")]
            row["removed"] = len(removed); row["refused"] = len(refused)
            row["kept"] = sum(1 for c in ch if c["action"].startswith("keep"))
            row["why"] = sorted({(c.get("why") or "")[:60] for c in refused})
            if not removed:
                row["label"] = "refused" if refused else "none"
            else:
                d = tempfile.mkdtemp(prefix="stepcorpus-")
                made = forge(exe, ["simplify", "create", f] + rules + ["-o", os.path.join(d, "out.fg")], d)
                built = forge(exe, ["build", os.path.join(d, "out.fg")], d) if made.get("ok") else {}
                ours = (built.get("part") or {}).get("volume")
                row["ours"] = ours
                # the volume the removals account for, from the preview
                row["accounted"] = sum(c.get("volume_mm3") or 0 for c in removed)
                at = {x["face"]: x["at"] for x in pre["source_faces"]}
                points = [at[n] for c in removed for n in c["faces"] if at.get(n)]
                try:
                    o = occt(f, points)
                except Exception as e:
                    o = {"occt": "exception " + str(e)[:80]}
                row.update(o)
                if ours is None:
                    row["label"] = "error"; row["why"] = str(made.get("error") or built)[:300]
                elif o.get("occt") == "done" and o.get("valid") and abs((o["volume"] - o["volume0"]) - row["change"]) <= 1e-6 * abs(o["volume0"]) + 1e-6:
                    row["label"] = "right"
                else:
                    row["label"] = "occt-off"
                if refused and row["label"] == "right":
                    row["label"] = "right+refused"
        sink.write(json.dumps(row) + "\n"); sink.flush()
        print(json.dumps(row)[:300], flush=True)

main()

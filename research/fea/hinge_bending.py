"""Run the exported folded-sheet fixtures in an independently installed CalculiX under mesh refinement."""
import argparse
import math
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
STUDIES = ROOT / "examples/structural"
FIXTURES = {
    "hinge": ("rack_hinge_shell_study.fg", "../rack18u/panels/hinge_bracket.fg", "CUT_bore_cut", "CUT_screws"),
    "channel": ("slotted_channel_study.fg", "slotted_channel.fg", "CUT_service_cut", "CUT_mount_cut"),
}


def check_case(deck, loaded, fixed, total):
    nodes, rim = {}, []
    applied = {}
    supports = []
    section = ""
    for line in deck.splitlines():
        if line.startswith("*"):
            section = line
        elif section == "*CLOAD":
            v, dof, value = line.split(",")
            if int(dof) != 3 or int(v) in applied:
                raise ValueError(f"unexpected load card {line}")
            applied[int(v)] = float(value)
        elif section == "*BOUNDARY":
            supports.append([s.strip() for s in line.split(",")])
        elif section == "*NODE":
            i, x, y, z = line.split(",")
            nodes[int(i)] = (float(x), float(y), float(z))
        elif section == f"*NSET, NSET={loaded}":
            rim.extend(map(int, line.split(",")))
    if len(rim) < 3 or len(set(rim)) != len(rim):
        raise ValueError("missing or repeated loaded rim nodes")
    chords = [math.dist(nodes[v], nodes[rim[(i+1) % len(rim)]]) for i, v in enumerate(rim)]
    perimeter = sum(chords)
    # Uniform line traction on the polygonal rim. Half of each edge's load goes to either end.
    weights = {v: (chords[i-1] + chords[i]) / (2 * perimeter) for i, v in enumerate(rim)}
    if supports != [[fixed, "1", "3"]] or applied.keys() != weights.keys():
        raise ValueError("exported restraints or loaded rim differ from the authored case")
    for v, w in weights.items():
        if not math.isclose(applied[v], total*w, rel_tol=1e-12):
            raise ValueError(f"incorrect edge-weighted load on node {v}")
    return weights


def read_fields(data, weights, loaded, fixed, total):
    mode = None
    u, reaction = {}, None
    for line in data.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "displacements" and loaded.upper() in fields:
            mode = "u"
        elif fields[:2] == ["total", "force"] and fixed.upper() in fields:
            mode = "rf"
        elif mode == "u":
            node, _, _, uz = fields
            u[int(node)] = float(uz)
        elif mode == "rf":
            reaction = list(map(float, fields))
            mode = None
    if u.keys() != weights.keys() or reaction is None or len(reaction) != 3:
        raise ValueError("incomplete rim displacement or support reaction field")
    tip = sum(weights[i] * uz for i, uz in u.items())
    imbalance = math.dist(reaction, [0, 0, -total])
    if not math.isfinite(imbalance) or imbalance > abs(total)*1e-7 or not math.isfinite(tip) or tip >= 0:
        raise ValueError(f"incorrect reaction {reaction} N or rim displacement {tip} mm")
    return tip, imbalance


def run(work, size, ccx, fixture, total=-100):
    work.mkdir()
    study, part, loaded, fixed = FIXTURES[fixture]
    source = (STUDIES / study).read_text().replace(f'"{part}"', f'"{(STUDIES / part).resolve()}"')
    source = source.replace("total_n: (0, 0, -100)", f"total_n: (0, 0, {total})")
    fields = dict(size_mm=size, hole_size_mm=size/5, max_chord_mm=0.01*(size/4)**2)
    lines = [f"{key} = {fields[key]}" if (key := line.partition(" = ")[0]) in fields else line
             for line in source.splitlines()]
    (work / "study.fg").write_text("\n".join(lines) + "\n")
    mesh = subprocess.run([ROOT / "target/release/forgecad", "fea", work / "study.fg",
                           "--case-deck", "transverse", work / "case.inp"], text=True, capture_output=True)
    if mesh.returncode:
        raise RuntimeError(mesh.stderr)
    elements = int(next(l for l in mesh.stdout.splitlines() if l.startswith("S3 triangles ")).split()[-1])
    weights = check_case((work / "case.inp").read_text(), loaded, fixed, total)
    job = subprocess.run([ccx, "-i", "case"], cwd=work, text=True, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, env={**os.environ, "OMP_NUM_THREADS": "1"})
    if job.returncode or "*ERROR" in job.stdout or "Job finished" not in job.stdout:
        raise RuntimeError(job.stdout)
    uz, imbalance = read_fields((work / "case.dat").read_text(), weights, loaded, fixed, total)
    print(f"{size:g} mm, {elements} S3 elements, mean rim Uz {uz:.9g} mm, force residual {imbalance:.3g} N")
    return uz


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ccx", default="ccx", help="command on PATH or absolute path")
    parser.add_argument("--fixture", choices=FIXTURES, default="hinge")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        sizes = (4, 2, 1, 0.5) if args.fixture == "hinge" else (4, 2, 1, 0.5, 0.25)
        result = [run(Path(tmp)/str(size), size, args.ccx, args.fixture) for size in sizes]
        small = -1.23456789012345e-9
        small_tip = run(Path(tmp)/"small-force", sizes[0], args.ccx, args.fixture, small)
        if not math.isclose(small_tip, result[0] * small / -100, rel_tol=1e-6):
            raise ValueError("small-force response differs from linear scaling")
    changes = [abs(a/b - 1) for a, b in zip(result, result[1:])]
    if not all(a > b for a, b in zip(changes, changes[1:])) or changes[-1] > 0.03:
        raise ValueError(f"rim displacement sensitivity {changes}")
    print(f"Last refinement changes mean rim displacement by {100*changes[-1]:.3f}%.")


if __name__ == "__main__":
    main()

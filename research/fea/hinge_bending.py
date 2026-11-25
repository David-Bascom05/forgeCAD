"""Run the exported rack hinge in an independently installed CalculiX at four mesh sizes."""
import argparse
import math
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
STUDY = ROOT / "examples/structural/rack_hinge_shell_study.fg"
PART = ROOT / "examples/rack18u/panels/hinge_bracket.fg"


def load_case(deck):
    nodes, pin = {}, []
    section = ""
    for line in deck.splitlines():
        if line.startswith("*"):
            section = line
        elif section == "*NODE":
            i, x, y, z = line.split(",")
            nodes[int(i)] = (float(x), float(y), float(z))
        elif section == "*NSET, NSET=CUT_bore_cut":
            pin.extend(map(int, line.split(",")))
    if len(pin) < 3 or len(set(pin)) != len(pin):
        raise ValueError("missing or repeated pin bore nodes")
    chords = [math.dist(nodes[v], nodes[pin[(i+1) % len(pin)]]) for i, v in enumerate(pin)]
    perimeter = sum(chords)
    # Uniform line traction on the polygonal rim. Half of each edge's load goes to either end.
    weights = {v: (chords[i-1] + chords[i]) / (2 * perimeter) for i, v in enumerate(pin)}
    loads = [f"{v}, 3, {-100*w}" for v, w in weights.items()]
    lines = ["*HEADING", "Folded hinge bending fixture (mm, N, MPa)", "*INCLUDE, INPUT=model.inp",
             "*BOUNDARY", "CUT_screws, 1, 3", "*STEP", "*STATIC", "*CLOAD", *loads,
             "*NODE PRINT, NSET=CUT_bore_cut", "U", "*NODE PRINT, NSET=CUT_screws,TOTALS=ONLY", "RF",
             "*END STEP"]
    return "\n".join(lines) + "\n", weights


def read_fields(data, weights):
    mode = None
    u, reaction = {}, None
    for line in data.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "displacements" and "CUT_BORE_CUT" in fields:
            mode = "u"
        elif fields[:2] == ["total", "force"] and "CUT_SCREWS" in fields:
            mode = "rf"
        elif mode == "u":
            node, _, _, uz = fields
            u[int(node)] = float(uz)
        elif mode == "rf":
            reaction = list(map(float, fields))
            mode = None
    if u.keys() != weights.keys() or reaction is None or len(reaction) != 3:
        raise ValueError("incomplete pin displacement or screw reaction field")
    tip = sum(weights[i] * uz for i, uz in u.items())
    imbalance = math.dist(reaction, [0, 0, 100])
    if not math.isfinite(imbalance) or imbalance > 1e-5 or not math.isfinite(tip) or tip >= 0:
        raise ValueError(f"incorrect reaction {reaction} N or pin displacement {tip} mm")
    return tip, imbalance


def run(work, size, ccx):
    work.mkdir()
    source = STUDY.read_text().replace("../rack18u/panels/hinge_bracket.fg", str(PART))
    fields = dict(size_mm=size, hole_size_mm=size/5, max_chord_mm=0.01*(size/4)**2)
    lines = [f"{key} = {fields[key]}" if (key := line.partition(" = ")[0]) in fields else line
             for line in source.splitlines()]
    (work / "study.fg").write_text("\n".join(lines) + "\n")
    mesh = subprocess.run([ROOT / "target/release/forgecad", "fea", work / "study.fg",
                           "--shell-deck", work / "model.inp"], text=True, capture_output=True)
    if mesh.returncode:
        raise RuntimeError(mesh.stderr)
    elements = int(next(l for l in mesh.stdout.splitlines() if l.startswith("S3 triangles ")).split()[-1])
    case, weights = load_case((work / "model.inp").read_text())
    (work / "case.inp").write_text(case)
    job = subprocess.run([ccx, "-i", "case"], cwd=work, text=True, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, env={**os.environ, "OMP_NUM_THREADS": "1"})
    if job.returncode or "*ERROR" in job.stdout or "Job finished" not in job.stdout:
        raise RuntimeError(job.stdout)
    uz, imbalance = read_fields((work / "case.dat").read_text(), weights)
    print(f"{size:g} mm, {elements} S3 elements, mean pin Uz {uz:.8f} mm, force residual {imbalance:.3g} N")
    return uz


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ccx", default="ccx", help="command on PATH or absolute path")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        result = [run(Path(tmp)/str(size), size, args.ccx) for size in (4, 2, 1, 0.5)]
    changes = [abs(a/b - 1) for a, b in zip(result, result[1:])]
    if not changes[0] > changes[1] > changes[2] or changes[-1] > 0.03:
        raise ValueError(f"pin displacement sensitivity {changes}")
    print(f"Last refinement changes mean pin displacement by {100*changes[-1]:.3f}%.")


if __name__ == "__main__":
    main()

"""Verify ForgeCAD's S3 model include using an independently installed CalculiX ccx."""
import argparse
import math
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
STUDY = ROOT / "examples/structural/shell_plate_study.fg"


def patch_file(deck):
    nodes = {}
    elements = set()
    rim = set()
    section = ""
    for line in deck.splitlines():
        if line.startswith("*"):
            section = line
        elif section == "*NODE":
            i, x, y, z = line.split(",")
            nodes[int(i)] = (float(x), float(y), float(z))
        elif section.startswith("*ELEMENT"):
            elements.add(int(line.split(",")[0]))
        elif section.startswith("*NSET"):
            rim.update(map(int, line.split(",")))
    if not elements or not 0 < len(rim) < len(nodes):
        raise ValueError("patch needs a boundary and free interior nodes")
    lines = ["*HEADING", "Perforated sheet membrane patch", "*INCLUDE, INPUT=model.inp",
             "*NSET, NSET=ALLN, GENERATE", f"1, {len(nodes)}, 1", "*BOUNDARY",
             "ALLN, 3, 3", "*STEP", "*STATIC", "*BOUNDARY"]
    # Prescribe the analytical affine field on both the outer and hole boundaries.
    for i in sorted(rim):
        x, y, _ = nodes[i]
        lines.extend([f"{i}, 1, 1, {0.001*x}", f"{i}, 2, 2, {-0.0003*y}"])
    lines.extend(["*NODE PRINT, NSET=ALLN", "U", "*EL PRINT, ELSET=SHEET", "S", "*END STEP"])
    return "\n".join(lines) + "\n", nodes, elements


def check(data, nodes, elements):
    displacements, stresses = {}, {}
    mode = None
    for line in data.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] in ("displacements", "stresses"):
            mode = fields[0]
        elif mode == "displacements":
            displacements[int(fields[0])] = list(map(float, fields[1:4]))
        elif mode == "stresses":
            key = (int(fields[0]), int(fields[1]))
            stresses[key] = list(map(float, fields[2:8]))
    if displacements.keys() != nodes.keys() or stresses.keys() != {(i, j) for i in elements for j in (1, 2)}:
        raise ValueError("incomplete solver displacement or integration-point stress field")

    def error(actual, expected):
        if len(actual) != len(expected) or not all(map(math.isfinite, actual)):
            raise ValueError("invalid solver field")
        return max(abs(v - e) for v, e in zip(actual, expected))

    u_error = max(error(displacements[i], (0.001*x, -0.0003*y, 0.)) for i, (x, y, _) in nodes.items())
    s_error = max(error(s, (210., 0., 0., 0., 0., 0.)) for s in stresses.values())
    if u_error > 1e-8 or s_error > 1e-4:
        raise ValueError(f"patch error {u_error:g} mm, {s_error:g} MPa")
    print(f"{len(nodes)} nodes, {len(stresses)} stress samples, maximum component errors "
          f"{u_error:.3g} mm and {s_error:.3g} MPa")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ccx", default="ccx", help="command on PATH or absolute path")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        subprocess.run([ROOT / "target/release/forgecad", "fea", STUDY, "--shell-deck", work / "model.inp"],
                       check=True, capture_output=True)
        source, nodes, elements = patch_file((work / "model.inp").read_text())
        (work / "patch.inp").write_text(source)
        result = subprocess.run([args.ccx, "-i", "patch"], cwd=work, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                env={**os.environ, "OMP_NUM_THREADS": "1"})
        if result.returncode or "Job finished" not in result.stdout or "*ERROR" in result.stdout:
            raise RuntimeError(result.stdout)
        check((work / "patch.dat").read_text(), nodes, elements)


if __name__ == "__main__":
    main()

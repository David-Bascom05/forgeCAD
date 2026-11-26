"""Solve analytical tension and shear patches on an exported XY S3 sheet in CalculiX."""
import argparse
from collections import Counter
from dataclasses import dataclass
import math
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
STUDY = ROOT / "examples/structural/shell_plate_study.fg"
STRAIN = 0.001


@dataclass
class Sheet:
    nodes: dict
    elements: dict
    rim: set
    young: float
    poisson: float
    volume: float


def read_model(deck):
    nodes, elements, rim = {}, {}, set()
    section = ""
    young = poisson = thickness = None
    for line in deck.splitlines():
        if line.startswith("**") or not line.strip():
            continue
        if line.startswith("*"):
            section = line
        elif section == "*NODE":
            i, *xyz = line.split(",")
            node = int(i)
            if node in nodes or len(xyz) != 3 or not all(math.isfinite(float(v)) for v in xyz):
                raise ValueError(f"invalid or duplicate S3 node {node}")
            nodes[node] = tuple(map(float, xyz))
        elif section == "*ELEMENT, TYPE=S3, ELSET=SHEET":
            i, a, b, c = map(int, line.split(","))
            if i in elements:
                raise ValueError(f"duplicate S3 element {i}")
            elements[i] = (a, b, c)
        elif section.startswith("*NSET"):
            rim.update(map(int, line.split(",")))
        elif section == "*ELASTIC":
            young, poisson = map(float, line.split(","))
        elif section.startswith("*SHELL SECTION"):
            thickness = float(line)
    if young is None or poisson is None or thickness is None or not (young > 0 and -1 < poisson < 0.5 and thickness > 0):
        raise ValueError("patch needs one homogeneous isotropic shell section")
    if not elements or not 0 < len(rim) < len(nodes) or len({p[2] for p in nodes.values()}) != 1:
        raise ValueError("patch needs an XY sheet with a boundary and free interior nodes")
    incidence = Counter()
    areas = []
    for tri in elements.values():
        a, b, c = [nodes[i] for i in tri]
        area = ((b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0])) / 2
        areas.append(area)
        incidence.update(tuple(sorted((i, j))) for i, j in zip(tri, tri[1:] + tri[:1]))
    mesh_boundary = {n for edge, count in incidence.items() if count == 1 for n in edge}
    if mesh_boundary != rim or max(incidence.values()) > 2 or min(areas) <= 0:
        raise ValueError("S3s must have positive Z normals and match the CAD rim sets")
    return Sheet(nodes, elements, rim, young, poisson, math.fsum(areas) * thickness)


def displacement(mode, x, y, poisson):
    if mode == "tension":
        return (STRAIN*x, -poisson*STRAIN*y, 0.)
    # Symmetric in-plane shear. STRAIN is the engineering shear angle.
    return (0.5*STRAIN*y, 0.5*STRAIN*x, 0.)


def patch_file(model, mode):
    lines = ["*HEADING", f"Perforated sheet membrane patch ({mode})", "*INCLUDE, INPUT=model.inp",
             "*NSET, NSET=ALLN"]
    ids = sorted(model.nodes)
    for start in range(0, len(ids), 16):
        lines.append(", ".join(map(str, ids[start:start+16])))
    lines.extend(["*BOUNDARY", "ALLN, 3, 3", "*STEP", "*STATIC", "*BOUNDARY"])
    for i in sorted(model.rim):
        x, y, _ = model.nodes[i]
        ux, uy, _ = displacement(mode, x, y, model.poisson)
        lines.extend([f"{i}, 1, 1, {ux}", f"{i}, 2, 2, {uy}"])
    lines.extend(["*NODE PRINT, NSET=ALLN", "U", "*EL PRINT, ELSET=SHEET", "S",
                  "*EL PRINT, ELSET=SHEET,TOTALS=ONLY", "ELSE", "*END STEP"])
    return "\n".join(lines) + "\n"


def check(data, model, mode):
    displacements, stresses = {}, {}
    energy, section = None, None
    for line in data.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] in ("displacements", "stresses"):
            section = fields[0]
        elif fields[:3] == ["total", "internal", "energy"]:
            section = "energy"
        elif section == "displacements":
            node = int(fields[0])
            if node in displacements:
                raise ValueError(f"duplicate displacement for node {node}")
            displacements[node] = list(map(float, fields[1:4]))
        elif section == "stresses":
            key = (int(fields[0]), int(fields[1]))
            if key in stresses:
                raise ValueError(f"duplicate stress sample {key}")
            stresses[key] = list(map(float, fields[2:8]))
        elif section == "energy":
            if energy is not None:
                raise ValueError("duplicate total strain energy")
            energy, section = float(fields[0]), None
    if displacements.keys() != model.nodes.keys() or stresses.keys() != {(i, j) for i in model.elements for j in (1, 2)}:
        raise ValueError("incomplete solver displacement or integration-point stress field")

    def error(actual, expected):
        if len(actual) != len(expected) or not all(map(math.isfinite, actual)):
            raise ValueError("invalid solver field")
        return max(abs(v-e) for v, e in zip(actual, expected))

    sigma = STRAIN * (model.young if mode == "tension" else model.young / (2 * (1 + model.poisson)))
    tensor = (sigma, 0., 0., 0., 0., 0.) if mode == "tension" else (0., 0., 0., sigma, 0., 0.)
    expected_energy = 0.5 * STRAIN * sigma * model.volume
    u_error = max(error(displacements[i], displacement(mode, x, y, model.poisson))
                  for i, (x, y, _) in model.nodes.items())
    s_error = max(error(s, tensor) for s in stresses.values())
    if u_error > 1e-8 or s_error > 1e-4 or energy is None or not math.isclose(energy, expected_energy, rel_tol=1e-6):
        raise ValueError(f"{mode}: patch error {u_error:g} mm, {s_error:g} MPa, energy {energy} vs {expected_energy:g} N mm")
    print(f"{mode}: {len(model.nodes)} nodes, {len(stresses)} integration points, maximum component errors "
          f"{u_error:.3g} mm and {s_error:.3g} MPa, energy {energy:.8g} N mm")


def solve_patch(ccx, work, model_deck):
    model = read_model(model_deck)
    (work / "model.inp").write_text(model_deck)
    for mode in ("tension", "shear"):
        (work / f"{mode}.inp").write_text(patch_file(model, mode))
        result = subprocess.run([ccx, "-i", mode], cwd=work, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                env={**os.environ, "OMP_NUM_THREADS": "1"})
        if result.returncode or "Job finished" not in result.stdout or "*ERROR" in result.stdout:
            raise RuntimeError(result.stdout)
        check((work / f"{mode}.dat").read_text(), model, mode)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ccx", default="ccx", help="command on PATH or absolute path")
    parser.add_argument("--study", type=Path, default=STUDY, help="authored or imported planar XY shell study")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        subprocess.run([ROOT / "target/release/forgecad", "fea", args.study, "--shell-deck", work / "model.inp"],
                       check=True, capture_output=True)
        solve_patch(args.ccx, work, (work / "model.inp").read_text())


if __name__ == "__main__":
    main()

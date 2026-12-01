"""Verify load transfer across a conforming shell seam with CalculiX.

The comparison mesh is generated from a single continuous sheet of the same
geometry. It has no seam or reused assembly elements.
"""
import argparse
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "examples/structural/seam_plate"
TOTAL = 100.0
PLACEMENT = (128.0, 64.0, 0.0)


def cards(deck):
    name, options, rows = None, {}, []
    for line in deck.splitlines():
        line = line.strip()
        if not line or line.startswith("**"):
            continue
        fields = [field.strip() for field in line.split(",") if field.strip()]
        if line.startswith("*"):
            if name is not None:
                yield name, options, rows
            name = fields[0].upper()
            options = dict(tuple(part.upper().split("=", 1)) for part in fields[1:] if "=" in part)
            rows = []
        else:
            rows.append(fields)
    if name is not None:
        yield name, options, rows


def inspect_case(deck, offset, seam_size):
    nodes, elements, sets, forces, outputs = {}, [], {}, {}, {}
    supports = []
    for card, options, rows in cards(deck):
        if card == "*NODE":
            nodes.update((int(node), tuple(map(float, point))) for node, *point in rows)
        elif card == "*ELEMENT":
            if options.get("TYPE") != "S3":
                raise ValueError(f"expected S3 elements, got {options}")
            elements.extend(tuple(map(int, nodes)) for _, *nodes in rows)
        elif card == "*NSET":
            sets[options["NSET"]] = [int(node) for row in rows for node in row]
        elif card == "*BOUNDARY":
            for target, low, high, *value in rows:
                if (low, high) != ("1", "3") or any(float(v) != 0 for v in value):
                    raise ValueError(f"unexpected restraints on {target}")
                supports.append(target.upper())
        elif card == "*CLOAD":
            for node, dof, force in rows:
                node = int(node)
                if dof != "1" or node in forces:
                    raise ValueError(f"unexpected load on {node} in direction {dof}")
                forces[node] = float(force)
        elif card == "*NODE PRINT":
            for row in rows:
                if row == ["RF"] and options.get("TOTALS") == "ONLY":
                    outputs["RF"] = options["NSET"]
                elif row == ["U"]:
                    outputs["U"] = options["NSET"]

    if len(supports) != 1 or outputs.keys() != {"RF", "U"} or supports[0] != outputs["RF"]:
        raise ValueError("missing or inconsistent support and displacement print sets")
    fixed, loaded = sets[outputs["RF"]], sets[outputs["U"]]
    if not fixed or len(loaded) < 3 or set(fixed).intersection(loaded) or forces.keys() != set(loaded):
        raise ValueError("invalid bore loads or outer supports")

    def local(node):
        return tuple(x - origin for x, origin in zip(nodes[node], offset))

    for node in fixed:
        x, y, z = local(node)
        if (min(abs(x), abs(x - 60), abs(y), abs(y - 40)) > 1e-8
                or not (-1e-8 <= x <= 60 + 1e-8 and -1e-8 <= y <= 40 + 1e-8)
                or abs(z + 1) > 1e-8):
            raise ValueError(f"support {node} lies off the outer rim")
    rim = [local(node) for node in loaded]
    if any(abs(math.hypot(x - 29, y - 19) - 3) > 1e-8 or abs(z + 1) > 1e-8 for x, y, z in rim):
        raise ValueError("a loaded node lies off the bore")
    # Verify polygonal traction without relying on solver node numbering.
    ordered = sorted(loaded, key=lambda node: math.atan2(local(node)[1] - 19, local(node)[0] - 29))
    chords = [math.dist(nodes[a], nodes[b]) for a, b in zip(ordered, ordered[1:] + ordered[:1])]
    perimeter = math.fsum(chords)
    for i, node in enumerate(ordered):
        expected = TOTAL * (chords[i - 1] + chords[i]) / (2 * perimeter)
        if not math.isclose(forces[node], expected, rel_tol=1e-10):
            raise ValueError(f"incorrect line traction at node {node}")
    if not math.isclose(math.fsum(forces.values()), TOTAL, rel_tol=1e-12):
        raise ValueError("incorrect applied resultant")

    # A mesh with coincident unmerged nodes has separate connected components.
    neighbors = {node: set() for node in nodes}
    for a, b, c in elements:
        neighbors[a].update((b, c))
        neighbors[b].update((a, c))
        neighbors[c].update((a, b))
    visited, pending = set(fixed), list(fixed)
    while pending:
        for neighbor in neighbors[pending.pop()] - visited:
            visited.add(neighbor)
            pending.append(neighbor)
    if visited != nodes.keys():
        raise ValueError("a mesh component cannot transfer load to a support")
    if seam_size is not None:
        shared_rim(nodes, elements, local, fixed, loaded, seam_size)
    return outputs, forces, len(elements)


def shared_rim(nodes, elements, local, fixed, loaded, size):
    ring, insert = set(), set()
    for element in elements:
        points = [local(node) for node in element]
        x, y, _ = [math.fsum(axis) / 3 for axis in zip(*points)]
        (insert if 16 < x < 40 and 10 < y < 30 else ring).update(element)
    shared = ring & insert
    geometric_rim = set()
    for node in nodes:
        x, y, _ = local(node)
        vertical = (abs(x - 16) < 1e-8 or abs(x - 40) < 1e-8) and 10 - 1e-8 <= y <= 30 + 1e-8
        horizontal = (abs(y - 10) < 1e-8 or abs(y - 30) < 1e-8) and 16 - 1e-8 <= x <= 40 + 1e-8
        if vertical or horizontal:
            geometric_rim.add(node)
    wanted = 2 * (math.ceil(24 / size) + math.ceil(20 / size))
    if shared != geometric_rim or len(shared) != wanted:
        raise ValueError(f"expected {wanted} shared seam nodes, found {len(shared)} "
                         f"and {len(geometric_rim)} on the geometric rim")
    if not set(fixed) <= ring - insert or not set(loaded) <= insert - ring:
        raise ValueError("the assembly was not supported and loaded on separate sheets")


def solve(work, deck, ccx, offset, seam_size=None):
    outputs, forces, element_count = inspect_case(deck.read_text(), offset, seam_size)
    run = subprocess.run(
        [ccx, "-i", deck.stem], cwd=work, text=True, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, env={**os.environ, "OMP_NUM_THREADS": "1"},
    )
    if run.returncode or "*ERROR" in run.stdout or "Job finished" not in run.stdout:
        raise RuntimeError(run.stdout)

    displacements, reaction, mode = {}, None, None
    for line in deck.with_suffix(".dat").read_text().splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "displacements":
            mode = "U" if outputs["U"] in fields else None
        elif fields[:2] == ["total", "force"]:
            mode = "RF" if outputs["RF"] in fields else None
        elif mode == "U":
            node, ux, _, _ = fields
            displacements[int(node)] = float(ux)
        elif mode == "RF":
            reaction, mode = tuple(map(float, fields)), None

    if displacements.keys() != forces.keys() or reaction is None:
        raise ValueError("incomplete CalculiX output")
    mean_ux = math.fsum(force * displacements[node] for node, force in forces.items()) / TOTAL
    residual = math.dist(reaction, (-TOTAL, 0.0, 0.0))
    if not math.isfinite(mean_ux) or mean_ux <= 0 or not math.isfinite(residual) or residual > 1e-5:
        raise ValueError(f"bad rim displacement {mean_ux} or reaction {reaction}")
    return mean_ux, residual, element_count


def stage(work, size):
    shutil.copytree(FIXTURE, work)
    values = {
        "size_mm": size, "hole_size_mm": size / 5,
        "max_chord_mm": 0.0025 * (size / 2)**2,
    }
    for name in ("ring_study", "insert_study", "one_plate_study"):
        path = work / f"{name}.fg"
        source = path.read_text()
        for field, value in values.items():
            source = re.sub(rf"^{field} = .+$", f"{field} = {value}", source, flags=re.M)
        path.write_text(source)


def export(forgecad, work, study, option, filename):
    deck = work / filename
    run = subprocess.run([forgecad, "fea", work / study, option, "pull", deck],
                         text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return run, deck


def run_pair(work, size, forgecad, ccx):
    stage(work, size)
    result = []
    for study, option, label, offset in (
        ("study.fg", "--assembly-case-deck", "assembly", PLACEMENT),
        ("one_plate_study.fg", "--case-deck", "reference", (0.0, 0.0, 0.0)),
    ):
        run, deck = export(forgecad, work, study, option, f"{label}.inp")
        if run.returncode:
            raise RuntimeError(run.stderr)
        displacement, residual, elements = solve(work, deck, ccx, offset,
                                                 size if label == "assembly" else None)
        result.append(displacement)
        print(f"{size:g} mm {label:9s} {elements:6d} S3, mean bore Ux {displacement:.9g} mm, "
              f"force residual {residual:.3g} N")
    return tuple(result)


def triangles_by_position(deck, offset=(0., 0., 0.)):
    """Use physical coordinates so solver renumbering cannot disguise a different patch."""
    nodes, elements = {}, {}
    for card, _, rows in cards(deck):
        if card == "*NODE":
            nodes.update((int(i), tuple(round(float(x)+d, 10) for x, d in zip(xyz, offset)))
                         for i, *xyz in rows)
        elif card == "*ELEMENT":
            elements.update((int(i), tuple(nodes[int(n)] for n in tri)) for i, *tri in rows)
    if not elements:
        raise ValueError("missing triangular mesh")
    return elements


def verify_interface_edit(work, forgecad, ccx):
    stage(work, 2.0)
    study = work / "insert_study.fg"
    original_source = study.read_bytes()
    local = work / "insert.inp"
    subprocess.run([forgecad, "fea", study, "--shell-deck", local], capture_output=True, check=True)
    # Local edge 1 of insert S3 60 reaches the left joined rim. S3 244 is its neighbor.
    patch = triangles_by_position(local.read_text(), (144., 74., 0.))
    a, b, c = patch[60]
    d, = set(patch[244]) - {a, b}
    if not (a in patch[244] and b in patch[244] and (a[0] == 144.) != (b[0] == 144.)):
        raise ValueError("fixture edit must meet the seam at exactly one endpoint")
    midpoint = tuple(round((x+y)/2, 9) for x,y in zip(a,b))
    # Match exported assembly coordinates within the accuracy of the solver fields.
    def shape(*points):
        return frozenset(tuple(round(x, 9) for x in p) for p in points)

    meshes, displacements = [], []
    for tag in ("original", "refined"):
        if tag == "refined":
            edit = subprocess.run([forgecad, "fea", study, "--split-edge", "60", "1"],
                                  capture_output=True, check=True)
            study.write_bytes(edit.stdout)
        run, deck = export(forgecad, work, "study.fg", "--assembly-case-deck", tag + ".inp")
        run.check_returncode()
        cells = triangles_by_position(deck.read_text())
        triangles = {shape(*t) for t in cells.values()}
        if len(triangles) != len(cells):
            raise ValueError("duplicate coupled triangle")
        meshes.append(triangles)
        ux, residual, _ = solve(work, deck, ccx, PLACEMENT, 2.)
        displacements.append(ux)
        print(f"seam-adjacent {tag}: {len(triangles)} S3, mean bore Ux {ux:.12g} mm, force residual {residual:.3g} N")
    before, after = meshes
    if before-after != {shape(a,b,c),shape(a,b,d)} or after-before != {
        shape(a,midpoint,c),shape(midpoint,b,c),shape(a,midpoint,d),shape(midpoint,b,d)
    }:
        raise ValueError("coupled mesh changed outside the requested four-child patch")
    if not math.isclose(displacements[0], displacements[1], rel_tol=0.005):
        raise ValueError("local edit changed the seam load response beyond the fixture envelope")
    study.write_bytes(original_source)
    run, restored = export(forgecad, work, "study.fg", "--assembly-case-deck", "restored.inp")
    run.check_returncode()
    if restored.read_bytes() != (work / "original.inp").read_bytes():
        raise ValueError("undo did not recover the coupled solver model")


def verify_two_materials(work, forgecad, ccx, uniform_displacement):
    stage(work, 2.0)
    recipe = work / "insert_study.fg"
    recipe.write_text(recipe.read_text().replace("young_mpa = 210000", "young_mpa = 70000"))
    run, deck = export(forgecad, work, "study.fg", "--assembly-case-deck", "mixed.inp")
    if run.returncode:
        raise RuntimeError(run.stderr)
    nodes, regions, materials, sections = {}, {}, {}, {}
    material = None
    for card, options, rows in cards(deck.read_text()):
        if card == "*NODE":
            nodes.update((int(i), tuple(map(float, xyz))) for i, *xyz in rows)
        elif card == "*ELEMENT":
            regions[options["ELSET"]] = [tuple(map(int, ids)) for _, *ids in rows]
        elif card == "*MATERIAL":
            material = options["NAME"]
        elif card == "*ELASTIC":
            materials[material] = tuple(map(float, rows[0]))
        elif card == "*SHELL SECTION":
            sections[options["ELSET"]] = (options["MATERIAL"], float(rows[0][0]))
    if len(regions) != 2 or len(materials) != 2:
        raise ValueError("expected two distinct materials and regions")
    for region, cells in regions.items():
        mat, gauge = sections[region]
        for tri in cells:
            x, y, _ = [sum(nodes[n][i] for n in tri)/3 for i in range(3)]
            modulus = 70000 if 144 < x < 168 and 74 < y < 94 else 210000
            if materials[mat] != (modulus, 0.3) or gauge != 2:
                raise ValueError(f"wrong section or material at ({x}, {y})")
    ux, residual, _ = solve(work, deck, ccx, PLACEMENT, 2.0)
    if not uniform_displacement < ux < 3*uniform_displacement:
        raise ValueError(f"unexpected compliance change for soft insert: {ux}")
    print(f"70 GPa insert, 210 GPa frame, mean bore Ux {ux:.9g} mm, force residual {residual:.3g} N")


def reject_open_seam(work, forgecad):
    stage(work, 2.0)
    assembly = work / "assembly.fg"
    source = assembly.read_text()
    shifted = source.replace("144mm, 74mm, 0", "144mm, 74mm, 0.01mm")
    if source == shifted:
        raise ValueError("could not move plug to introduce a seam gap")
    assembly.write_text(shifted)
    run, deck = export(forgecad, work, "study.fg", "--assembly-case-deck", "gap.inp")
    if run.returncode != 1 or deck.exists() or "noncoincident seam node" not in run.stderr:
        raise ValueError(f"the open seam was not diagnosed: {run.stderr}")
    print("0.01 mm seam gap refused:", run.stderr.strip())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ccx", default="ccx", help="CalculiX on PATH or its absolute path")
    parser.add_argument("--forgecad", default=ROOT / "target/release/forgecad", type=Path)
    parser.add_argument("--interface-edit-only", action="store_true", help="run only the local refinement and undo at a joined rim")
    args = parser.parse_args()
    forgecad = args.forgecad.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        verify_interface_edit(work / "interface-edit", forgecad, args.ccx)
        if args.interface_edit_only:
            return
        results = [run_pair(work / f"size-{size:g}", size, forgecad, args.ccx)
                   for size in (4.0, 2.0, 1.0, 0.5)]
        verify_two_materials(work / "materials", forgecad, args.ccx, results[1][0])
        reject_open_seam(work / "gap", forgecad)

    previous, fine = results[-2:]
    difference = abs(fine[0] / fine[1] - 1)
    changes = [abs(a / b - 1) for a, b in zip(previous, fine)]
    if difference > 0.01 or max(changes) > 0.02:
        raise ValueError(f"mesh comparison did not stabilize: difference {difference:.3%}, "
                         f"last refinements {changes[0]:.3%} and {changes[1]:.3%}")
    print(f"Finest displacements differ by {difference:.3%}. "
          f"Last refinements change them by {changes[0]:.3%} and {changes[1]:.3%}.")


if __name__ == "__main__":
    main()

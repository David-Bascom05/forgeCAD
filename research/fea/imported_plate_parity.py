"""Run the STEP-to-shell acceptance fixture with release native and WASI ForgeCAD."""
import argparse
from collections import Counter, defaultdict
from itertools import pairwise
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
EXAMPLE = ROOT / "examples/structural/imported_plate"
EPS = 1e-8
SAG = 0.01
RADIUS = 4.


def near(actual, expected, tolerance=EPS):
    assert abs(actual - expected) <= tolerance, (actual, expected, tolerance)


def area2(a, b, c):
    return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])


def cards(deck):
    result = defaultdict(list)
    card = ""
    for line in deck.decode().splitlines():
        if line.startswith("**") or not line.strip():
            continue
        if line.startswith("*"):
            card = line.upper()
        else:
            result[card].append([v.strip() for v in line.split(",")])
    return result


def one_ring(links):
    following = dict(links)
    assert len(links) == len(following) == len(set(following.values()))
    first = links[0][0]
    ring = [first]
    for _ in range(len(links)):
        ring.append(following[ring[-1]])
    assert ring[-1] == first and set(ring) == set(following)
    return ring


def check_mesh(deck, center, axes=(0, 1, 2)):
    sections = cards(deck)
    nodes = {int(n): tuple(float(xyz[k]) for k in axes) for n, *xyz in sections["*NODE"]}
    assert nodes and len(nodes) == len(sections["*NODE"])
    for x, y, z in nodes.values():
        assert 8 - EPS <= x <= 72 + EPS and -7 - EPS <= y <= 29 + EPS
        near(z, 1.5)
    thickness, = sections["*SHELL SECTION, ELSET=SHEET, MATERIAL=STOCK"]
    near(float(thickness[0]), 3.)
    rims = {name: {int(n) for row in sections["*NSET, NSET=" + name] for n in row}
            for name in ("OUTER", "CUT_CLEARANCE")}
    assert rims["OUTER"] and rims["CUT_CLEARANCE"] and rims["OUTER"].isdisjoint(rims["CUT_CLEARANCE"])

    edges = defaultdict(list)
    areas = []
    ids = set()
    for element, a, b, c in sections["*ELEMENT, TYPE=S3, ELSET=SHEET"]:
        assert element not in ids
        ids.add(element)
        a, b, c = map(int, (a, b, c))
        points = [nodes[k] for k in (a, b, c)]
        signed = area2(*points)
        assert signed > 0., "shell winding disagrees with the selected positive cap normal"
        areas.append(signed / 2.)
        assert any(area2(p, q, center) < 0. for p, q in pairwise(points + [points[0]])), "bore is capped"
        for u, v in [(a, b), (b, c), (c, a)]:
            edges[tuple(sorted((u, v)))].append((u, v))
    assert len(nodes) - len(edges) + len(areas) == 0, "expected one annular plate"
    boundary = defaultdict(list)
    for incidence in edges.values():
        if len(incidence) == 2:
            assert incidence[0] == incidence[1][::-1]
            continue
        assert len(incidence) == 1
        u, v = incidence[0]
        rim, = (name for name, members in rims.items() if u in members and v in members)
        boundary[rim].append((u, v))

    side_lengths = Counter()
    for rim, members in rims.items():
        ring = one_ring(boundary[rim])
        assert set(ring) == members
        verts = [nodes[n] for n in ring]
        signed_area = math.fsum(area2((0., 0.), a, b) for a, b in pairwise(verts)) / 2.
        if rim == "OUTER":
            near(signed_area, 64. * 36.)
            for a, b in pairwise(verts):
                side, = ((axis, value) for axis, value in [(0, 8.), (0, 72.), (1, -7.), (1, 29.)]
                         if abs(a[axis] - value) <= EPS and abs(b[axis] - value) <= EPS)
                side_lengths[side] += math.dist(a, b)
            for side, length in [((0, 8.), 36.), ((0, 72.), 36.), ((1, -7.), 64.), ((1, 29.), 64.)]:
                near(side_lengths[side], length)
        else:
            assert signed_area < 0.
            for p, q in pairwise(verts):
                near(math.dist(p[:2], center), RADIUS)
                midpoint = tuple((a + b) / 2 for a, b in zip(p[:2], q[:2]))
                assert RADIUS - math.dist(midpoint, center) <= SAG + EPS
            near(math.fsum(areas), 64. * 36. + signed_area)
    near(math.fsum(areas), 64. * 36. - math.pi * RADIUS ** 2, 0.001 * (64. * 36. - math.pi * RADIUS ** 2))
    return nodes, rims, len(areas)


def check_load(deck, center):
    nodes, rims, count = check_mesh(deck, center)
    sections = cards(deck)
    assert sections["*BOUNDARY"] == [["OUTER", "1", "3"]]
    forces = defaultdict(list)
    x_load_moments = []
    for n, dof, value in sections["*CLOAD"]:
        node, axis, force = int(n), int(dof), float(value)
        assert node in rims["CUT_CLEARANCE"] and axis in (1, 2, 3)
        forces[axis].append(force)
        if axis == 1:
            _, y, z = nodes[node]
            x_load_moments.append((z * force, -y * force))
        else:
            near(force, 0.)
    for axis, expected in enumerate((120., 0., 0.), 1):
        near(math.fsum(forces[axis]), expected)
    near(math.fsum(m[0] for m in x_load_moments), 1.5 * 120.)
    near(math.fsum(m[1] for m in x_load_moments), -center[1] * 120., 120. * SAG)
    return len(nodes), count, len(rims["CUT_CLEARANCE"])


def compare(commands, args, *, output=None, reject=None):
    results = []
    for command in commands:
        if output and reject is None:
            output.unlink(missing_ok=True)
        before = output.read_bytes() if output and reject is not None else None
        proc = subprocess.run([*command, *args], capture_output=True)
        if reject is None:
            if proc.returncode:
                raise RuntimeError(f"{' '.join(map(str, args))}: {proc.stderr.decode()}")
            results.append((proc.stdout, output.read_bytes() if output else None))
        else:
            assert proc.returncode != 0, f"unexpected success for {args}"
            stderr = proc.stderr.decode()
            assert "FEA:" in stderr, stderr
            diagnostic = stderr.split("FEA:", 1)[1].strip()
            assert re.search(reject, diagnostic, re.I), diagnostic
            if before is not None:
                assert output.read_bytes() == before, "refusal must preserve the prior valid deck"
            results.append(diagnostic)
    assert all(item == results[0] for item in results[1:]), f"native/WASI mismatch for {args}"
    return results[0]


def exercise(work, commands):
    study = work / "study.fg"
    source = work / "plate.fg"
    step = work / "plate.step"
    model = work / "mesh.inp"
    case = work / "load.inp"
    assembly = work / "assembly.fg"
    assignment = work / "assembly_study.fg"
    assembly.write_text('assembly\na = part("imported.fg", ground: true)\n'
                        'b = part("imported.fg", ground: true, at: (80, 0, 10))\n')
    assignment.write_text('structural\nassembly = "assembly.fg"\nshell_studies = {imported: "study.fg"}\n')
    def export():
        return compare(commands, ["export", source, "ap242", "-o", step], output=step)[1]

    original = (EXAMPLE / "plate.fg").read_text()
    recipe = study.read_text()
    assert export() == (EXAMPLE / "plate.step").read_bytes(), "reference STEP is not reproducible"
    assert source.read_text() == original

    def inspect(center):
        compare(commands, ["fea", study, "--inspect"])
        signature, _ = compare(commands, ["fea", study, "--mesh-signature"])
        assert signature.startswith(b"forgecad.shell")
        _, deck = compare(commands, ["fea", study, "--shell-deck", model], output=model)
        check_mesh(deck, center)
        _, static = compare(commands, ["fea", study, "--case-deck", "pull", case], output=case)
        result = check_load(static, center)
        compare(commands, ["fea", case, "--check-deck"])
        summary, _ = compare(commands, ["fea", assignment, "--assembly-mesh", "--list"])
        assert b"assigned occurrences 2\n" in summary and b"meshed definitions 1\n" in summary, summary
        assert f"instanced nodes {2 * result[0]}\n".encode() in summary
        assert f"instanced S3 elements {2 * result[1]}\n".encode() in summary
        for occurrence, origin in [("a", "(0, 0, 0)"), ("b", "(80, 0, 10)")]:
            assert f"occurrence {occurrence} assigned imported source imported.fg origin mm {origin}".encode() in summary
        placed, _ = compare(commands, ["fea", assignment, "--mesh-signature"])
        print(f"bore {center}: {result[0]} nodes, {result[1]} S3, {result[2]} named bore nodes")
        return signature, placed

    initial = inspect((29., 6.))
    source.write_text(original.replace("pt(29, 6)", "pt(36, 4)"))
    export()
    compare(commands, ["fea", study, "--shell-deck", model], output=model,
            reject=r"bore_center_mm does not match a through-bore")
    study.write_text(recipe.replace("29, 6, 1.5", "36, 4, 1.5"))
    revised = inspect((36., 4.))
    assert all(a != b for a, b in zip(initial, revised)), "stale imported mesh after STEP replacement"

    # Same local drawing in YZ: thickness now runs along +X. The bore selector
    # stays in world coordinates, and the emitted triangle normals must rotate.
    source.write_text(original.replace("on: xy", "on: yz"))
    export()
    study.write_text(recipe.replace("29, 6, 1.5", "1.5, 29, 6"))
    _, rotated = compare(commands, ["fea", study, "--shell-deck", model], output=model)
    check_mesh(rotated, (29., 6.), axes=(1, 2, 0))

    # Remove the selector before testing shape refusal: a blind pocket must fail by geometry alone.
    unnamed = "\n".join(line for line in recipe.splitlines()
                       if not line.startswith(("bore_center_mm", "hole_feature", "hole_size_mm", "static_cases"))) + "\n"
    study.write_text(unnamed)
    source.write_text(original.replace("depth: thru", "depth: 1.5"))
    export()
    compare(commands, ["fea", study, "--inspect"], reject=r"blind bore|only complete cylindrical through-bores")
    source.write_text('sketch base(on: xy) { rim = rect(corner: (0,0), size: (12,12)) }\nblock = extrude(base, 12)\n')
    export()
    compare(commands, ["fea", study, "--inspect"], reject=r"unique thin axis|ambiguous skin pairs")
    print("Verified shifted-bore rebinding, rotated positive-X cap, blind-bore refusal, and ambiguous-cube refusal.")


def solve_reference(work, forgecad, ccx):
    # The native construction starts at the imported top plane. Both shell
    # models therefore carry identical loads at their physical world locations.
    (work / "native.fg").write_text(
        'sketch plan(on: offset(xy, 3)) { rim = rect(corner: (8, -7), size: (64, 36)) }\n'
        'plate = sheet(plan, t: 3, r: 3, bend: kfactor(ratio(0.44)))\n'
        'sketch pierce(on: plate.top) { bore = circle((29, 6), 4) }\n'
        'clearance = cutout(pierce, wall: plate)\n')
    imported = (EXAMPLE / "study.fg").read_text()
    native = imported.replace('part = "imported.fg"', 'part = "native.fg"').replace('imported_plate =', 'sheet =')
    native = re.sub(r'^bore_center_mm = .*\n', '', native, flags=re.M)
    gaps = []
    for size in (6., 3., 1.5):
        displacements = []
        for name, recipe in (("imported", imported), ("native", native)):
            for field, value in (("size_mm", size), ("hole_size_mm", size / 6),
                                 ("max_chord_mm", 0.01 * (size / 6)**2)):
                recipe = re.sub(rf'^{field} = .+$', f'{field} = {value}', recipe, flags=re.M)
            study = work / "comparison.fg"
            study.write_text(recipe)
            deck = work / f"{name}.inp"
            subprocess.run([forgecad, "fea", study, "--case-deck", "pull", deck], check=True, capture_output=True)
            payload = deck.read_bytes()
            check_load(payload, (29., 6.))
            forces = {int(n): float(v) for n, dof, v in cards(payload)["*CLOAD"] if dof == "1"}
            deck.with_suffix(".dat").unlink(missing_ok=True)
            run = subprocess.run([ccx, "-i", name], cwd=work, text=True, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, env={**os.environ, "OMP_NUM_THREADS": "1"})
            assert run.returncode == 0 and "Job finished" in run.stdout and "*ERROR" not in run.stdout, run.stdout
            ux = {}
            reaction = None
            mode = None
            for line in deck.with_suffix(".dat").read_text().splitlines():
                row = line.split()
                if not row:
                    continue
                if row[0] == "displacements":
                    mode = "U" if "CUT_CLEARANCE" in row else None
                elif row[:2] == ["total", "force"]:
                    mode = "RF" if "OUTER" in row else None
                elif mode == "U":
                    ux[int(row[0])] = float(row[1])
                elif mode == "RF":
                    reaction = tuple(map(float, row))
                    mode = None
            assert ux.keys() == forces.keys() and reaction is not None
            assert math.dist(reaction, (-120., 0., 0.)) < 1e-5, reaction
            weighted = math.fsum(force * ux[n] for n, force in forces.items()) / 120.
            assert math.isfinite(weighted) and weighted > 0
            displacements.append(weighted)
        imported_ux, native_ux = displacements
        gaps.append(abs(imported_ux / native_ux - 1.))
        print(f"{size:g} mm sizing, force-weighted bore displacement (mm): "
              f"imported {imported_ux:.10g}, native {native_ux:.10g}")
    assert gaps[-1] < 0.001 and gaps[-1] < gaps[0], gaps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--wasm", type=Path, default=ROOT / "target/wasm32-wasip1/release/forgecad.wasm")
    parser.add_argument("--native-only", action="store_true")
    parser.add_argument("--ccx", help="also solve three mesh sizes against an authored native reference using CalculiX")
    args = parser.parse_args()
    commands = [[args.native.resolve()]]
    if not args.native_only:
        commands.append([ROOT / "tools/wasi-run.mjs", args.wasm.resolve()])
    with tempfile.TemporaryDirectory(prefix="forgecad-step-plate-") as tmp:
        work = Path(tmp) / "imported_plate"
        shutil.copytree(EXAMPLE, work)
        if args.ccx:
            ccx = shutil.which(args.ccx)
            if not ccx:
                parser.error(f"CalculiX executable not found: {args.ccx}")
            solve_reference(work, args.native.resolve(), Path(ccx).resolve())
        exercise(work, commands)
    print("Native imported plate acceptance passed." if args.native_only else
          "Native and WASI reports, mesh signatures, case decks and STEP export matched byte-for-byte.")


if __name__ == "__main__":
    main()

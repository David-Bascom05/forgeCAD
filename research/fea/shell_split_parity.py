"""Verify a local S3 bisection against emitted connectivity, rim loads, and a CalculiX solution."""
import argparse
import math
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from imported_plate_parity import cards, check_mesh, compare
from shell_patch import solve_patch
from shell_swap_parity import CASE, PLATE, ROOT, STUDY, candidate, edges, geometry, read, require, solve

IMPORTED = ROOT / "examples/structural/imported_plate"


def mesh(commands, study):
    deck = study.with_suffix(".inp")
    _, payload = compare(commands, ["fea", study, "--case-deck", "pull", deck], output=deck)
    signature, _ = compare(commands, ["fea", study, "--mesh-signature"])
    return payload.decode(), signature


def author(commands, study, operation, cell, edge):
    original = study.read_bytes()
    recipe, _ = compare(commands, ["fea", study, operation, str(cell), str(edge)])
    require(recipe != original and original == study.read_bytes(), "edit did not return a separate recipe")
    study.write_bytes(recipe)
    return recipe


def reject(commands, study, cell, edge, reason):
    for cli in commands:
        result = subprocess.run([*cli, "fea", study, "--split-edge", str(cell), str(edge)], capture_output=True)
        require(result.returncode and not result.stdout and re.search(reason, result.stderr.decode(), re.I),
                f"expected split refusal matching {reason!r}: {result.stderr[:500]!r}")


def named_set(deck, name):
    return {int(i) for row in cards(deck.encode())["*NSET, NSET=" + name] for i in row}


def midpoint(nodes, u, v):
    return tuple((a + b) / 2 for a, b in zip(nodes[u], nodes[v]))


def expected_children(nodes, pair):
    (_, _, u, v, a), (_, _, x, y, b) = pair
    require((x, y) == (v, u), "inconsistent winding on selected edge")
    m = max(nodes) + 1
    return midpoint(nodes, u, v), ((u, m, a), (m, v, a), (v, m, b), (m, u, b))


def pick_split(deck, minimum, center, needed=frozenset(), axes=(0, 1, 2)):
    xyz, cells, _, _ = read(deck)
    nodes = {n: tuple(p[k] for k in axes) for n, p in xyz.items()}
    choices = []
    for pair in edges(cells).values():
        if len(pair) != 2 or (needed and not any(p[0] in needed for p in pair)):
            continue
        p, children = expected_children(nodes, pair)
        extended = {**nodes, max(nodes) + 1: p}
        if all(geometry(extended, t)[1] > minimum + 1e-8 for t in children):
            # Pick a patch near the loaded bore. Break ties by solver element and local edge.
            choices.append((math.dist(p, center), pair[0][0], pair[0][1], pair))
    require(choices, "fixture has no suitable interior edge")
    return min(choices)[-1]


def physics_cards(deck):
    return {k: v for k, v in cards(deck.encode()).items() if k != "*NODE" and not k.startswith("*ELEMENT,")}


def verify_domain(deck, minimum, center):
    nodes, cells, loads, _ = read(deck)
    incidence = edges(cells)
    boundary = {key for key, records in incidence.items() if len(records) == 1}
    bore, outer = (named_set(deck, name) for name in ("CUT_CLEARANCE", "OUTER"))
    require(set(loads) == bore and bore.isdisjoint(outer), "load is not on the complete bore rim")
    require(all((a in bore and b in bore) or (a in outer and b in outer) for a, b in boundary),
            "unclassified boundary or hanging interior edge")
    require(all(len(v) == 1 or v[0][2:4] == v[1][2:4][::-1] for v in incidence.values()),
            "interior triangles disagree on edge orientation")
    links = {i: [] for i in cells}
    for sides in incidence.values():
        if len(sides) == 2:
            a, b = (side[0] for side in sides)
            links[a].append(b)
            links[b].append(a)
    visited = set()
    pending = [next(iter(cells))]
    while pending:
        cell = pending.pop()
        if cell not in visited:
            visited.add(cell)
            pending.extend(links[cell])
    require(visited == cells.keys() and set(nodes) == {i for tri in cells.values() for i in tri}
            and len(nodes) - len(incidence) + len(cells) == 0, "expected a connected annular mesh with no unused node")
    metrics = [geometry(nodes, tri) for tri in cells.values()]
    require(all(area > 0 and q >= minimum - 1e-9 and h <= 6 + 1e-9 for area, q, h in metrics),
            "winding, minimum quality or maximum edge length violated")
    require(all(abs(math.dist(nodes[n], center) - 4) < 1e-8 for n in bore), "loaded rim left the actual bore")
    # Each nodal load acts along +X. Compare the resultant and its moment about the global origin.
    total = math.fsum(loads.values())
    my = math.fsum(nodes[n][2] * f for n, f in loads.items())
    mz = -math.fsum(nodes[n][1] * f for n, f in loads.items())
    require(math.dist((total, my, mz), (100., 100 * center[2], -100 * center[1])) < 1e-7,
            f"force/moment mismatch {(total, my, mz)}")
    area = math.fsum(a for a, _, _ in metrics)
    extent = [max(nodes[i][axis] for i in outer) - min(nodes[i][axis] for i in outer) for axis in (0, 1)]
    require(math.isclose(area, math.prod(extent) - math.pi * 4**2, rel_tol=0.001),
            "area disagrees with the rectangular plate and circular through-bore")
    return boundary, area


def verify_split_patch(base, revised, pair):
    old_nodes, old_cells, _, _ = read(base)
    nodes, cells, _, _ = read(revised)
    new_node = max(old_nodes) + 1
    require(nodes.keys() == old_nodes.keys() | {new_node}
            and all(nodes[i] == xyz for i, xyz in old_nodes.items()), "existing nodes changed")
    point, children = expected_children(old_nodes, pair)
    require(math.dist(nodes[new_node], point) < 1e-9, "added node is not the midpoint")
    parents = {p[0] for p in pair}
    extra = {max(old_cells) + 1, max(old_cells) + 2}
    require(cells.keys() == old_cells.keys() | extra, "two child elements were not appended")
    require({k for k in old_cells if old_cells[k] != cells[k]} == parents, "unrelated element IDs changed")
    require({frozenset(cells[k]) for k in parents | extra} == {frozenset(t) for t in children},
            "four children do not bisect the selected edge in both parents")
    require(physics_cards(base) == physics_cards(revised), "sets, restraints, loads or material changed")
    return extra


def verify_split(base, revised, pair, minimum, center):
    extra = verify_split_patch(base, revised, pair)
    old_boundary, old_area = verify_domain(base, minimum, center)
    boundary, area = verify_domain(revised, minimum, center)
    require(old_boundary == boundary and abs(area - old_area) < 1e-9, "split altered boundary or area")
    return extra


def verify_swap(base, revised, pick, minimum, center):
    nodes, cells, _, _ = read(base)
    other_nodes, other_cells, _, _ = read(revised)
    i, _, j, replacement = pick
    require(nodes == other_nodes and cells.keys() == other_cells.keys(), "swap changed mesh IDs")
    require({k for k in cells if cells[k] != other_cells[k]} == {i, j}
            and {frozenset(other_cells[k]) for k in (i, j)} == {frozenset(t) for t in replacement},
            "swap changed the wrong diagonal or element")
    require(physics_cards(base) == physics_cards(revised), "swap changed the physical model")
    boundary, area = verify_domain(base, minimum, center)
    after, actual = verify_domain(revised, minimum, center)
    require(boundary == after and abs(area - actual) < 1e-9, "swap altered boundary or area")


def verify_solution(ccx, work, name, deck):
    # Request individual support reactions as well as the original displacement/reaction totals.
    displacements = "*NODE PRINT, NSET=CUT_clearance\nU\n"
    reactions = "*NODE PRINT, NSET=OUTER,TOTALS=ONLY\nRF\n"
    require(displacements + reactions in deck, "missing pull output requests")
    observed = deck.replace(displacements + reactions, reactions.replace("ONLY", "YES") + displacements)
    result = solve(ccx, work, name, observed)
    data = (work / f"{name}.dat").read_text()
    rows = re.search(r"^ forces \(fx,fy,fz\) for set OUTER[^\n]*\n\n(.+?)(?:\n\n)", data, re.M | re.S)
    require(rows, "CalculiX did not print nodal support reactions")
    forces = {}
    for line in rows[1].splitlines():
        n, fx, fy, fz = line.split()
        forces[int(n)] = (float(fx), float(fy), float(fz))
    require(forces.keys() == named_set(deck, "OUTER"), "incomplete support-reaction output")
    nodes, _, loads, _ = read(deck)
    forces.update({node: (fx, 0., 0.) for node, fx in loads.items()})
    moments = []
    for node, (fx, fy, fz) in forces.items():
        x, y, z = nodes[node]
        moments.append((y*fz - z*fy, z*fx - x*fz, x*fy - y*fx))
    residual = [math.fsum(coords) for coords in zip(*forces.values())]
    moment = [math.fsum(coords) for coords in zip(*moments)]
    # The solver's text output rounds individual nodal reactions to seven significant digits.
    require(math.hypot(*residual) < 1e-5 and math.hypot(*moment) < 3e-4,
            f"nodal reactions and applied loads are out of equilibrium: {residual} N, {moment} N mm")
    return result


def exercise(commands, work, imported, ccx):
    if imported:
        shutil.copytree(IMPORTED, work)
        study = work / "study.fg"
        study.write_text(study.read_text().replace("total_n: (120, 0, 0)", "total_n: (100, 0, 0)"))
        center, minimum = (29., 6., 1.5), 0.10
    else:
        work.mkdir()
        shutil.copyfile(PLATE, work / PLATE.name)
        study = work / STUDY.name
        study.write_text(STUDY.read_text() + CASE)
        center, minimum = (30., 16., -1.), 0.18
    original = study.read_bytes()
    base, base_sig = mesh(commands, study)
    nodes, cells, _, _ = read(base)
    boundary, _ = verify_domain(base, minimum, center)
    incidence = edges(cells)
    for name in ("OUTER", "CUT_CLEARANCE"):
        members = named_set(base, name)
        key = next(e for e in sorted(boundary) if all(n in members for n in e))
        cell, edge, *_ = incidence[key][0]
        reject(commands, study, cell, edge, "protected CAD rim")
    reject(commands, study, max(cells) + 1, 1, "outside|element")
    reject(commands, study, 1, 4, "1, 2 or 3|local edge|1 to 3")
    # Select a geometrically interior edge whose children would violate the recipe's quality floor.
    bad = []
    for records in incidence.values():
        if len(records) == 2:
            p, children = expected_children(nodes, records)
            ext = {**nodes, max(nodes) + 1: p}
            if min(geometry(ext, tri)[1] for tri in children) < minimum - 1e-8:
                bad.append(records[0])
    require(imported or bad, "fixture no longer exercises the minimum quality refusal")
    if bad:
        reject(commands, study, *bad[0][:2], "quality")

    pair = pick_split(base, minimum, center)
    single_source = author(commands, study, "--split-edge", *pair[0][:2])
    single, sig = mesh(commands, study)
    extra = verify_split(base, single, pair, minimum, center)
    require(sig != base_sig, "split did not change the mesh signature")
    # Split a newly appended child. This exercises rebuilt adjacency and revision-scoped IDs.
    second_pair = pick_split(single, minimum, center, extra)
    twice_source = author(commands, study, "--split-edge", *second_pair[0][:2])
    twice, _ = mesh(commands, study)
    verify_split(single, twice, second_pair, minimum, center)
    records = list(re.finditer(rb'\(\s*"split"\s*,\s*\([^()]*\)\s*\)', twice_source))
    require(len(records) == 2, "expected two ordered split records")
    first, second = records
    reordered = (twice_source[:first.start()] + second.group() + twice_source[first.end():second.start()]
                 + first.group() + twice_source[second.end():])
    study.write_bytes(reordered)
    # anchored by place, reordered splits still mesh; each says whether it reattached
    report, _ = compare(commands, ["fea", study, "--inspect"])
    require(b"mesh control 1 split at" in report and b"mesh control 2 split at" in report,
            "reordered splits were not each reported")
    study.write_bytes(single_source)
    require(mesh(commands, study) == (single, sig), "undo failed to restore the exact one-split mesh")
    for first_split in (True, False):
        study.write_bytes(single_source if first_split else original)
        start = single if first_split else base
        pts, tris, _, _ = read(start)
        swap = candidate(pts, tris, 6.)
        author(commands, study, "--swap-edge", *swap[:2])
        swapped, _ = mesh(commands, study)
        verify_swap(start, swapped, swap, minimum, center)
        if not first_split:
            # Target a cell just changed by a swap, checking legacy swap recipes can acquire a split.
            pick = pick_split(swapped, minimum, center, {swap[0], swap[2]})
            author(commands, study, "--split-edge", *pick[0][:2])
            mixed, _ = mesh(commands, study)
            verify_split(swapped, mixed, pick, minimum, center)
    study.write_bytes(original)
    require(mesh(commands, study) == (base, base_sig), "restoring original source changed the base mesh")
    # Change CAD without invalidating the physical bore selector: the recorded split follows the
    # part or says why not, and the study still writes its deck.
    if imported:
        path = work / "plate.step"
        saved = path.read_bytes()
        width_source = work / "wider.fg"
        width_source.write_text((work / "plate.fg").read_text().replace("64, 36", "80, 36"))
        compare(commands, ["export", width_source, "ap242", "-o", path], output=path)
    else:
        path = work / PLATE.name
        saved = path.read_bytes()
        path.write_bytes(saved.replace(b"width = 60", b"width = 78"))
    require(mesh(commands, study)[1] != base_sig, "CAD revision did not produce a different valid base mesh")
    study.write_bytes(single_source)
    output = work / "preserved.inp"
    output.write_text(single)
    compare(commands, ["fea", study, "--case-deck", "pull", output], output=output)
    require(output.read_text() != single, "the revised CAD wrote the old deck")
    report, _ = compare(commands, ["fea", study, "--inspect"])
    require(b"mesh control 1 split at" in report, "the split's fate on the revised CAD was not reported")
    path.write_bytes(saved)
    require(mesh(commands, study) == (single, sig), "restoring CAD did not recover the split")
    model = work / "single-geometry.inp"
    _, payload = compare(commands, ["fea", study, "--shell-deck", model], output=model)
    patch_dir = work / "analytical"
    patch_dir.mkdir()
    solve_patch(ccx, patch_dir, payload.decode())
    responses = {tag: verify_solution(ccx, work, tag, deck) for tag, deck in (("base", base), ("split", single), ("twice", twice))}
    require(responses["base"][0] != responses["split"][0], "selected bisection produced no resolvable response change")
    print(f"{work.name}: {len(nodes)} nodes, {len(cells)} S3 before; "
          f"{len(nodes)+1} nodes, {len(cells)+2} S3 after; pull displacement (mm), energy (N mm): {responses}")


def rotated_step(commands, work):
    shutil.copytree(IMPORTED, work)
    part = work / "plate.fg"
    part.write_text(part.read_text().replace("on: xy", "on: yz"))
    step = work / "plate.step"
    compare(commands, ["export", part, "ap242", "-o", step], output=step)
    study = work / "study.fg"
    study.write_text(study.read_text().replace("(29, 6, 1.5)", "(1.5, 29, 6)")
                     .replace("(120, 0, 0)", "(100, 0, 0)"))
    base, _ = mesh(commands, study)
    axes = (1, 2, 0)  # Compare the YZ plate with its analytical drawing, retaining world-space node IDs.
    check_mesh(base.encode(), (29., 6.), axes)
    pair = pick_split(base, 0.10, (29., 6., 1.5), axes=axes)
    author(commands, study, "--split-edge", *pair[0][:2])
    revised, _ = mesh(commands, study)
    verify_split_patch(base, revised, pair)
    check_mesh(revised.encode(), (29., 6.), axes)
    print("Verified bisection of a positive-X-normal STEP plate at world x = 1.5 mm.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--wasm", type=Path, default=ROOT / "target/wasm32-wasip1/release/forgecad.wasm")
    parser.add_argument("--native-only", action="store_true")
    parser.add_argument("--ccx", default="ccx")
    args = parser.parse_args()
    commands = [[args.native.resolve()]]
    if not args.native_only:
        commands.append([ROOT / "tools/wasi-run.mjs", args.wasm.resolve()])
    reject(commands, PLATE.with_name("slotted_channel_study.fg"), 1, 1, "planar|folded")
    with tempfile.TemporaryDirectory(prefix="forgecad-shell-split-") as temp:
        for imported in (False, True):
            exercise(commands, Path(temp) / ("step" if imported else "authored"), imported, args.ccx)
        rotated_step(commands, Path(temp) / "rotated")


if __name__ == "__main__":
    main()

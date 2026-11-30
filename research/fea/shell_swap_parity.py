"""Check editable planar S3 connectivity on native/WASI and solve the exported pull case in CalculiX."""
import argparse
from collections import defaultdict
import math
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PLATE = ROOT / "examples/structural/shell_plate.fg"
STUDY = PLATE.with_name("shell_plate_study.fg")
CASE = 'static_cases = {pull: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (100, 0, 0)}]}}\n'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(command, *args):
    result = subprocess.run([*command, *args], capture_output=True)
    if result.returncode:
        raise RuntimeError(result.stderr.decode(errors="replace"))
    return result.stdout


def export(commands, work, study, name):
    decks = []
    for platform, cli in enumerate(commands):
        deck = work / f"{name}-{platform}.inp"
        run(cli, "fea", study, "--case-deck", "pull", deck)
        decks.append(deck.read_bytes())
    require(decks[0] == decks[1], f"{name}: native and WASI export differ")
    return decks[0].decode()


def read(deck):
    nodes, cells, loads, other = {}, {}, {}, []
    section = None
    for line in deck.splitlines():
        if line.startswith("*"):
            section = line.split(",", 1)[0]
        elif section == "*ELEMENT":
            i, a, b, c = map(int, line.split(","))
            require(i not in cells, "duplicate cell")
            cells[i] = (a, b, c)
            continue
        elif section == "*NODE":
            i, *xyz = line.split(",")
            nodes[int(i)] = tuple(map(float, xyz))
        elif section == "*CLOAD":
            i, dof, force = line.split(",")
            require(int(dof) == 1 and int(i) not in loads, "unexpected force")
            loads[int(i)] = float(force)
        other.append(line)
    require(nodes and cells and math.isclose(math.fsum(loads.values()), 100.), "incomplete pull deck")
    return nodes, cells, loads, other


def geometry(points, tri):
    a, b, c = [points[i] for i in tri]
    cross = (b[0]-a[0])*(c[1]-a[1]) - (c[0]-a[0])*(b[1]-a[1])
    lengths = [math.dist(a, b), math.dist(b, c), math.dist(c, a)]
    return cross/2, 2*math.sqrt(3)*cross/sum(x*x for x in lengths), max(lengths)


def edges(cells):
    incidence = defaultdict(list)
    for cell, tri in cells.items():
        for j, a in enumerate(tri):
            b, c = tri[(j+1) % 3], tri[(j+2) % 3]
            incidence[tuple(sorted((a, b)))].append((cell, j+1, a, b, c))
    require(all(len(v) <= 2 for v in incidence.values()), "nonmanifold")
    return incidence


def candidate(nodes, cells, size, exclude=frozenset()):
    incidence = edges(cells)
    choices = []
    for pair in incidence.values():
        if len(pair) != 2:
            continue
        (i, edge, a, b, c), (j, _, first, second, d) = pair
        if {i, j} & exclude:
            continue
        require((first, second) == (b, a), "inconsistent element winding")
        replacement = [(c, d, b), (d, c, a)]
        metrics = [geometry(nodes, tri) for tri in replacement]
        if (tuple(sorted((c, d))) in incidence or min(m[1] for m in metrics) < 0.18
                or max(m[2] for m in metrics) > size*(1+1e-12)):
            continue
        # Prefer a patch close to the loaded bore so the response exercises the edit.
        x, y, _ = nodes[a]
        choices.append((math.hypot(x-30, y-16), i, edge, j, replacement))
    require(choices, "fixture has no eligible convex interior edge")
    return min(choices)[1:]


def verify_edit(base, edited, pick, size):
    nodes, original, _, cards = read(base)
    _, cells, _, revised_cards = read(edited)
    i, _, j, replacement = pick
    require(cards == revised_cards, "node, CAD set, material, restraint, load or output card changed")
    require(cells.keys() == original.keys(), "element IDs changed")
    require({k for k in cells if cells[k] != original[k]} == {i, j}, "unexpected changed cells")
    require({frozenset(cells[k]) for k in (i, j)} == set(map(frozenset, replacement)),
            "requested pair does not use opposite diagonal")
    before, after = edges(original), edges(cells)
    require({k for k,v in before.items() if len(v)==1} == {k for k,v in after.items() if len(v)==1},
            "domain boundary changed")
    require(all(len(v)==1 or v[0][2:4] == v[1][2:4][::-1] for v in after.values()), "inverted adjacency")
    metrics = [geometry(nodes, tri) for tri in cells.values()]
    require(min(q for _,q,_ in metrics) >= 0.18-1e-10 and max(h for _,_,h in metrics) <= size*(1+1e-10),
            "mesh violates quality or global edge acceptance")
    require(math.isclose(math.fsum(a for a,_,_ in metrics),
                         math.fsum(geometry(nodes,t)[0] for t in original.values()), abs_tol=1e-10, rel_tol=0),
            "sheet area changed")


def solve(ccx, work, name, deck):
    # Request one additional output from the original physical case.
    require(deck.count("*END STEP") == 1, "expected one static step")
    (work/f"{name}.inp").write_text(deck.replace("*END STEP", "*EL PRINT, ELSET=SHEET,TOTALS=ONLY\nELSE\n*END STEP"))
    result = subprocess.run([ccx, "-i", name], cwd=work, text=True, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, env={**os.environ, "OMP_NUM_THREADS": "1"})
    require(result.returncode == 0 and "*ERROR" not in result.stdout and "Job finished" in result.stdout,
            result.stdout)
    u, reaction, energy, mode = {}, None, None, None
    for line in (work/f"{name}.dat").read_text().splitlines():
        words = line.split()
        if not words:
            continue
        if words[0] == "displacements" and "CUT_CLEARANCE" in words:
            mode = "u"
        elif words[:2] == ["total", "force"] and "OUTER" in words:
            mode = "rf"
        elif words[:3] == ["total", "internal", "energy"] and "SHEET" in words:
            mode = "energy"
        elif mode == "u":
            u[int(words[0])] = float(words[1])
        elif mode == "rf":
            reaction, mode = list(map(float, words)), None
        elif mode == "energy":
            energy, mode = float(words[0]), None
    _, _, loads, _ = read(deck)
    require(reaction is not None and math.dist(reaction, [-100.,0.,0.]) < 1e-5, f"bad reaction {reaction}")
    require(u.keys() == loads.keys(), "incomplete loaded rim output")
    work_nmm = math.fsum(force*u[node] for node, force in loads.items())
    require(energy is not None and energy > 0 and math.isclose(2*energy, work_nmm, rel_tol=2e-5),
            f"strain energy {energy} disagrees with external work {work_nmm}")
    return work_nmm/100, energy


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", default=ROOT/"target/release/forgecad", type=Path)
    parser.add_argument("--wasm", default=ROOT/"target/wasm32-wasip1/release/forgecad.wasm", type=Path)
    parser.add_argument("--ccx", default="ccx")
    args = parser.parse_args()
    commands = [[args.native.resolve()], [ROOT/"tools/wasi-run.mjs", args.wasm.resolve()]]
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        part, study, edited = work/PLATE.name, work/STUDY.name, work/"edited.fg"
        part.write_bytes(PLATE.read_bytes())
        study.write_text(STUDY.read_text() + CASE)
        base = export(commands, work, study, "base")
        nodes, cells, _, _ = read(base)
        boundary = next(v[0] for v in edges(cells).values() if len(v) == 1)
        for cmd in commands:
            failed = subprocess.run([*cmd, "fea", study, "--swap-edge", str(boundary[0]), str(boundary[1])],
                                    capture_output=True)
            require(failed.returncode != 0 and not failed.stdout, "boundary edge edit produced a recipe")
        pick = candidate(nodes, cells, 6.)
        args_swap = ["fea", study, "--swap-edge", str(pick[0]), str(pick[1])]
        recipes = [run(cmd, *args_swap) for cmd in commands]
        require(recipes[0] == recipes[1], "serialized edit differs between platforms")
        edited.write_bytes(recipes[0])
        changed = export(commands, work, edited, "changed")
        verify_edit(base, changed, pick, 6.)
        # Reopen the persisted recipe, author another change, then verify both changes survive export.
        _, changed_cells, _, _ = read(changed)
        second = candidate(nodes, changed_cells, 6., {pick[0], pick[2]})
        args_second = ["fea", edited, "--swap-edge", str(second[0]), str(second[1])]
        twice_recipes = [run(cli, *args_second) for cli in commands]
        require(twice_recipes[0] == twice_recipes[1], "second serialized edit differs between platforms")
        twice_study = work/"twice.fg"
        twice_study.write_bytes(twice_recipes[0])
        twice = export(commands, work, twice_study, "twice")
        verify_edit(changed, twice, second, 6.)

        responses = {}
        for name, deck in [("base", base), ("changed", changed), ("twice", twice)]:
            ux, energy = solve(args.ccx, work, name, deck)
            responses[name] = ux
            print(f"{name}: mean rim Ux {ux:.9g} mm, energy {energy:.9g} N mm")
        require(responses["base"] != responses["changed"], "finite edit produced no resolvable change")

        # Independently remesh the same CAD/load at two finer resolutions.
        # A pinned edit belongs to its original mesh, so re-use no old element index here.
        for level, h in enumerate((3., 1.5), 1):
            finer = (STUDY.read_text().replace("size_mm = 6", f"size_mm = {h:g}")
                     .replace("hole_size_mm = 1", f"hole_size_mm = {h/6:g}")
                     .replace("max_chord_mm = 0.01", f"max_chord_mm = {0.01*(h/6)**2:g}")
                     .replace("min_quality = 0.18", "min_quality = 0.15"))
            refined_study = work/f"refined{level}.fg"
            refined_study.write_text(finer + CASE)
            refined = export(commands, work, refined_study, f"refined{level}")
            ux, energy = solve(args.ccx, work, f"refined{level}", refined)
            responses[level] = ux
            print(f"{h:g} mm refinement: mean rim Ux {ux:.9g} mm, energy {energy:.9g} N mm")
        coarse_step = abs(responses[1] - responses["changed"])
        fine_step = abs(responses[2] - responses[1])
        require(0 < fine_step < coarse_step and fine_step/responses[2] < 0.03
                and abs(responses["base"]-responses["changed"]) < coarse_step,
                f"unexpected displacement sensitivity {responses}")
        part.write_text(PLATE.read_text().replace("width / 2", "width / 2 + 3"))
        require(export(commands, work, study, "revised-base") != base, "CAD change produced no valid revised mesh")
        # The swap is an anchored mesh control: on the revised part it reattaches or says why not,
        # and native and WASI write the same deck either way.
        revised = export(commands, work, edited, "revised-edited")
        require(revised != changed, "the revised CAD exported the old edited deck")
        report = subprocess.run([*commands[0], "fea", edited, "--inspect"], capture_output=True, check=True).stdout
        require(b"mesh control 1 swap at" in report, "the swap's fate on the revised CAD was not reported")
        part.write_bytes(PLATE.read_bytes())
        require(export(commands, work, edited, "restored") == changed, "restore did not recover exact edited deck")
        print(f"Validated element {pick[0]}, local edge {pick[1]}, neighbor {pick[2]}.")


if __name__ == "__main__":
    main()

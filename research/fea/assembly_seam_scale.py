"""Generate, export and verify a series of connected perforated shell assemblies."""
import argparse
from collections import Counter
from hashlib import sha256
import math
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile
import time

from assembly_seam_verify import FIXTURE, ROOT, TOTAL, cards
from connection_parity import WASI

COLUMNS = 4
PLACEMENT = (128, 64)
SEAM_WIDTH, SEAM_HEIGHT = 24, 20
TOLERANCE = 1e-8


def slot_origin(index):
    return 16 + (index % COLUMNS) * 32, 10 + (index // COLUMNS) * 28


def generate(work, count, size):
    work.mkdir()
    row_count = math.ceil(count / COLUMNS)
    width = 16 + (COLUMNS - 1) * 32 + SEAM_WIDTH + 16
    height = 10 + (row_count - 1) * 28 + SEAM_HEIGHT + 10
    ring = f"""shared gauge_mm = 2
shared k = ratio(0.44)
shared width = {width}
shared height = {height}
sketch plan(on: xy) {{ outline = rect(corner: (0, 0), size: (width, height)) }}
plate = sheet(plan, t: gauge_mm, r: gauge_mm, bend: kfactor(k))
"""
    assembly = [
        "assembly",
        f'frame = part("ring.fg", ground: true, at: pose(at: ({PLACEMENT[0]}mm, {PLACEMENT[1]}mm, 0)))',
    ]
    seams, groups = [], []
    for index in range(count):
        x, y = slot_origin(index)
        window, cut, plug = f"window_{index}", f"opening_{index}", f"plug_{index}"
        ring += f"""param {window}.x = {x}
param {window}.y = {y}
param {window}.w = {SEAM_WIDTH}
param {window}.h = {SEAM_HEIGHT}
sketch {window}(on: plate.top) {{ aperture = rect(corner: (x, y), size: (w, h)) }}
{cut} = cutout({window}, wall: plate)
"""
        assembly.append(f'{plug} = part("insert.fg", ground: true, '
                        f'at: pose(at: ({x + PLACEMENT[0]}mm, {y + PLACEMENT[1]}mm, 0)))')
        groups.append(f'"{cut}"')
        seams.append(f'("frame:{cut}", "{plug}:@outer")')
    (work / "ring.fg").write_text(ring)
    (work / "assembly.fg").write_text("\n".join(assembly) + "\n")
    (work / "ring_study.fg").write_text(
        (FIXTURE / "ring_study.fg").read_text().replace(
            '["opening"]', "[" + ", ".join(groups) + "]",
        ).replace("size_mm = 2", f"size_mm = {size:g}"),
    )
    (work / "insert.fg").write_text((FIXTURE / "insert.fg").read_text())
    (work / "insert_study.fg").write_text(
        (FIXTURE / "insert_study.fg").read_text()
        .replace("size_mm = 2", f"size_mm = {size:g}")
        .replace("hole_size_mm = 0.4", f"hole_size_mm = {size / 5:g}")
        .replace("max_chord_mm = 0.0025", f"max_chord_mm = {0.0025 * (size / 2)**2:g}"),
    )
    manifest = work / "study.fg"
    manifest.write_text(
        'structural\nassembly = "assembly.fg"\n'
        'shell_studies = {ring: "ring_study.fg", insert: "insert_study.fg"}\n'
        'seams = [\n  ' + ',\n  '.join(seams) + '\n]\n'
        'static_cases = {pull: {fixed_translations: ["frame:@outer"], '
        f'rim_forces: [{{on: "plug_{count - 1}:bore", total_n: ({TOTAL:g}, 0, 0)}}]}}}}\n',
    )
    return manifest, width, height


def export(binary, manifest, deck):
    with tempfile.TemporaryFile() as log:
        start = time.monotonic()
        with subprocess.Popen([binary, "fea", manifest, "--assembly-case-deck", "pull", deck],
                              stdout=log, stderr=subprocess.STDOUT) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        elapsed = time.monotonic() - start
        log.seek(0)
        return child.returncode, log.read().decode(), elapsed, usage.ru_maxrss / 1024


def report_count(report, label):
    match = re.search(rf"^{label} (\d+)$", report, re.M)
    if match is None:
        raise ValueError(f"missing {label}: {report}")
    return int(match[1])


def read_case(deck):
    nodes, parts, sets, loads = {}, [], {}, {}
    fixed = loaded = None
    for name, options, rows in cards(deck):
        if name == "*NODE":
            nodes.update((int(n), tuple(map(float, xyz))) for n, *xyz in rows)
        elif name == "*ELEMENT":
            if options.get("TYPE") != "S3":
                raise ValueError(f"expected S3 elements, got {options}")
            parts.append([tuple(map(int, vertices)) for _, *vertices in rows])
        elif name == "*NSET":
            sets[options["NSET"]] = {int(node) for row in rows for node in row}
        elif name == "*BOUNDARY":
            (target, low, high, *values), = rows
            if (low, high) != ("1", "3") or any(float(value) != 0 for value in values):
                raise ValueError(f"unexpected restraints {rows}")
            fixed = target.upper()
        elif name == "*CLOAD":
            for node, dof, force in rows:
                if dof != "1" or int(node) in loads:
                    raise ValueError(f"unexpected load {node}, {dof}, {force}")
                loads[int(node)] = float(force)
        elif name == "*NODE PRINT" and rows == [["U"]]:
            loaded = options["NSET"]
        elif name == "*NODE PRINT" and rows == [["RF"]]:
            if options["NSET"] != fixed or options.get("TOTALS") != "ONLY":
                raise ValueError("unexpected reaction output")
    if fixed not in sets or loaded not in sets or loads.keys() != sets[loaded]:
        raise ValueError("inconsistent support or displacement sets")
    return nodes, parts, fixed, loaded, sets[fixed], loads


def free_edges(cells):
    counts = Counter(tuple(sorted((a, b))) for a, b, c in cells
                     for a, b in ((a, b), (b, c), (c, a)))
    if any(n > 2 for n in counts.values()):
        raise ValueError("nonmanifold shell occurrence")
    return {edge for edge, n in counts.items() if n == 1}


def validate(deck, count, size, extent, bore_shift=0):
    nodes, parts, fixed_name, load_name, fixed, loads = read_case(deck)
    if len(parts) != count + 1:
        raise ValueError(f"expected {count + 1} occurrence regions, got {len(parts)}")
    node_sets = [{node for cell in cells for node in cell} for cells in parts]
    frame = parts.pop(0)
    frame_nodes = node_sets.pop(0)
    perimeter = free_edges(frame)
    # Parts need not be ordered numerically by occurrence name.
    slot_by_node = {}
    want_nodes = 2 * (math.ceil(SEAM_WIDTH / size) + math.ceil(SEAM_HEIGHT / size))
    for cells, used in zip(parts, node_sets):
        x = min(nodes[node][0] for node in used) - PLACEMENT[0]
        y = min(nodes[node][1] for node in used) - PLACEMENT[1]
        index = round((y - 10) / 28) * COLUMNS + round((x - 16) / 32)
        if not 0 <= index < count or index in slot_by_node or (x, y) != slot_origin(index):
            raise ValueError(f"unexpected or repeated insert at {(x, y)}")
        shared = frame_nodes & used
        slot_edges = {edge for edge in free_edges(cells) if set(edge) <= shared}
        if (len(shared) != want_nodes or len(slot_edges) != want_nodes
                or {n for edge in slot_edges for n in edge} != shared
                or not slot_edges <= perimeter):
            raise ValueError(f"slot {index} did not join all {want_nodes} seam nodes and edges")
        perimeter.difference_update(slot_edges)
        slot_by_node[index] = used - shared
    if not fixed or fixed != {n for edge in perimeter for n in edge}:
        raise ValueError("fixed nodes do not match the remaining free edges of the frame")
    width, height = extent
    for node in fixed:
        x, y, z = nodes[node]
        x -= PLACEMENT[0]
        y -= PLACEMENT[1]
        if min(abs(x), abs(y), abs(x - width), abs(y - height)) > TOLERANCE or z != -1:
            raise ValueError(f"support moved off the exterior: {node}")
    if not loads or not loads.keys() <= slot_by_node[count - 1]:
        raise ValueError("load did not resolve to the far insert")
    x, y = slot_origin(count - 1)
    center = (x + PLACEMENT[0] + 13 + bore_shift, y + PLACEMENT[1] + 9)
    for node, load in loads.items():
        px, py, pz = nodes[node]
        if abs(math.dist((px, py), center) - 3) > TOLERANCE or pz != -1 or load <= 0:
            raise ValueError(f"load on {node} does not follow the bore")
    if not math.isclose(math.fsum(loads.values()), TOTAL, rel_tol=1e-12):
        raise ValueError("bad applied resultant")
    return len(nodes), len(frame) + sum(map(len, parts)), fixed_name, load_name, loads


def verify_reaction(ccx, deck, fixed, loaded, loads):
    completed = subprocess.run(
        [ccx, "-i", deck.stem], cwd=deck.parent, text=True,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        env={**os.environ, "OMP_NUM_THREADS": "1"},
    )
    if completed.returncode or "*ERROR" in completed.stdout or "Job finished" not in completed.stdout:
        raise RuntimeError(completed.stdout)
    reaction, displacements, mode = None, {}, None
    for line in deck.with_suffix(".dat").read_text().splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "displacements":
            mode = "U" if loaded in fields else None
        elif fields[:2] == ["total", "force"]:
            mode = "RF" if fixed in fields else None
        elif mode == "U":
            node, ux, _, _ = fields
            displacements[int(node)] = float(ux)
        elif mode == "RF":
            reaction, mode = tuple(map(float, fields)), None
    if displacements.keys() != loads.keys() or reaction is None:
        raise ValueError("incomplete CalculiX result")
    residual = math.dist(reaction, (-TOTAL, 0, 0))
    ux = math.fsum(force * displacements[node] for node, force in loads.items()) / TOTAL
    if not math.isfinite(residual) or residual > 1e-5 or not math.isfinite(ux) or ux <= 0:
        raise ValueError(f"incorrect reaction or displacement: {reaction}, {ux} mm")
    return residual, ux


def revisions(binary, work, manifest, count, size, extent):
    insert = work / "insert.fg"
    baseline = insert.read_text()
    revised = baseline.replace("param pierce.x = 13", "param pierce.x = 14")
    if baseline == revised:
        raise ValueError("insert fixture bore parameter changed")
    insert.write_text(revised)
    revision = work / "revision.inp"
    code, report, _, _ = export(binary, manifest, revision)
    if code:
        raise RuntimeError(f"bore revision: {report}")
    validate(revision.read_text(), count, size, extent, bore_shift=1)

    assembly = work / "assembly.fg"
    lines = assembly.read_text().splitlines()
    last = f"plug_{count - 1} = "
    moved = [line.replace("mm, 0)))", "mm, 0.01mm)))") if line.startswith(last) else line
             for line in lines]
    if moved == lines:
        raise ValueError("could not offset the far insert")
    assembly.write_text("\n".join(moved) + "\n")
    gap = work / "gap.inp"
    code, report, _, _ = export(binary, manifest, gap)
    if (code != 1 or gap.exists() or "noncoincident seam node" not in report
            or f"frame:opening_{count - 1} to plug_{count - 1}:@outer" not in report):
        raise ValueError(f"far insert gap was not diagnosed: {report}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("counts", nargs="*", type=int, default=[16, 32, 64])
    parser.add_argument("--size-mm", type=float, default=2.0)
    parser.add_argument("--compare-wasi", action="store_true", help="also export and read the same assembly with the WASI release CLI")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--ccx", help="optional CalculiX command; solve the smallest requested assembly")
    args = parser.parse_args()
    if (min(args.counts) < COLUMNS or not math.isfinite(args.size_mm)
            or args.size_mm <= 0 or args.runs < 1):
        parser.error(f"counts must be at least {COLUMNS}, and size and runs must be positive")
    binary = args.binary.resolve()
    print("inserts,occurrence_regions,nodes,S3_elements,runs,median_s,peak_MiB,deck_bytes")
    checked_ccx = False
    with tempfile.TemporaryDirectory() as tmp:
        for trial, count in enumerate(args.counts):
            work = Path(tmp) / f"{count}-{trial}"
            manifest, width, height = generate(work, count, args.size_mm)
            extent = (width, height)
            deck = work / "scale.inp"
            elapsed, peaks, hashes = [], [], set()
            for _ in range(args.runs):
                code, report, duration, peak = export(binary, manifest, deck)
                if code:
                    raise RuntimeError(report)
                if (report_count(report, "shell occurrences") != count + 1
                        or report_count(report, "conforming seams") != count):
                    raise ValueError(report)
                elapsed.append(duration)
                peaks.append(peak)
                hashes.add(sha256(deck.read_bytes()).digest())
            if len(hashes) != 1:
                raise ValueError("fresh exports differed")
            if args.compare_wasi:
                second_deck = work / "wasi.inp"
                wasm_report = subprocess.check_output([*WASI, "fea", manifest, "--assembly-case-deck", "pull", second_deck], text=True)
                if report != wasm_report or sha256(second_deck.read_bytes()).digest() not in hashes:
                    raise ValueError("native and WASI assembly deck or report differ")
                native_check = subprocess.check_output([binary, "fea", deck, "--check-deck"])
                wasm_check = subprocess.check_output([*WASI, "fea", second_deck, "--check-deck"])
                if native_check != wasm_check:
                    raise ValueError("native and WASI assembly readbacks differ")
            nodes, cells, fixed, loaded, forces = validate(deck.read_text(), count, args.size_mm, extent)
            if report_count(report, "nodes") != nodes or report_count(report, "S3 triangles") != cells:
                raise ValueError("report counts differ from deck counts")
            print(f"{count},{count + 1},{nodes},{cells},{args.runs},{median(elapsed):.3f},"
                  f"{max(peaks):.1f},{deck.stat().st_size}", flush=True)
            if args.ccx and count == min(args.counts) and not checked_ccx:
                residual, ux = verify_reaction(args.ccx, deck, fixed, loaded, forces)
                print(f"  CalculiX mean bore Ux {ux:.9g} mm, force residual {residual:.3g} N")
                checked_ccx = True
            revisions(binary, work, manifest, count, args.size_mm, extent)
            print("  Revised bore exported; far-interface 0.01 mm gap refused.", flush=True)


if __name__ == "__main__":
    main()

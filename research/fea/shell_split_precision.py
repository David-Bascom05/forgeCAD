"""Exercise midpoint precision through native .fg editing and CalculiX deck export."""
import argparse
import math
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PART = """shared t = 0.01
sketch plan(on: xy) { outline = rect(corner: (0.0001220703125, -0.4998779296875), size: (0.5, 0.5)) }
plate = sheet(plan, t: t, r: t, bend: kfactor(ratio(0.44)))
"""
STUDY = """structural
part = "square.fg"
sheet = "plate"
size_mm = 2
smooth_passes = 0
min_quality = 0
young_mpa = 200000
poisson = 0.3
"""
SPLIT = re.compile(rb'\("split", \(([^()]*)\)\)')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(command, study, *args):
    return subprocess.run([*command, "fea", study, *map(str, args)], capture_output=True,
                          env=dict(os.environ, NODE_NO_WARNINGS="1"))


def export(command, study, deck):
    result = run(command, study, "--shell-deck", deck)
    require(result.returncode == 0, result.stderr.decode())
    return deck.read_bytes()


def read_deck(deck):
    nodes, cells = {}, {}
    section = None
    for line in deck.decode().splitlines():
        if line.startswith("*"):
            section = line.split(",")[0]
        elif section in ("*NODE", "*ELEMENT"):
            key, *values = line.split(",")
            table, parse = (nodes, float) if section == "*NODE" else (cells, int)
            require(int(key) not in table, f"duplicate solver ID {key}")
            table[int(key)] = tuple(map(parse, values))
    require(nodes and cells, "empty solver mesh")
    require(len(set(nodes.values())) == len(nodes), "distinct IDs have coincident solver coordinates")
    area = []
    for element, cell in cells.items():
        a, b, c = (nodes[i] for i in cell)
        twice = (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0])
        require(twice > 0 and math.isfinite(twice), f"collapsed or inverted solver element {element}")
        area.append(twice / 2)
    require(math.isclose(math.fsum(area), 0.25, rel_tol=1e-12), "sheet area changed")
    return nodes, cells


def interior_edges(nodes, cells):
    uses = {}
    for element, tri in cells.items():
        for edge, u in enumerate(tri):
            v = tri[(edge + 1) % 3]
            uses.setdefault(tuple(sorted((u, v))), []).append((element, edge + 1, u, v))
    return sorted((s for s in uses.values() if len(s) == 2),
                  key=lambda s: math.dist(nodes[s[0][2]], nodes[s[0][3]]), reverse=True)


def midpoint(nodes, cells, element, edge):
    cell = cells[element]
    u, v = nodes[cell[edge - 1]], nodes[cell[edge % 3]]
    return tuple((p + q) / 2 for p, q in zip(u, v))


def verify_refusal(command, study, deck, last, selected, alternate, steps):
    """A refused split is not offered; written into the text anyway, the study reports it as not
    reattached and still exports the last valid mesh."""
    require(export(command, study, deck) == last, "last valid solver deck changed on replay")
    nodes, cells = read_deck(last)
    result = run(command, study, "--split-edge", *selected)
    require(result.returncode != 0 and not result.stdout, "unrepresentable split was offered")
    require(b"solver" in result.stderr and b"edge split" in result.stderr, result.stderr.decode())
    allowed = run(command, study, "--split-edge", *alternate)
    require(allowed.returncode == 0, allowed.stderr.decode())
    edits = list(SPLIT.finditer(allowed.stdout))
    require(len(edits) == steps + 1, "unexpected ordered edit history")
    record = edits[-1]
    written = tuple(map(float, record.group(1).split(b",")))
    want = midpoint(nodes, cells, *alternate)
    require(math.dist(written, want) < 1e-9, f"wrong alternate edge: {written} vs {want}")
    place = ", ".join(repr(x) for x in midpoint(nodes, cells, *selected)).encode()
    denied = study.with_name("unrepresentable.fg")
    denied.write_bytes(allowed.stdout[:record.start(1)] + place + allowed.stdout[record.end(1):])
    require(export(command, denied, deck) == last, "an unrepresentable split changed the exported mesh")
    report = run(command, denied, "--inspect")
    require(report.returncode == 0, report.stderr.decode())
    line = next((l for l in report.stdout.decode().splitlines() if l.startswith(f"mesh control {steps + 1} split")), "")
    require("not reattached" in line, f"the refused split was not reported: {line!r}")
    return line


def verify(native, wasi, directory):
    (directory / "square.fg").write_text(PART)
    study = directory / "study.fg"
    study.write_text(STUDY)
    deck = directory / "square.inp"
    last = export(native, study, deck)
    nodes, cells = read_deck(last)
    edges = interior_edges(nodes, cells)
    require(len(nodes) == 4 and len(cells) == 2 and len(edges) == 1, "expected two S3 triangles")
    # Pick the corner near zero. The short decimal fields eventually lose
    # part of this diagonal even while its binary64 midpoint remains distinct.
    element, edge, _, _ = min(edges[0], key=lambda side: nodes[side[2]])
    for step in range(1, 70):
        result = run(native, study, "--split-edge", element, edge)
        if result.returncode:
            require(step > 8, f"ordinary bisection failed at step {step}")
            break
        study.write_bytes(result.stdout)
        last = export(native, study, deck)
        revised, children = read_deck(last)
        require(len(revised) == len(nodes) + 1 and len(children) == len(cells) + 2,
                "split added the wrong number of nodes or cells")
        require(all(revised[i] == p for i, p in nodes.items()), "existing solver node moved")
        nodes, cells = revised, children
        # The retained parent's first two nodes are the endpoint and the new midpoint.
        edge = 1
    else:
        raise ValueError("the precision limit was never enforced")
    selected = (element, edge)
    for pair in interior_edges(nodes, cells):
        alternative = pair[0][:2]
        if alternative != selected and run(native, study, "--split-edge", *alternative).returncode == 0:
            break
    else:
        raise ValueError("no independent admissible edge remains for the export guard check")
    for name, command in [("native", native), ("WASI", wasi)]:
        if command:
            reason = verify_refusal(command, study, deck, last, selected, alternative, step - 1)
            print(f"{name}: {step - 1} verified splits, next edit refused and reported, previous mesh kept. {reason}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--compare-wasi", action="store_true",
                        help="replay the last valid and first refused histories on WASI")
    parser.add_argument("--wasm", type=Path, default=ROOT / "target/wasm32-wasip1/release/forgecad.wasm")
    args = parser.parse_args()
    wasi = [ROOT / "tools/wasi-run.mjs", args.wasm.resolve()] if args.compare_wasi else None
    with tempfile.TemporaryDirectory(prefix="forge-s3-precision-") as work:
        verify([args.native.resolve()], wasi, Path(work))


if __name__ == "__main__":
    main()

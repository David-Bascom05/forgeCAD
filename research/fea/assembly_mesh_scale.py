"""Measure definition meshing and assignment after changing one sheet in a repeated assembly."""
import argparse
import math
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import sys
import tempfile

from assembly_scale import inspect
from connection_parity import WASI
from imported_plate_parity import cards, compare

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "examples/structural"


def write_sheets(work, definitions):
    plate = (FIXTURES / "shell_plate.fg").read_text()
    study = (FIXTURES / "shell_plate_study.fg").read_text()
    (work / "plate.fg").write_text(plate)
    (work / "plate_study.fg").write_text(study.replace("shell_plate.fg", "plate.fg"))
    (work / "channel.fg").write_text((FIXTURES / "slotted_channel.fg").read_text())
    (work / "channel_study.fg").write_text((FIXTURES / "slotted_channel_study.fg").read_text()
                                            .replace("slotted_channel.fg", "channel.fg"))
    labels = ["plate", "channel"]
    for i in range(2, definitions):
        label = f"plate_{i}"
        # Every additional source has a distinct gauge and one of two plate widths.
        width = 96 if i % 2 else 60
        source = plate.replace("shared t = 2", f"shared t = {1.5+i/1000:.3f}")
        source = source.replace("shared width = 60", f"shared width = {width}")
        (work / f"{label}.fg").write_text(source)
        (work / f"{label}_study.fg").write_text(study.replace("shell_plate.fg", f"{label}.fg"))
        labels.append(label)
    return labels


def export_plate(binary, work, label, width, bore):
    source = (FIXTURES / "imported_plate/plate.fg").read_text()
    source = source.replace("size: (64, 36)", f"size: ({width}, 36)").replace("pt(29, 6)", f"pt({bore[0]}, {bore[1]})")
    stock = work / f"{label}_stock.fg"
    stock.write_text(source)
    subprocess.run([binary, "export", stock, "ap242", "-o", work / f"{label}.step"], check=True, capture_output=True)


def write_imported_sheets(work, definitions, binary):
    fixture = FIXTURES / "imported_plate"
    labels = ["plate", *(f"plate_{i}" for i in range(1, definitions))]
    for i, label in enumerate(labels):
        if i == 0:
            shutil.copyfile(fixture / "plate.step", work / "plate.step")
        else:
            export_plate(binary, work, label, 64 + i, (29, 6))
        (work / f"{label}.fg").write_text((fixture / "imported.fg").read_text().replace("plate.step", f"{label}.step"))
        (work / f"{label}_study.fg").write_text((fixture / "study.fg").read_text().replace("imported.fg", f"{label}.fg"))
    return labels


def write_model(work, count, definitions, imported_binary=None):
    if imported_binary:
        labels = write_imported_sheets(work, definitions, imported_binary)
    else:
        labels = write_sheets(work, definitions)
    axes = ", x: (0, 1, 0), z: (0, 0, 1)" if imported_binary else ""
    # Bound each document's size and give every sheet a distinct rigid placement.
    groups = []
    for first, second in zip(labels[::2], labels[1::2]):
        remaining = count // definitions
        while remaining:
            pairs = min(250, remaining)
            name = f"group_{first}_{pairs}.fg"
            (work / name).write_text(f'''assembly
for i in 0..{pairs} {{
  p = part("{first}.fg", ground: true, at: pose(at: (i * 220mm, 0, 0){axes}))
  c = part("{second}.fg", ground: true, at: pose(at: (i * 220mm + 110mm, 0, 0)))
}}
''')
            groups.append(f'g_{len(groups)} = subassembly("{name}", ground: true, at: pose(at: (0, {len(groups)*100}mm, 0)))')
            remaining -= pairs
    (work / "assembly.fg").write_text("assembly\n" + "\n".join(groups) + "\n")
    manifest = work / "analysis.fg"
    entries = ",\n".join(f'{name}: "{name}_study.fg"' for name in labels)
    manifest.write_text('structural\nassembly = "assembly.fg"\nshell_studies = {\n' + entries + '\n}\n')
    return manifest, labels


def value(report, key):
    match = re.search(rf"^{re.escape(key)} (\d+)$", report, re.MULTILINE)
    if match is None:
        raise ValueError(f"missing quantity {key!r} in {report[:1000]!r}")
    return int(match[1])


def counts(binary, work, name):
    report = subprocess.check_output([binary, "fea", work / f"{name}_study.fg", "--inspect"], text=True)
    return value(report, "nodes"), value(report, "S3 triangles")


def measure(binary, manifest, label, count, runs, labels):
    work = manifest.parent
    sizes = {n: counts(binary, work, n) for n in labels}
    expected = {"meshed definitions": len(labels), "assigned occurrences": count, "unassigned occurrences": 0,
                "instanced nodes": count//len(labels) * sum(a for a, _ in sizes.values()),
                "instanced S3 elements": count//len(labels) * sum(b for _, b in sizes.values())}
    times, peaks = [], []
    for _ in range(runs):
        code, out, elapsed, peak = inspect(binary, manifest, "--assembly-mesh")
        text = out.decode()
        if code:
            raise RuntimeError(text[:1000])
        for k, want in expected.items():
            if value(text, k) != want:
                raise ValueError((k, want, text))
        for name, (nodes, elements) in sizes.items():
            line = f"assigned {name} occurrences {count//len(labels)} nodes {nodes} S3 elements {elements} source "
            if not any(row.startswith(line) for row in text.splitlines()):
                raise ValueError(f"missing {line!r}: {text[:1000]}")
        times.append(elapsed)
        peaks.append(peak)
    print(f"{label},{count},{len(labels)},{expected['instanced nodes']},{expected['instanced S3 elements']},"
          f"{runs},{median(times):.4f},{max(peaks):.1f}", flush=True)
    return sizes


def check_imported_rim(binary, manifest, copies, bore):
    # Verify an actual nested occurrence's solved transform against the drawn placement,
    # then place all of its exported bore nodes without expanding the entire assembly.
    index = min(249, copies - 1)
    offset = index * 220
    listing = subprocess.check_output([binary, "fea", manifest, "--assembly-mesh", "--list"], text=True)
    placement = (f"occurrence g_0.p[{index}] assigned plate source plate.fg origin mm ({offset}, 0, 0) "
                 "x (0, 1, 0) z (0, 0, 1)")
    if placement not in listing.splitlines():
        raise ValueError(f"missing representative rotated STEP placement: {placement}")
    deck = manifest.parent / "rim.inp"
    subprocess.run([binary, "fea", manifest.parent / "plate_study.fg", "--shell-deck", deck],
                   capture_output=True, check=True)
    model = cards(deck.read_bytes())
    nodes = {int(i): tuple(map(float, xyz)) for i, *xyz in model["*NODE"]}
    local = [nodes[int(i)] for row in model["*NSET, NSET=CUT_CLEARANCE"] for i in row]
    rim = [(offset - y, x, z) for x, y, z in local]
    cx, cy = offset - bore[1], bore[0]
    if len(rim) < 3 or any(abs(math.hypot(x - cx, y - cy) - 4) > 1e-8 or abs(z - 1.5) > 1e-8 for x, y, z in rim):
        raise ValueError(f"placed STEP bore is not a radius-4 rim at {(cx, cy, 1.5)}")
    angles = sorted(math.atan2(y - cy, x - cx) for x, y, _ in rim)
    angles.append(angles[0] + math.tau)
    if any(4 * (1 - math.cos((b - a) / 2)) > 0.01 + 1e-8 for a, b in zip(angles, angles[1:])):
        raise ValueError("placed bore set does not cover the full rim at the specified chord tolerance")


def compare_assembly(binary, manifest):
    commands = [[binary], WASI]
    compare(commands, ["fea", manifest, "--assembly-mesh", "--list"])
    signature, _ = compare(commands, ["fea", manifest, "--mesh-signature"])
    print(f"Native/WASI placement listing and mesh signature match: {signature.decode().strip()}", file=sys.stderr)
    return signature


def check_shared_swap(binary, manifest, args, labels, baseline):
    commands = [[binary], WASI] if args.compare_wasi else [[binary]]
    def snapshot():
        listing, _ = compare(commands, ["fea", manifest, "--assembly-mesh", "--list"])
        signature, _ = compare(commands, ["fea", manifest, "--mesh-signature"])
        return listing, signature
    original_listing, original_sig = snapshot()
    study = manifest.with_name("plate_study.fg")
    original = study.read_bytes()
    edited, _ = compare(commands, ["fea", study, "--swap-edge", *map(str, args.swap_edge)])
    study.write_bytes(edited)
    changed = measure(binary, manifest, "swap-edge", args.occurrences, args.runs, labels)
    new_listing, new_sig = snapshot()
    if changed != baseline or new_listing != original_listing or new_sig == original_sig:
        raise ValueError("edge swap must change connectivity while preserving all counts and placements")
    study.write_bytes(original)
    if snapshot() != (original_listing, original_sig):
        raise ValueError("restoring the study failed to restore the assembly mesh")
    print("Edge-swap assembly signatures:", original_sig.decode().strip(), "->", new_sig.decode().strip(),
          file=sys.stderr)


def measure_placement(work, args):
    original = work / "assembly.fg"
    moved = work / "moved.fg"
    source = original.read_text()
    start = "(0, 0mm, 0)"
    if source.count(start) != 1:
        raise ValueError("expected one group at the origin")
    moved.write_text(source.replace(start, "(0, 55mm, 0)"))
    inputs = [original, moved, str(args.runs)]
    native = subprocess.check_output([args.placement_benchmark.resolve(), *inputs], text=True)
    print(native, end="")
    if args.compare_wasi:
        wasm = ROOT / "target/wasm32-wasip1/release/examples/assembly_placement.wasm"
        wasi = subprocess.check_output([ROOT / "tools/wasi-run.mjs", wasm, *inputs], text=True)
        fingerprints = r"^(?:Original|Revised) placements [0-9a-f]{32}$"
        expected = re.findall(fingerprints, native, re.MULTILINE)
        if len(expected) != 2 or re.findall(fingerprints, wasi, re.MULTILINE) != expected:
            raise ValueError("native and WASI solved placement fingerprints differ")
        print("WASI matched both native placement fingerprints.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--occurrences", type=int, default=50000)
    parser.add_argument("--definitions", type=int, default=2, help="even number of distinct sheet sources, each repeated equally")
    parser.add_argument("--compare-wasi", action="store_true", help="compare placement lists and mesh signatures with the WASI release CLI")
    parser.add_argument("--imported-plates", action="store_true", help="use exact STEP plates and replace one STEP file in place")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/forgecad")
    revision = parser.add_mutually_exclusive_group()
    revision.add_argument("--swap-edge", nargs=2, type=int, metavar=("ELEMENT", "LOCAL_EDGE"),
                          help="swap a diagonal on the first shared plate and verify all placements")
    revision.add_argument("--placement-benchmark", type=Path, metavar="EXAMPLE",
                        help="time a 55 mm group placement edit with the assembly_placement example")
    args = parser.parse_args()
    if args.definitions < 2 or args.definitions % 2 or args.occurrences < 1 or args.occurrences % args.definitions or args.runs < 1:
        parser.error("use an even definition count of at least two, an occurrence count divisible by it and at least one run")
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        manifest, labels = write_model(work, args.occurrences, args.definitions, binary if args.imported_plates else None)
        if args.placement_benchmark:
            measure_placement(work, args)
            return
        print("revision,occurrences,definitions,instanced_nodes,instanced_S3,runs,median_s,peak_MiB")
        baseline = measure(binary, manifest, "base", args.occurrences, args.runs, labels)
        if args.swap_edge:
            check_shared_swap(binary, manifest, args, labels, baseline)
            return
        if args.compare_wasi:
            original_signature = compare_assembly(binary, manifest)
        if args.imported_plates:
            check_imported_rim(binary, manifest, args.occurrences // args.definitions, (29, 6))
            export_plate(binary, work, "plate", 96, (36, 4))
            rejected = subprocess.run([binary, "fea", manifest, "--assembly-mesh"], capture_output=True)
            if rejected.returncode == 0 or b"bore_center_mm does not match a through-bore" not in rejected.stderr:
                raise ValueError(f"expected the replaced STEP to invalidate its old bore selector: {rejected.stderr[:500]!r}")
            study = work / "plate_study.fg"
            study.write_text(study.read_text().replace("29, 6, 1.5", "36, 4, 1.5"))
        else:
            part = work / "plate.fg"
            part.write_text(part.read_text().replace("shared width = 60", "shared width = 96"))
        revised = measure(binary, manifest, "wider-plate", args.occurrences, args.runs, labels)
        if args.compare_wasi:
            if compare_assembly(binary, manifest) == original_signature:
                raise ValueError("assembly mesh signature did not change after replacing geometry")
        if args.imported_plates:
            check_imported_rim(binary, manifest, args.occurrences // args.definitions, (36, 4))
        if baseline["plate"] == revised["plate"] or any(baseline[n] != revised[n] for n in labels if n != "plate"):
            raise ValueError("unexpected per-definition revision response")


if __name__ == "__main__":
    main()

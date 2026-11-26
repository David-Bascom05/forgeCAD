"""Measure definition meshing and assignment after changing one sheet in a repeated assembly."""
import argparse
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile

from assembly_scale import inspect
from connection_parity import compare

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "examples/structural"


def write_model(work, count, definitions):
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
    # Bound each document's size and give every sheet a distinct rigid placement.
    groups = []
    for first, second in zip(labels[::2], labels[1::2]):
        remaining = count // definitions
        while remaining:
            pairs = min(250, remaining)
            name = f"group_{first}_{pairs}.fg"
            (work / name).write_text(f'''assembly
for i in 0..{pairs} {{
  p = part("{first}.fg", ground: true, at: pose(at: (i * 220mm, 0, 0)))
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
    parser.add_argument("--compare-wasi", action="store_true", help="compare full placement lists with the WASI release CLI")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--placement-benchmark", type=Path, metavar="EXAMPLE",
                        help="time a 55 mm group placement edit with the assembly_placement example")
    args = parser.parse_args()
    if args.definitions < 2 or args.definitions % 2 or args.occurrences < 1 or args.occurrences % args.definitions or args.runs < 1:
        parser.error("use an even definition count of at least two, an occurrence count divisible by it and at least one run")
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        manifest, labels = write_model(work, args.occurrences, args.definitions)
        if args.placement_benchmark:
            measure_placement(work, args)
            return
        print("revision,occurrences,definitions,instanced_nodes,instanced_S3,runs,median_s,peak_MiB")
        baseline = measure(binary, manifest, "base", args.occurrences, args.runs, labels)
        if args.compare_wasi:
            compare([manifest, "--assembly-mesh", "--list"])
        part = work / "plate.fg"
        part.write_text(part.read_text().replace("shared width = 60", "shared width = 96"))
        revised = measure(binary, manifest, "wider-plate", args.occurrences, args.runs, labels)
        if args.compare_wasi:
            compare([manifest, "--assembly-mesh", "--list"])
        if baseline["plate"] == revised["plate"] or any(baseline[n] != revised[n] for n in labels if n != "plate"):
            raise ValueError("unexpected per-definition revision response")


if __name__ == "__main__":
    main()

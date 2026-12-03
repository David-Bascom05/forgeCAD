"""Linux scale check for the current single-occurrence FEA inspector.

Run from any directory after building the release CLI. Each case adds mounted screw pairs
to a temporary copy of the rack. A case is occurrences:definitions, e.g. 1000:100.
"""
import argparse
import os
import re
from pathlib import Path
import shutil
from statistics import median
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
RACK = ROOT / "examples/rack18u"


def inspect(binary, study, flag="--inspect"):
    # wait4 returns the peak RSS of this specific process, including its worker threads.
    with tempfile.TemporaryFile() as log:
        start = time.monotonic()
        with subprocess.Popen([binary, "fea", study, flag], stdout=log,
                              stderr=subprocess.STDOUT) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        elapsed = time.monotonic() - start
        log.seek(0)
        return child.returncode, log.read(), elapsed, usage.ru_maxrss / 1024


def mounted_pairs(root, count, definitions, nested):
    if (count, definitions) == (0, 0):
        return ""
    if definitions < 1 or count < 2 or count % (2 * definitions):
        raise ValueError("each definition needs the same whole number of mounted pairs")
    per_group = count // (2 * definitions)
    template = (RACK / "hw/iso7380_m6x12.fg").read_text()
    groups = []
    for group in range(definitions):
        filename = "iso7380_m6x12.fg"
        if group:
            filename = f"scale_screw_{group}.fg"
            # Each new file describes genuinely different geometry. The volume expectation
            # in the catalog file applies to the original length only.
            text = template.replace("shared l = 12 ", f"shared l = {12 + group / 100:.2f} ")
            assert text != template
            (root / "hw" / filename).write_text(
                "\n".join(line for line in text.splitlines() if not line.startswith("expect volume")) + "\n"
            )
        group_source = f'''
for i in 0..{per_group} {{
  base_{group} = part("../hw/{filename}", ground: true, at: pose(at: ({1000 + group * per_group * 10}mm + i * 10mm, 0, 0)))
  bolt_{group} = part("../hw/{filename}")
  mate_{group} = fastened(bolt_{group}.head, base_{group}.head)
}}
'''
        if nested:
            group_file = f"scale_group_{group}.fg"
            (root / "asm" / group_file).write_text("assembly\n" + group_source)
            groups.append(f'\nmodule_{group} = subassembly("{group_file}", ground: true)\n')
        else:
            groups.append(group_source)
    return "".join(groups)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases", nargs="*", default=["1000:1", "10000:1", "1000:100"])
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--connections", action="store_true", help="audit all joints and both hinge studies")
    parser.add_argument("--nested", action="store_true", help="place each group in a subassembly")
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "rack"
        shutil.copytree(RACK, root)
        assembly = root / "asm/rack.fg"
        study = root / "asm/hinge_lower_study.fg"
        hinge = root / "panels/hinge_bracket.fg"
        original, aligned = assembly.read_text(), hinge.read_text()
        original_study = study.read_text()
        target = root / "asm/hinge_connections.fg" if args.connections else study
        flag = "--connections" if args.connections else "--inspect"
        drifted = aligned.replace("bore = circle((0, 0)", "bore = circle((2, 0)")
        assert drifted != aligned
        reference = None
        print("extra_occurrences,definitions,extra_joints,runs,median_s,peak_MiB", flush=True)
        for case in ["0:0", *args.cases]:
            count, definitions = map(int, case.split(":"))
            study.write_text(original_study)
            assembly.write_text(original + mounted_pairs(root, count, definitions, args.nested))
            hinge.write_text(aligned)
            times, peaks = [], []
            for _ in range(args.runs):
                code, report, elapsed, rss = inspect(binary, target, flag)
                if code:
                    raise RuntimeError(f"{case}: {report[:600].decode(errors='replace')}")
                if args.connections:
                    resolved = re.search(rb"(\d+) resolved joints/constraints", report)
                    if not resolved or b"2 passed geometry studies; 0 issue rows" not in report:
                        raise RuntimeError(f"{case}: incomplete audit: {report!r}")
                    observed = int(resolved[1])
                    if reference is None:
                        reference = observed
                    if observed != reference + count // 2:
                        raise RuntimeError(f"{case}: expected {reference + count // 2} resolved joints, got {observed}")
                else:
                    if reference is None:
                        assert b"48.430792 mm2" in report and report.count(b"38.980882 mm2") == 2
                        reference = report
                    if report != reference:
                        raise RuntimeError(f"{case}: inspection changed after adding unrelated parts")
                times.append(elapsed)
                peaks.append(rss)
            if count:
                # Point the load at the last synthetic bolt. Both endpoints and that joint
                # must exist and resolve before this can fail on physical alignment.
                suffix = f"{definitions - 1}[{count // (2 * definitions) - 1}]"
                owner = f"module_{definitions - 1}." if args.nested else ""
                bolt = f"{owner}bolt_{suffix}"
                misplaced = original_study.replace('"f_pin_b"', f'"{bolt}"').replace(
                    '"f_at_pin_b", "clamp", "f_door.pin_bot"',
                    f'"{owner}mate_{suffix}", "head", "{owner}base_{suffix}.head"',
                )
                probe = study if args.connections else root / "asm/last_bolt_study.fg"
                probe.write_text(misplaced)
                code, report, _, _ = inspect(binary, target if args.connections else probe, flag)
                if code == 0 or f"load carrier {bolt}.head:".encode() not in report:
                    raise RuntimeError(f"{case}: misplaced load carrier diagnostic: {report!r}")
            study.write_text(original_study)
            hinge.write_text(drifted)
            code, report, _, _ = inspect(binary, target, flag)
            if code == 0 or b"bore axis offset 2.000000 mm" not in report:
                raise RuntimeError(f"{case}: missed 2 mm bore drift: {report!r}")
            if args.connections and not all(b"issue study hinge_" + side + b"_study.fg" in report for side in [b"lower", b"upper"]):
                raise RuntimeError(f"{case}: missing a failed hinge in the audit")
            print(f"{count},{definitions},{count//2},{args.runs},{median(times):.3f},{max(peaks):.1f}", flush=True)


if __name__ == "__main__":
    main()

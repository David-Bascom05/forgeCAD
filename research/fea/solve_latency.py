"""Time native Tet10 analysis on the repository's authored solids with repeated loads."""
import argparse
import math
from pathlib import Path
import re
from statistics import median
import subprocess

ROOT = Path(__file__).resolve().parents[2]
STUDIES = [
    ROOT / "examples/machined/bracket_fea.fg",
    ROOT / "examples/structural/bracket_pressure_study.fg",
    ROOT / "examples/structural/vm25/internal_pressure.fg",
]
STAGES = {
    "cad_mesh": r"FEA CAD evaluation and meshing ms",
    "prepare": r"FEA operator assembly and factorization ms",
    "solve_fields": r"FEA scale [^ ]+ load solve and field recovery ms",
    "check_report": r"FEA scale [^ ]+ CAD checks, probe sampling and report ms",
}


def timed_study(binary, study, runs):
    factors = "1,0.5,1.5,0.75"
    times = {key: [] for key in STAGES}
    reference = None
    for attempt in range(runs + 1):
        result = subprocess.run([binary, "fea", study, "--load-scales", factors, "--timings"],
                                capture_output=True, text=True, check=True)
        if reference is None:
            reference = result.stdout
        if reference != result.stdout:
            raise ValueError(f"Repeated solves changed the analysis report for {study}")
        for key, pattern in STAGES.items():
            group = [float(t) for t in re.findall(rf"^{pattern} ([0-9.]+)$", result.stderr, re.M)]
            expected = 4 if key in ("solve_fields", "check_report") else 1
            if len(group) != expected or any(not math.isfinite(t) for t in group):
                raise ValueError(f"Expected {expected} samples for {key}: {result.stderr}")
            if attempt:
                times[key].extend(group)
    cells = int(re.search(r"^Tet10 elements (\d+)$", reference, re.M)[1])
    nodes = int(re.search(r"^nodes (\d+)$", reference, re.M)[1])
    for key, values in times.items():
        values.sort()
        print(f"{study.name},{cells},{nodes},{key},{len(values)},{median(values):.3f},"
              f"{values[math.ceil(0.95 * len(values)) - 1]:.3f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--runs", type=int, default=20, help="processes per study after warm-up")
    parser.add_argument("studies", type=Path, nargs="*", default=STUDIES)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    print("study,tet10,nodes,phase,samples,p50_ms,p95_ms")
    for study in args.studies:
        timed_study(args.binary.resolve(), study.resolve(), args.runs)


if __name__ == "__main__":
    main()

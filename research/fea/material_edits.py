"""Check material revisions against fresh Tet10 solves and measure actual edit-to-fields time."""
import argparse
import math
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import tempfile

from solve_latency import ROOT, STUDIES


def cli(command, *args):
    return subprocess.run([*command, "fea", *args], capture_output=True, check=True)


def field(source, name):
    return re.search(rf'^{name} = (.+)$', source, re.M)[1]


def timed_math(stderr, materials):
    values = {}
    for row, phase, ms in re.findall(rb'^FEA material (\d+) (.+?) ms (\S+)$', stderr, re.M):
        key = int(row), phase
        if key in values:
            raise ValueError(f"duplicate timer {key}")
        sample = float(ms)
        if not math.isfinite(sample) or sample < 0:
            raise ValueError(f"invalid duration {sample}")
        values[key] = sample
    return [values[i, b"stiffness preparation"] + values[i, b"load solve and field recovery"]
            for i in range(1, len(materials) + 1)]


def physical_fields(vtk):
    geometry, fields = vtk.split(b"VECTORS displacement_mm double\n")
    nodes = int(re.search(rb'POINT_DATA (\d+)\n$', geometry)[1])
    rows = fields.splitlines()
    displacement = [float(x) for line in rows[:nodes] for x in line.split()]
    stress = [float(x) for line in rows[nodes:] if line and line[0] in b"-+.0123456789"
              for x in line.split()]
    if len(displacement) != 3 * nodes or not stress:
        raise ValueError("incomplete displacement or stress field in VTK export")
    return geometry, displacement, stress


def check_modulus_scaling(old, new, ratio):
    # Uniform linear elasticity at fixed Poisson ratio gives u_new = u_old E_old/E_new
    # and the same stress at every integration/recovery point for a prescribed load.
    if old[0] != new[0]:
        raise ValueError("changing the material changed the mesh")
    for label, before, after, scale in (("displacement", old[1], new[1], ratio),
                                        ("stress", old[2], new[2], 1.)):
        peak = max(abs(x) for x in after)
        error = max(abs(a * scale - b) for a, b in zip(before, after, strict=True))
        if not (peak > 0 and math.isfinite(peak) and error <= 1e-8 * peak):
            raise ValueError(f"{label} violates elastic modulus scaling: error {error}, peak {peak}")


def verify(work, study, native, wasm, runs):
    source = study.read_text()
    stock = field(source, "young_mpa"), field(source, "poisson")
    values = [stock, ("70000", stock[1]), ("70000", "0.23"), stock]
    part = field(source, "part").strip('"')
    # Preserve the relative path text, including ../machined on the pressure bracket.
    directory = work / study.relative_to(ROOT).parent
    directory.mkdir(parents=True, exist_ok=True)
    (directory / part).parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(study.parent / part, directory / part)
    path = directory / study.name
    path.write_text(source)
    if study == STUDIES[0]:
        for bad in ("", "0:0.25", "70000:0.5", "nan:0", "70000:0.3,", "70000:0.3,1.7976931348623157e308:0.49"):
            result = subprocess.run([*native, "fea", path, "--materials", bad], capture_output=True)
            if not result.returncode or result.stdout or not result.stderr:
                raise ValueError(f"expected an atomic rejection of material list {bad!r}")
    fresh = directory / "fresh_material.fg"
    expected = bytearray()
    initial_fields = []
    for i, (young, nu) in enumerate(values):
        new = re.sub(r'^young_mpa = .+$', 'young_mpa = ' + young, source, flags=re.M)
        fresh.write_text(re.sub(r'^poisson = .+$', 'poisson = ' + nu, new, flags=re.M))
        if i < 2:
            vtk = directory / "elasticity.vtk"
            ref = cli(native, fresh, "--vtk", vtk).stdout
            initial_fields.append(physical_fields(vtk.read_bytes()))
        else:
            ref = cli(native, fresh).stdout
        # The CLI prints the shortest round-tripping representation of each value.
        display = [str(float(n)).removesuffix(".0") for n in [young, nu]]
        expected.extend(("material " + ":".join(display) + "\n").encode() + ref)
    check_modulus_scaling(*initial_fields, float(stock[0]) / 70000.)
    sequence = ",".join(f"{e}:{nu}" for e, nu in values)
    if wasm is not None and cli(wasm, path, "--materials", sequence).stdout != expected:
        raise ValueError(f"WASI material fields/report differ from a fresh native solve: {study}")
    samples = [[] for _ in values]
    for i in range(runs + 1):
        result = cli(native, path, "--materials", sequence, "--timings")
        if result.stdout != expected:
            raise ValueError(f"material fields/report differ from a fresh native solve: {study}")
        durations = timed_math(result.stderr, values)
        if i:
            for observations, value in zip(samples, durations):
                observations.append(value)
    for label, observations in zip(("initial", "Young", "Poisson", "restore"), samples):
        p95 = sorted(observations)[math.ceil(.95 * runs) - 1]
        print(f"{study.name},{label},{runs},{statistics.median(observations):.3f},{p95:.3f},"
              f"{sum(x < 16 for x in observations)}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", type=Path, default=ROOT / "target/release/forgecad")
    parser.add_argument("--compare-wasi", action="store_true")
    parser.add_argument("--runs", type=int, default=32)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    native = [args.native.resolve()]
    wasm = [ROOT / "tools/wasi-run.mjs", ROOT / "target/wasm32-wasip1/release/forgecad.wasm"] if args.compare_wasi else None
    print("study,material_change,samples,math_p50_ms,math_p95_ms,below_16_ms")
    with tempfile.TemporaryDirectory(prefix="forge-materials-") as tmp:
        for study in STUDIES:
            verify(Path(tmp), study, native, wasm, args.runs)


if __name__ == "__main__":
    main()

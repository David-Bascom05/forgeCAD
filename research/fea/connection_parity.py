"""Compare the native and WASI release CLIs on the rack, including piped output and failure."""
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
NATIVE = [ROOT / "target/release/forgecad"]
WASI = [ROOT / "tools/wasi-run.mjs", ROOT / "target/wasm32-wasip1/release/forgecad.wasm"]


def compare(args, expected_status=0):
    reports = []
    for command in (NATIVE, WASI):
        # Use pipes here. A file redirect would miss truncated output above the pipe capacity.
        proc = subprocess.run([*command, "fea", *args], capture_output=True)
        if proc.returncode != expected_status:
            raise RuntimeError(f"{command[0]} exited {proc.returncode}: {proc.stderr[:1500]!r}")
        if expected_status:
            # Node emits its own experimental WASI warning on stderr.
            start = proc.stderr.index(b"FEA:")
            reports.append(proc.stderr[start:])
        else:
            reports.append(proc.stdout)
    if reports[0] != reports[1]:
        raise RuntimeError(f"native and WASI reports differ for {args}")
    return reports[0]


def main():
    with tempfile.TemporaryDirectory() as tmp:
        rack = Path(tmp) / "rack18u"
        shutil.copytree(ROOT / "examples/rack18u", rack)
        manifest = rack / "asm/hinge_connections.fg"
        listing = compare([manifest, "--connections", "--list"])
        assert len(listing) > 65536 and b"resolved joint f_door_f " in listing
        unchanged = compare([manifest, "--connections", "--compare", manifest])
        assert unchanged.count(b"reused study ") == 2
        for side in ("lower", "upper"):
            compare([rack / "asm" / f"hinge_{side}_study.fg", "--inspect"])
        bracket = rack / "panels/hinge_bracket.fg"
        bracket.write_text(bracket.read_text().replace("bore = circle((0, 0)", "bore = circle((2, 0)"))
        issues = compare([manifest, "--connections"], expected_status=1)
        assert issues.count(b"2.000000 mm") == 2
    print("Native and WASI connection reports match.")


if __name__ == "__main__":
    main()

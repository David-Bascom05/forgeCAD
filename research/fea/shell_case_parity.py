"""Compare native Linux and WASI static decks, inspection reports and binding errors."""
from hashlib import sha256
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
EXAMPLES = ROOT / "examples/structural"
NATIVE = [ROOT / "target/release/forgecad"]
WASI = [ROOT / "tools/wasi-run.mjs", ROOT / "target/wasm32-wasip1/release/forgecad.wasm"]


def check(work, label, study, case="transverse", expected_error=None):
    results = []
    for platform, command in (("native", NATIVE), ("wasi", WASI)):
        deck = work / f"{label}-{platform}.inp"
        run = subprocess.run([*command, "fea", study, "--case-deck", case, deck], capture_output=True)
        if expected_error:
            if run.returncode != 1 or expected_error not in run.stderr or deck.exists():
                raise ValueError((label, platform, run.stderr))
            results.append((run.stderr.split(b"FEA:", 1)[1], b""))
        else:
            run.check_returncode()
            inspect = subprocess.check_output([*command, "fea", study, "--inspect"])
            if inspect != run.stdout:
                raise ValueError(f"{platform} case inspection differs from its export")
            readback = subprocess.check_output([*command, "fea", deck, "--check-deck"])
            results.append((inspect + readback, deck.read_bytes()))
    if results[0] != results[1]:
        raise ValueError(f"{label} differs across platforms")
    print(label, "matching refusal" if expected_error else sha256(results[0][1]).hexdigest())


def main():
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        check(work, "hinge", EXAMPLES / "rack_hinge_shell_study.fg")
        study = work / "study.fg"
        channel = (EXAMPLES / "slotted_channel_study.fg").read_text()
        part = work / "slotted_channel.fg"
        source = (EXAMPLES / part.name).read_text()
        study.write_text(channel)
        part.write_text(source)
        check(work, "channel", study)
        part.write_text(source.replace("slot_start = 8", "slot_start = 11").replace("slot_width = 2", "slot_width = 3"))
        check(work, "revised-channel", study)
        study.write_text(channel.replace('on: "service_cut"', 'on: "deleted_cut"'))
        check(work, "missing-cut", study, expected_error=b"did not resolve")
        study.write_text(channel)
        check(work, "missing-case", study, case="missing", expected_error=b"unknown static case")


if __name__ == "__main__":
    main()

"""Compare native Linux and WASI static decks, inspection reports and binding errors."""
from hashlib import sha256
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
EXAMPLES = ROOT / "examples/structural"
NATIVE = [ROOT / "target/release/forgecad"]
WASI = [ROOT / "tools/wasi-run.mjs", ROOT / "target/wasm32-wasip1/release/forgecad.wasm"]


def check(work, label, study, case="transverse", expected_error=None, assembly=False):
    results = []
    for platform, command in (("native", NATIVE), ("wasi", WASI)):
        deck = work / f"{label}-{platform}.inp"
        flag = "--assembly-case-deck" if assembly else "--case-deck"
        run = subprocess.run([*command, "fea", study, flag, case, deck], capture_output=True)
        if expected_error:
            if run.returncode != 1 or expected_error not in run.stderr or deck.exists():
                raise ValueError((label, platform, run.stderr))
            results.append((run.stderr.split(b"FEA:", 1)[1], b""))
        else:
            run.check_returncode()
            inspect = run.stdout if assembly else subprocess.check_output([*command, "fea", study, "--inspect"])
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

        # The refined sizing and the CAD revision exercised in the editor acceptance test.
        plate = work / "shell_plate.fg"
        native_plate = (EXAMPLES / plate.name).read_text()
        recipe = (EXAMPLES / "shell_plate_study.fg").read_text()
        recipe = recipe.replace("min_quality = 0.18", "min_quality = 0.10").replace("hole_size_mm = 1", "hole_size_mm = 0.5")
        study.write_text(recipe + 'static_cases = {pull: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (100, 0, 0)}]}}\n')
        plate.write_text(native_plate)
        check(work, "editor-refined-bore", study, "pull")
        plate.write_text(native_plate.replace("width / 2", "39"))
        check(work, "editor-revised-bore", study, "pull")

        coupled = work / "coupled"
        shutil.copytree(EXAMPLES / "seam_plate", coupled)
        manifest = coupled / "study.fg"
        check(work, "joined-plate", manifest, "pull", assembly=True)
        insert = coupled / "insert_study.fg"
        original_insert = insert.read_text()
        insert.write_text(original_insert.replace("hole_size_mm = 0.4", "hole_size_mm = 0.1"))
        check(work, "editor-joined-insert", manifest, "pull", assembly=True)
        insert.write_text(original_insert)
        edits = [subprocess.check_output([*cli, "fea", insert, "--split-edge", "60", "1"]) for cli in (NATIVE, WASI)]
        if edits[0] != edits[1]:
            raise ValueError("coupled insert edit produced different guarded recipes")
        insert.write_bytes(edits[0])
        check(work, "refined-seam-adjacent-insert", manifest, "pull", assembly=True)
        insert.write_text(original_insert)
        scene = coupled / "assembly.fg"
        original = scene.read_text()
        rotated = original.replace("128mm, 64mm, 0))", "128mm, 64mm, 0), x: (0,1,0), z: (0,0,1))")
        rotated = rotated.replace("144mm, 74mm, 0))", "118mm, 80mm, 0), x: (0,1,0), z: (0,0,1))")
        scene.write_text(rotated)
        check(work, "rotated-join", manifest, "pull", assembly=True)
        scene.write_text(original.replace("144mm, 74mm, 0", "144mm, 74mm, 0.01mm"))
        check(work, "open-seam", manifest, "pull", b"noncoincident", assembly=True)


if __name__ == "__main__":
    main()

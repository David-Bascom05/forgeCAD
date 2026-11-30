"""Tests of the speed gate's rule for lines that only one side has (the owner, 2026-11-30: new
benchmarks must be addable, and none dropped quietly), in band.py and in gate.sh's and wasm.sh's
awk comparisons. Run: python3 tools/speed/test_band.py"""
import os, re, subprocess, sys, tempfile, unittest

HERE = os.path.dirname(os.path.abspath(__file__))


def write(lines):
    f = tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False)
    f.write("".join(l + "\n" for l in lines))
    f.close()
    return f.name


def band(base, now):
    r = subprocess.run([sys.executable, os.path.join(HERE, "band.py"), write(base), write(now)],
                       capture_output=True, text=True)
    return r.returncode, r.stdout


def awk_rule(script, *vars):
    """The comparison awk program in SCRIPT, as the gate runs it."""
    with open(os.path.join(HERE, script)) as f:
        src = f.read()
    m = re.search(r"awk (?:-v \S+ )*'(NR==FNR.*?exit bad\})'", src, re.S)
    assert m, f"no comparison in {script}"
    return m.group(1)


def awk(script, base, now, *vars):
    r = subprocess.run(["awk", *vars, awk_rule(script), write(base), write(now)],
                       capture_output=True, text=True)
    return r.returncode, r.stdout


class Band(unittest.TestCase):
    def test_judged_line_within_band_passes(self):
        code, out = band(["plate seq 1000000"], ["plate seq 1000001"])
        self.assertEqual(code, 0, out)

    def test_judged_line_over_band_fails(self):
        code, out = band(["plate seq 1000000"], ["plate seq 1010000"])
        self.assertEqual(code, 1, out)
        self.assertIn("OVER BAND", out)

    def test_new_line_is_a_candidate(self):
        code, out = band(["plate seq 1000000"], ["plate seq 1000000", "fan-board open 2935904897"])
        self.assertEqual(code, 0, out)
        self.assertIn("NEW (candidate, not judged)", out)
        self.assertIn("base 1000000", out.splitlines()[-1])  # not in the strict total

    def test_new_line_that_failed_fails(self):
        code, out = band(["plate seq 1000000"], ["plate seq 1000000", "fan-board open FAIL"])
        self.assertEqual(code, 1, out)

    def test_removed_line_fails(self):
        code, out = band(["plate seq 1000000", "shaft seq 2000000"], ["plate seq 1000000"])
        self.assertEqual(code, 1, out)
        self.assertIn("removed", out)


class GateSh(unittest.TestCase):
    V = ["-v", "strict=1", "-v", "syn= plate shaft "]

    def test_judged(self):
        self.assertEqual(awk("gate.sh", ["plate seq 100"], ["plate seq 100"], *self.V)[0], 0)
        self.assertEqual(awk("gate.sh", ["plate seq 100"], ["plate seq 101"], *self.V)[0], 1)

    def test_new_line_is_a_candidate(self):
        code, out = awk("gate.sh", ["plate seq 100"], ["plate seq 100", "fan-board open 5"], *self.V)
        self.assertEqual(code, 0, out)
        self.assertIn("NEW (candidate, not judged)", out)

    def test_removed_line_fails(self):
        code, out = awk("gate.sh", ["plate seq 100", "shaft seq 7"], ["plate seq 100"], *self.V)
        self.assertEqual(code, 1, out)
        self.assertIn("REMOVED", out)


class WasmSh(unittest.TestCase):
    def test_judged(self):
        self.assertEqual(awk("wasm.sh", ["plate seq 100"], ["plate seq 100 1 1 1 1"])[0], 0)
        self.assertEqual(awk("wasm.sh", ["plate seq 100"], ["plate seq 200 1 1 1 1"])[0], 1)

    def test_new_line_is_a_candidate(self):
        code, out = awk("wasm.sh", ["plate seq 100"],
                        ["plate seq 100 1 1 1 1", "shaft seq 9 1 1 1 1"])
        self.assertEqual(code, 0, out)
        self.assertIn("NEW (candidate, not judged)", out)

    def test_removed_line_fails(self):
        code, out = awk("wasm.sh", ["plate seq 100", "shaft seq 7"], ["plate seq 100 1 1 1 1"])
        self.assertEqual(code, 1, out)
        self.assertIn("REMOVED", out)


if __name__ == "__main__":
    unittest.main()

// node web/tests/fea_results.cjs OUT: a solid study solved in the browser editor. Solve, the von
// Mises and displacement contours with their legend, the deformed shape and a probed node; the
// largest von Mises stress the sheet gives is the one native forgecad's VTK output gives for the
// same study, and the CalculiX comparison says it needs the desktop app; the report saves. FORGE_WEB_SHOTS=DIR keeps web-fea-results-*.png at the three review sizes.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

const SIZES = [[1400, 860], [1600, 1000], [1024, 700]];
const place = (s, key) => s.places?.find((p) => p.name === `fea:${key}`)?.rect;
const ready = (s) => s.fea?.path === "/project/study.fg" && !s.fea.pending && !s.fea.error;
const state = (p, msg, test, ms = 300000) => t.until(p, (s) => ready(s) && test(s), msg, ms);
async function click(p, key) {
  const s = await state(p, `${key} control`, (s) => place(s, key)?.[2] > 0);
  const [x, y, w, h] = place(s, key);
  await p.mouse.click(x + w / 2, y + h / 2);
}
// a shot once the view's texture shows `drawn` (a drawn frame, not a timeout)
async function shot(p, name, [w, h], drawn) {
  await t.until(p, (s) => s.fea?.drawn === drawn, `view drawn as ${drawn}`, 120000);
  await t.pixels(p);
  await t.until(p, (s) => s.fea?.drawn === drawn, `view still ${drawn}`, 120000);
  const f = await t.pixels(p);
  console.log(name, `${w}x${h}`, t.shot(`web-fea-results-${name}-${w}x${h}.png`, f));
}

// the largest nodal von Mises stress in a forgecad VTK file's recovered_stress_MPa tensors
function maxVonMises(vtk) {
  const lines = fs.readFileSync(vtk, "utf8").split("\n");
  const start = lines.findIndex((l) => l.startsWith("TENSORS recovered_stress_MPa"));
  let max = 0;
  for (let i = start + 1; i + 2 < lines.length && /^[-\d]/.test(lines[i].trim()); i += 3) {
    const [r0, r1, r2] = [lines[i], lines[i + 1], lines[i + 2]].map((l) => l.trim().split(/\s+/).map(Number));
    const [xx, xy, zx, yy, yz, zz] = [r0[0], r0[1], r0[2], r1[1], r1[2], r2[2]];
    const d = (xx - yy) ** 2 + (yy - zz) ** 2 + (zz - xx) ** 2;
    max = Math.max(max, Math.sqrt(0.5 * d + 3 * (xy * xy + yz * yz + zx * zx)));
  }
  return max;
}

(async () => {
  const general = path.join(t.repo, "examples/structural/general_solid");
  const app = path.resolve(process.argv[2] ?? "web/out");
  let browser, server;
  try {
    browser = await t.browser();
    for (const size of SIZES) {
      const dir = t.tmpdir("fea-results");
      const study = path.join(dir, "study.fg");
      fs.copyFileSync(path.join(general, "blind_pocket.fg"), path.join(dir, "blind_pocket.fg"));
      fs.copyFileSync(path.join(general, "blind_pocket_study.fg"), study);
      const vtk = path.join(dir, "native.vtk");
      execFileSync(t.bins.forgecad, ["fea", study, "--case", "floor", "--vtk", vtk]);
      const native = maxVonMises(vtk);
      server = await t.serve(dir, app);
      const p = await t.page(browser, `${server.url}?open=study.fg&offscreen=${size[0]}x${size[1]}`, (p) => p.setViewportSize({ width: size[0], height: size[1] }));
      await t.until(p, (s) => s.ready, "application ready", 120000);
      await state(p, "solid meshed", (s) => place(s, "sample"));
      await click(p, "solve");
      const solved = await state(p, "solved", (s) => s.fea.max_von_mises !== null && !s.fea.solving && place(s, "result-max-stress"));
      // the VTK prints 17 significant digits; the editor keeps all of its own
      const shown = Number(solved.fea.max_von_mises);
      assert.ok(Math.abs(shown - native) <= 1e-12 * native, `${shown} vs native ${native}`);
      await click(p, "show-von-mises");
      await state(p, "von Mises shown", (s) => s.fea.shown === "VonMises" && place(s, "legend"));
      await shot(p, "von-mises", size, "VonMises");
      await click(p, "show-displacement");
      await click(p, "deformed");
      await state(p, "deformed displacement", (s) => s.fea.shown === "Displacement" && s.fea.deformed);
      await shot(p, "deformed", size, "Displacement deformed");
      await click(p, "nodes");
      await click(p, "sample");
      const probed = await state(p, "a node probed", (s) => place(s, "probe") && s.fea.selected_node > 0);
      // a probe on the whole mesh selects the node alone
      assert.equal(probed.fea.selected_element, null);
      await shot(p, "probe", size, "Displacement deformed");
      // CalculiX is a separate program: the browser offers the comparison but cannot run it
      await state(p, "CalculiX unavailable here", (s) => s.fea.calculix === false && place(s, "compare-calculix"));
      await click(p, "save-report");
      await state(p, "report saved", (s) => s.fea.status.startsWith("Saved report /project/study_report.md"));
      t.check(p);
      console.log(`ok - ${size.join("x")}: solved in the browser; max von Mises ${shown.toFixed(4)} MPa = native; contours, deformed shape and a probe`);
      await p.close();
      server.proc.kill();
      server = null;
    }
  } finally {
    await browser?.close();
    server?.proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

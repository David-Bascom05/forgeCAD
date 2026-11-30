// The edge-render check part (examples/render/plate_boss_holes.fg) in the browser build, at a pixel
// ratio of 1 and 2: the app draws it, nothing panics, and the part's edges are there (dark ink on
// the light part). With FORGE_WEB_SHOTS=DIR the frames are kept as web-1x.png and web-2x.png, the
// web half of research/ui-audit/edge-render.
//   node web/tests/edge_render.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("edge-render");
  fs.copyFileSync(path.join(t.repo, "examples/render/plate_boss_holes.fg"), path.join(dir, "plate.fg"));
  const { url, proc } = await t.serve(dir, app);
  const b = await t.browser();
  try {
    for (const dpr of [1, 2]) {
      const ctx = await b.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: dpr });
      const p = await ctx.newPage();
      p.problems = [];
      p.on("console", (m) => /panicked|forge worker/.test(m.text()) && p.problems.push(m.text()));
      p.on("pageerror", (e) => p.problems.push(`page error: ${e.message}`));
      await p.goto(`${url}?open=plate.fg&offscreen=${1280 * dpr}x${800 * dpr}`);
      await t.until(p, (st) => st.built?.checked, "the first build");
      await t.loaded(p);
      // the meshes in and drawn
      await new Promise((r) => setTimeout(r, 2000));
      // the view's middle, where the part is: its edges are ink, darker than the part and the
      // background around it, so a fair share of the samples there are dark
      const { ink, n } = await p.evaluate(async (dpr) => {
        const f = await window.forgecad.pixels();
        let ink = 0;
        let n = 0;
        for (let y = 330 * dpr; y < 600 * dpr; y += 1) {
          for (let x = 600 * dpr; x < 960 * dpr; x += 3) {
            const i = (y * f.width + x) * 4;
            const l = (f.rgba[i] + f.rgba[i + 1] + f.rgba[i + 2]) / 3;
            n++;
            if (l > 20 && l < 110) ink++;
          }
        }
        return { ink, n };
      }, dpr);
      const f = await t.pixels(p);
      console.log(`${dpr}x: ${f.width}x${f.height}, ${ink} of ${n} samples ink (${t.shot(`web-${dpr}x.png`, f)})`);
      assert.ok(ink > 0, `${dpr}x: no edges drawn`);
      t.check(p);
      await ctx.close();
    }
    console.log("ok - the check part drawn at 1x and 2x");
  } finally {
    await b.close();
    proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
})().catch((e) => {
  console.error(`not ok - ${e.stack ?? e}`);
  process.exit(1);
});

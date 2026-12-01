// The edge-render check part (examples/render/plate_boss_holes.fg) in the browser build: the app
// draws it, nothing panics, and the part's edges are there (dark ink on the light part). With
// FORGE_WEB_SHOTS=DIR the frame is kept as web-1x.png, the web half of
// research/ui-audit/edge-render. At a pixel ratio of 1 only: the offscreen page (a headless
// browser has no WebGPU canvas to show) sizes its frame by the ratio but lays the app out at 1,
// so a 2x frame is a 1x app in its corner; the native shots cover 2x.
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
    for (const dpr of [1]) {
      const ctx = await b.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: dpr });
      const p = await ctx.newPage();
      p.problems = [];
      p.on("console", (m) => /panicked|forge worker/.test(m.text()) && p.problems.push(m.text()));
      p.on("pageerror", (e) => p.problems.push(`page error: ${e.message}`));
      await p.goto(`${url}?open=plate.fg&offscreen=1280x800`);
      await t.until(p, (st) => st.built?.checked, "the first build");
      await t.loaded(p);
      // the meshes in and drawn
      await new Promise((r) => setTimeout(r, 2000));
      // the view's middle, where the part is: light faces, and on them edges in dark ink (a
      // pixel much darker than one two pixels across from it, where both are inside the part)
      const { ink, part, n } = await p.evaluate(async () => {
        const f = await window.forgecad.pixels();
        const l = (x, y) => {
          const i = (y * f.width + x) * 4;
          return (f.rgba[i] + f.rgba[i + 1] + f.rgba[i + 2]) / 3;
        };
        const [w, h] = [f.width, f.height];
        let ink = 0;
        let part = 0;
        let n = 0;
        for (let y = Math.floor(h * 0.4); y < Math.floor(h * 0.75); y += 1) {
          for (let x = Math.floor(w * 0.45); x < Math.floor(w * 0.75); x += 3) {
            n++;
            if (l(x, y) > 170) part++;
            if (l(x, y) < 120 && l(x, y - 2) > 170 && l(x, y + 2) > 170) ink++;
          }
        }
        return { ink, part, n };
      });
      const f = await t.pixels(p);
      console.log(`${dpr}x: ${f.width}x${f.height}, ${part} of ${n} samples on the part, ${ink} on an edge across it (${t.shot(`web-${dpr}x.png`, f)})`);
      assert.ok(part > n / 10, `${dpr}x: the part isn't drawn`);
      assert.ok(ink > 0, `${dpr}x: no edges drawn on it`);
      t.check(p);
      await ctx.close();
    }
    console.log("ok - the check part drawn, edges on it");
  } finally {
    await b.close();
    proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
})().catch((e) => {
  console.error(`not ok - ${e.stack ?? e}`);
  process.exit(1);
});

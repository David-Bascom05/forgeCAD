// Decals in the page (research/render/decal.md): a part with a logo decal opened from files kept
// by `forgecad web` (the image beside it read through the page's filesystem), the decal drawn on
// its face (frames differ from the part without it), its browser row selected with its grips, and
// its dialog opened from the row. $FORGE_WEB_SHOTS keeps the pictures (web-decal-*.png).
//   node web/tests/decal.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

const PLATE = `shared L = 60
shared W = 30
shared t = 6
param logo.w = 16

sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
`;
const DECAL = `logo = decal("logo.png", on: base.end, width: w)\n`;

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("decal");
  fs.writeFileSync(path.join(dir, "plain.fg"), PLATE.replace("param logo.w = 16\n", ""));
  fs.writeFileSync(path.join(dir, "plate.fg"), PLATE + DECAL);
  fs.copyFileSync(path.join(t.repo, "examples/decal/logo.png"), path.join(dir, "logo.png"));
  const { url, proc } = await t.serve(dir, app);
  const b = await t.browser();
  try {
    for (const size of ["1400x860", "1024x700"]) {
      // the plain plate, then the one with its logo: same view, the logo's pixels differ
      const q = await t.page(b, `${url}?open=plain.fg&offscreen=${size}`);
      await t.until(q, (s) => s.built?.checked, "the plain build");
      for (let k = 0; k < 3; k++) await t.pixels(q);
      const plain = await t.pixels(q);
      await q.close();

      const p = await t.page(b, `${url}?open=plate.fg&offscreen=${size}`);
      await t.until(p, (s) => s.built?.checked, "the decal's build");
      const st = await t.loaded(p);
      assert.equal((st.built.errors ?? []).length, 0, JSON.stringify(st.built));
      for (let k = 0; k < 3; k++) await t.pixels(p);
      const f = await t.pixels(p);
      let changed = 0;
      if (plain.rgba && f.rgba) {
        for (let i = 0; i < f.rgba.length; i += 4) if (f.rgba[i] !== plain.rgba[i]) changed++;
        assert.ok(changed > 500, `only ${changed} pixels show the decal`);
      }
      assert.ok(f.colours > plain.colours, `the logo adds colours: ${f.colours} vs ${plain.colours}`);
      console.log(`ok - ${size}: the logo drawn (${f.colours} colours, ${t.shot(`web-decal-drawn-${size}.png`, f)})`);

      // its row selected: its grips on the model
      await p.evaluate(() => window.forgecad.fc.app_click("fg:row:logo", 0, false));
      for (let k = 0; k < 3; k++) await t.pixels(p);
      const picked = await t.loaded(p);
      assert.ok(picked.selected > 0 || /logo/.test(picked.status ?? ""), `the row selected: ${picked.status}`);
      const sel = await t.pixels(p);
      console.log(`ok - ${size}: selected (${t.shot(`web-decal-selected-${size}.png`, sel)})`);

      // double-clicked: its dialog, as Edit Feature
      await p.evaluate(() => window.forgecad.fc.app_click("fg:row:logo", 0, true));
      for (let k = 0; k < 3; k++) await t.pixels(p);
      const dlg = await t.pixels(p);
      console.log(`ok - ${size}: its dialog (${t.shot(`web-decal-dialog-${size}.png`, dlg)})`);
      t.check(p);
      await p.close();
    }
  } finally {
    await b.close();
    proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

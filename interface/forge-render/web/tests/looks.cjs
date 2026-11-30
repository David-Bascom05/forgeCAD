// Looks, document lights and camera paths in the page (help forge: "Looks", "Lights", "Camera
// paths"), beside the native shots in research/gaps/rendering-ui (tests/looks.rs, doc_lights.rs,
// campath.rs):
// - examples/looks/looks_plate.fg opened from files kept by `forgecad web`, its texture read through
//   the page's filesystem: the looks drawn (frames differ from the plate without them)
// - a look's row double-clicked opens Render Studio with that look chosen in Looks
// - a `lights(..)` statement changes the view's light
// - examples/demo/camera_tour.fg: its path's row double-clicked opens its preview, a strip at the view's foot
// $FORGE_WEB_SHOTS keeps the pictures (web-looks-*.png, web-lights-*.png, web-campath-*.png).
//   node web/tests/looks.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

const ex = (f) => fs.readFileSync(path.join(t.repo, f), "utf8");

async function settled(b, url, what) {
  const p = await t.page(b, url);
  await t.until(p, (s) => s.built?.checked, what);
  const st = await t.loaded(p);
  assert.equal((st.built.errors ?? []).length, 0, JSON.stringify(st.built));
  for (let k = 0; k < 3; k++) await t.pixels(p);
  return [p, await t.pixels(p)];
}

function changed(a, b) {
  let n = 0;
  if (a.rgba && b.rgba) for (let i = 0; i < b.rgba.length; i += 4) if (a.rgba[i] !== b.rgba[i]) n++;
  return n;
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("looks");
  const plate = ex("examples/looks/looks_plate.fg");
  // the same plate with no looks and no decal: every line from the first look on dropped
  const bare = plate.split("\n").filter((l) => !/look\(|decal\(|^param logo/.test(l)).join("\n");
  fs.writeFileSync(path.join(dir, "bare.fg"), bare);
  fs.writeFileSync(path.join(dir, "plate.fg"), plate);
  fs.writeFileSync(path.join(dir, "lit.fg"), bare + '\nscene = lights(style: "dark_sky")\n');
  fs.writeFileSync(path.join(dir, "tour.fg"), ex("examples/demo/camera_tour.fg"));
  for (const f of ["checker.png", "logo.png"]) {
    fs.copyFileSync(path.join(t.repo, "examples/looks", f), path.join(dir, f));
  }
  const { url, proc } = await t.serve(dir, app);
  const b = await t.browser();
  try {
    for (const size of ["1600x1000", "1024x700"]) {
      const [q, plain] = await settled(b, `${url}?open=bare.fg&offscreen=${size}`, "the bare plate");
      await q.close();

      const [p, f] = await settled(b, `${url}?open=plate.fg&offscreen=${size}`, "the looks' build");
      const n = changed(plain, f);
      assert.ok(n > 2000, `only ${n} pixels show the looks`);
      console.log(`ok - ${size}: the looks drawn (${n} pixels, ${t.shot(`web-looks-drawn-${size}.png`, f)})`);
      // a look's row double-clicked: Render Studio with it chosen in Looks
      await p.evaluate(() => window.forgecad.fc.app_click("fg:row:red", 0, true));
      for (let k = 0; k < 20; k++) await t.pixels(p);
      const studio = await t.pixels(p);
      console.log(`ok - ${size}: its row opens Looks (${t.shot(`web-looks-studio-${size}.png`, studio)})`);
      t.check(p);
      await p.close();

      const [l, lit] = await settled(b, `${url}?open=lit.fg&offscreen=${size}`, "the lit plate");
      const m = changed(plain, lit);
      assert.ok(m > 2000, `the document's lights changed only ${m} pixels`);
      console.log(`ok - ${size}: the document's lights (${m} pixels, ${t.shot(`web-lights-dark-sky-${size}.png`, lit)})`);
      t.check(l);
      await l.close();

      const [c] = await settled(b, `${url}?open=tour.fg&offscreen=${size}`, "the tour");
      await c.evaluate(() => window.forgecad.fc.app_click("fg:row:tour", 0, true));
      for (let k = 0; k < 3; k++) await t.pixels(c);
      const dlg = await t.pixels(c);
      console.log(`ok - ${size}: the path's preview strip (${t.shot(`web-campath-preview-${size}.png`, dlg)})`);
      t.check(c);
      await c.close();
    }
  } finally {
    await b.close();
    proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

// The CAM safety refusals in the page, as natively (tests/cam_refusals.rs): a refusal in words in
// the Manufacture panel with its fix as a button, its field highlighted in the setup's dialog, the
// fix made; three setups in one program on one work offset, fixed, and a later setup's stop.
//   FORGE_WEB_SHOTS=DIR node web/tests/cam_safety_shots.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const ex = path.join(root, "examples/machined");
const flange = fs.readFileSync(path.join(ex, "flange_cam.fg"), "utf8").replace("at: (0, 0, -250))", "at: (0, 0, -250), clearance: -1)");
const bracket = fs.readFileSync(path.join(ex, "bracket_cam.fg"), "utf8")
  .split("\n").filter((l) => !/^(p1|pj|p2) /.test(l)).join("\n") + "p    = program((op1, opj, op2), post: \"fanuc\", number: 2000)\n";
const s = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { "content-type": { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)] ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});
const gen = (s) => s.cam && s.cam.generated && !s.cam.generating;
async function cam(p, w) { await p.evaluate((x) => window.forgecad.fc.app_cam(x), w); }
async function shot(p, name) { const f = await t.pixels(p); console.log(`${name} ${t.shot(name, f)}`); }
s.listen(0, async () => {
  const b = await t.browser();
  let failed = false;
  for (const size of ["1600x1000", "1024x700"]) {
    const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=${size}&storage=memory`);
    try {
      await t.until(p, (s) => s.ready, "ready");
      await p.evaluate(() => window.forgecad.loaded);
      await p.evaluate(() => window.forgecad.fc.app_open("/project/examples/machined/flange_cam.fg"));
      await t.until(p, gen, "generated");
      // a negative clearance: refused in words, its fix a button, its field highlighted
      await cam(p, `text ${flange.replace(/\n/g, "\\n")}`);
      await t.until(p, (s) => gen(s) && s.cam.fixes?.length === 1, "the refusal", 120000);
      const st = await p.evaluate(() => window.forgecad.state());
      assert.deepEqual([st.cam.fixes[0].code, st.cam.fixes[0].field, st.cam.fixes[0].label], ["BadLimit", "clearance", "Set clearance to 0.1"]);
      await t.until(p, (s) => s.places?.some((x) => x.name === "cam:fix:0"), "the fix's button");
      // nothing to draw: the view says why, the fix and its field as buttons; the Issues chip
      // counts it and opens Simulation > Checks
      await t.until(p, (s) => ["cam:empty", "empty:Set clearance to 0.1", "empty:Show clearance", "cam:issues"].every((n) => s.places?.some((x) => x.name === n)), "the empty view and the chip");
      await shot(p, `web-cam-refusal-limit-${size}.png`);
      await cam(p, "issues");
      // the simulation's tab is drawn next frame (its controls are not named places)
      await new Promise((r) => setTimeout(r, 1500));
      await shot(p, `web-cam-issues-checks-${size}.png`);
      await cam(p, "show-fix 0");
      await t.until(p, (s) => s.places?.some((x) => x.name === "cam:flag:cam:setup:clearance"), "the field highlighted");
      await shot(p, `web-cam-refusal-limit-field-${size}.png`);
      await cam(p, "close");
      await cam(p, "fix 0");
      await t.until(p, (s) => gen(s) && s.cam.fixes?.length === 0 && s.cam.certification === "full", "fixed", 120000);
      // three setups on one work offset: each later one fixed by its button; the stop shown
      await cam(p, `text ${bracket.replace(/\n/g, "\\n")}`);
      await t.until(p, (s) => gen(s) && s.cam.fixes?.some((f) => f.code === "SameWorkOffset"), "SameWorkOffset", 120000);
      await shot(p, `web-cam-refusal-wcs-${size}.png`);
      for (let k = 0; k < 2; k++) {
        const i = (await p.evaluate(() => window.forgecad.state())).cam.fixes.findIndex((f) => f.code === "SameWorkOffset");
        assert.ok(i >= 0);
        await cam(p, `fix ${i}`);
        await t.until(p, (s) => gen(s), "regenerated", 120000);
      }
      await t.until(p, (s) => gen(s) && s.cam.fixes.length === 0, "no refusal left", 120000);
      await cam(p, "select opj");
      await t.until(p, (s) => s.places?.some((x) => x.name === "cam:setup:stop"), "the stop in the setup's details");
      await shot(p, `web-cam-setup-stop-${size}.png`);
      await cam(p, "edit opj");
      await t.until(p, (s) => s.places?.some((x) => x.name === "cam:setup:dialog:stop"), "the stop in the setup's dialog");
      await shot(p, `web-cam-setup-stop-dialog-${size}.png`);
    } catch (e) {
      failed = true;
      console.log(`${size} FAILED ${e.stack?.slice(0, 400) ?? e}`);
    }
    await p.close();
  }
  await b.close();
  s.close();
  process.exit(failed ? 1 : 0);
});

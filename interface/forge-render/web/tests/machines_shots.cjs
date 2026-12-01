// The machine checks' review pictures in the browser (docs/ux/STANDARD.md §10, §11), matching
// forge-render tests/cam_ui.rs `the_machine_checks_review_shots`: at 1400 x 860, 1600 x 1000 and
// 1024 x 700, the simulation's Checks for the pump cover on the Haas VF-2 (what it was checked
// against), the vise into the table (the fix offered) and the UMC-750 crash plan (the machine
// collision; then shown on the machine). One fresh page each.
//   FORGE_WEB_SHOTS=DIR node web/tests/machines_shots.cjs OUT   (OUT: web/build.sh's, served static)
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
// the vise 5 mm into the table: a document of the page's own, beside the examples
const ex = path.join(root, "examples/machined");
const sunk = fs.readFileSync(path.join(ex, "pump_cover_cam.fg"), "utf8")
  .replace("at: (-381, -211.6, -471.885)", "at: (-381, -211.6, -476.885)");
fs.writeFileSync(path.join(ex, "pump_cover_sunk_cam.fg"), sunk);
const list = path.join(root, "examples/list.txt");
if (!fs.readFileSync(list, "utf8").includes("machined/pump_cover_sunk_cam.fg")) {
  fs.appendFileSync(list, "machined/pump_cover_sunk_cam.fg\n");
}
const DOC = (f) => `/project/examples/machined/${f}`;
const STATES = [
  ["checked-against", "pump_cover_cam.fg", []],
  ["seat-fix", "pump_cover_sunk_cam.fg", []],
  ["collision", "sensor_mount_crash_cam.fg", []],
  // the posted code on the machine (what "Show on the machine" plays), by the simulation's words
  ["collision-on-the-machine", "sensor_mount_crash_cam.fg", [], "source=machine;machine=1"],
];
const SIZES = ["1400x860", "1600x1000", "1024x700"];
const s = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!f.startsWith(root) || !fs.existsSync(f) || fs.statSync(f).isDirectory()) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { "content-type": { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)] ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});
let failed = 0;
s.listen(0, async () => {
  const b = await t.browser();
  for (const size of SIZES) {
    for (const [name, doc, clicks, sim] of STATES) {
      const T0 = Date.now();
      const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=${size}&storage=memory`);
      try {
        await t.until(p, (s) => s.ready, "ready");
        await p.evaluate(() => window.forgecad.loaded);
        await p.evaluate((d) => window.forgecad.fc.app_open(d), DOC(doc));
        await t.until(p, (s) => s.cam && s.cam.generated && !s.cam.generating, "generated", 180000);
        for (const c of ["tool:Checks", ...clicks]) {
          await t.until(p, (s) => s.places?.some((x) => x.name === c), `\`${c}\` on screen`, 120000);
          await p.evaluate((n) => window.forgecad.fc.app_click(n, 0, false), c);
          await new Promise((r) => setTimeout(r, 1500));
        }
        if (sim) {
          await p.evaluate((c) => window.forgecad.fc.app_camsim(c), sim);
          await new Promise((r) => setTimeout(r, 3000));
        }
        const f = await t.pixels(p);
        console.log(`web-machines-${name}-${size}.png ${t.shot(`web-machines-${name}-${size}.png`, f)} ${((Date.now() - T0) / 1000).toFixed(1)}s`);
      } catch (e) {
        failed += 1;
        console.log(`${name} ${size} FAILED ${e.message.slice(0, 300)}`);
      }
      await p.close();
    }
  }
  await b.close();
  s.close();
  process.exit(failed ? 1 : 0);
});

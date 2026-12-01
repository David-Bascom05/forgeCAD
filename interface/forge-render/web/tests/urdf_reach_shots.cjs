// Move Tool and Export SDF in the browser, beside the native shots in research/export/sim-ui
// (tests/urdf_reach.rs):
//   FORGE_WEB_SHOTS=DIR node web/tests/urdf_reach_shots.cjs OUT   (OUT: web/build.sh's output)
// Each opens examples/urdf/arm2.urdf.fg, waits for the URDF to be built and framed, clicks the
// ribbon's tools by their places, and keeps the picture.
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const SHOTS = [
  ["web-move-tool.png", ["tool:Move Tool"], (s) => s.urdf && s.urdf.reach && s.urdf.reach.reachable === true],
  ["web-export-sdf.png", ["tool:Export SDF"], (s) => s.urdf && /wrote|not exported/i.test(s.urdf.said || "")],
];
const s = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) { r.writeHead(404); return r.end(); }
  const type = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)];
  r.writeHead(200, { "content-type": type ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});
s.listen(0, async () => {
  const b = await t.browser();
  let failed = 0;
  for (const [name, clicks, ready] of SHOTS) {
    const T0 = Date.now();
    const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=1600x1000&storage=memory`);
    try {
      await t.until(p, (s) => s.ready, "ready");
      await p.evaluate(() => window.forgecad.loaded);
      await p.evaluate(() => window.forgecad.fc.app_open("/project/examples/urdf/arm2.urdf.fg"));
      await t.until(p, (s) => s.urdf && s.urdf.built && s.urdf.framed, "the URDF built and framed", 120000);
      for (const c of clicks) {
        await t.until(p, (s) => s.places.some((x) => x.name === c), c);
        await p.evaluate((x) => window.forgecad.fc.app_click(x, 0, false), c);
      }
      await t.until(p, ready, name, 60000);
      const f = await t.pixels(p);
      console.log(`${name} ${t.shot(name, f)} ${((Date.now() - T0) / 1000).toFixed(1)}s`);
    } catch (e) {
      failed++;
      console.log(`${name} FAILED ${e.message.slice(0, 200)}`);
    }
    await p.close();
  }
  await b.close();
  s.close();
  process.exit(failed ? 1 : 0);
});

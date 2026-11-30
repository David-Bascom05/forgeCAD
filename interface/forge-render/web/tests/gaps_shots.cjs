// The gaps' tools in the browser, beside the native shots in research/gaps/shots (tests/params_gaps.rs,
// tests/analysis_views.rs), one fresh page each:
//   FORGE_WEB_SHOTS=DIR node web/tests/gaps_shots.cjs OUT [NAME]   (OUT served as static files)
// Each writes a small part into the page's files, opens it, drives the Parameters dialog or
// Inspect › Analysis by the places the native tests click, and keeps the picture.
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const only = process.argv[3];

const PARAMS = `shared w = 40
shared h = 10
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (w, w))
}
base = extrude(plan, h)
shared top = base.end.area
param lid.t = 3
sketch lidp(on: base.end) {
  o = rect(corner: (0, 0), size: (w, w))
}
lid = extrude(lidp, t)
`;

const ANALYSIS = `shared w = 60
shared h = 20
param round.r = 8
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (w, w / 2))
}
base = extrude(plan, h)
round = fillet(edges(of: base, crease: "convex"), r)
`;

const has = (name) => (s) => s.places.some((x) => x.name === name);
// an idle page draws no frame of its own: woken, it draws one, and its places are current
async function placed(p, name) {
  const t0 = Date.now();
  if (process.env.VERBOSE) console.log(`  waiting for ${name}`);
  while (Date.now() - t0 < 60000) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await settle(300);
    const s = await p.evaluate(() => window.forgecad.state());
    if (has(name)(s)) return;
    await settle(250);
  }
  throw new Error(`no ${name}`);
}
async function click(p, name) {
  await placed(p, name);
  await p.evaluate((x) => window.forgecad.fc.app_click(x, 0, false), name);
  // drawn, so what the click focused takes the typing that follows
  for (let k = 0; k < 2; k++) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await settle(250);
  }
}
async function type(p, text, enter) {
  await p.evaluate(([x, e]) => window.forgecad.fc.app_type(x, e), [text, enter]);
  await p.evaluate(() => window.forgecad.fc.app_wake());
  await settle(250);
}
const settle = (ms = 600) => new Promise((r) => setTimeout(r, ms));
// a ribbon tool on its tab: the tab clicked, then the tool once the ribbon shows it
async function tool(p, tab, name) {
  // a tool's name can be on two tabs (3D Model's Draft feature, Inspect's Draft analysis): the
  // tab is clicked, then its own tools waited for before the click
  const before = (await p.evaluate(() => window.forgecad.state())).tab;
  await click(p, `tab:${tab}`);
  const t0 = Date.now();
  while (Date.now() - t0 < 30000) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await settle(250);
    const s = await p.evaluate(() => window.forgecad.state());
    if (s.tab !== before && has(`tool:${name}`)(s)) break;
  }
  await click(p, `tool:${name}`);
}
const built = (s) => s.path && s.seq > 0 && s.done === s.seq;

const SHOTS = [
  [
    "web-params-equation.png",
    PARAMS,
    async (p) => {
      await tool(p, "Manage", "Parameters");
      await click(p, "fg:param:h");
      await settle();
      await type(p, "w / 4 + 2", true);
      await settle();
      // the edit applied: the file reads the equation, built
      await t.until(p, (s) => built(s) && s.dirty !== undefined && s.seq > 1, "rebuilt", 60000);
      await p.evaluate(() => window.forgecad.fc.app_wake());
      await settle();
    },
  ],
  [
    "web-params-new.png",
    PARAMS,
    async (p) => {
      await tool(p, "Manage", "Parameters");
      await click(p, "fg:newparam:name");
      await settle(300);
      await type(p, "lip", false);
      await click(p, "fg:newparam:eq");
      await settle(300);
      await type(p, "w / 8", false);
    },
  ],
  ["web-analysis-zebra.png", ANALYSIS, (p) => tool(p, "Inspect", "Zebra")],
  ["web-analysis-draft.png", ANALYSIS, (p) => tool(p, "Inspect", "Draft")],
  ["web-analysis-curvature.png", ANALYSIS, (p) => tool(p, "Inspect", "Curvature")],
];

const s = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) {
    r.writeHead(404);
    return r.end();
  }
  const type = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)];
  r.writeHead(200, { "content-type": type ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});
s.listen(0, async () => {
  const b = await t.browser();
  let failed = 0;
  for (const [name, text, drive] of SHOTS) {
    if (only && !name.includes(only)) continue;
    const T0 = Date.now();
    const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=1400x900&storage=memory`);
    try {
      await t.until(p, (s) => s.ready, "ready");
      await p.evaluate(() => window.forgecad.loaded);
      await p.evaluate((text) => {
        window.forgecad.fc.fs_write("/project/gaps/p.fg", new TextEncoder().encode(text));
        window.forgecad.fc.app_open("/project/gaps/p.fg");
      }, text);
      await t.until(p, built, "the part built");
      await drive(p);
      await settle();
      // an idle page draws no frames of its own: woken, it draws what the drive left
      await p.evaluate(() => window.forgecad.fc.app_wake());
      await settle(500);
      const f = await t.pixels(p);
      t.check(p);
      console.log(`${name} ${t.shot(name, f)} ${((Date.now() - T0) / 1000).toFixed(1)}s`);
    } catch (e) {
      failed++;
      console.log(`${name} FAILED ${e.message.slice(0, 300)}`);
    }
    await p.close();
  }
  await b.close();
  s.close();
  process.exit(failed ? 1 : 0);
});

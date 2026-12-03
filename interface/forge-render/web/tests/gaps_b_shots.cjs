// PR B's tools in the browser, beside the native shots in research/gaps/shots (bom_dialog.rs,
// explode_ui.rs, asm_cut_ui.rs, in_context_ui.rs, drawing_flat.rs), one fresh page each:
//   FORGE_WEB_SHOTS=DIR node web/tests/gaps_b_shots.cjs OUT [NAME]   (OUT served as static files)
// Each writes its files into the page, opens one, drives a dialog by the places the native tests
// click, and keeps the picture.
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const only = process.argv[3];

const PLATE = `properties(part_number: "PL-1", description: "Base plate, 6 mm", material: "6061-T6")
sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 6)
sketch hs(on: plate.end) {
  c = pt(10, 10)
}
bore = hole(at: hs.c, d: 6, depth: thru)
`;
const PIN = `properties(part_number: "PN-5", description: "Pin")
sketch s(on: xy) {
  c = circle((0, 0), 3)
}
pin = extrude(s.c, 20)
`;
const BAR = `sketch s(on: xy) {
  r = rect(corner: (-5, -5), size: (10, 10))
}
bar = extrude(s, 30)
`;
const PAIR = `a = part("pin.fg", ground: true)
b = part("pin.fg", at: (10, 0, 0), ground: true)
`;
const TOP = `base = part("plate.fg", ground: true)
p1 = part("pin.fg", at: (0, 0, 6), ground: true)
s1 = subassembly("pair.fg", at: (0, 60, 0), ground: true)
service = explode((p1, Z, 40))
`;
const CUT = `base = part("plate.fg", ground: true)
cutter = part("bar.fg", at: pose(at: (0, 0, -10)), ground: true, reference: true)
`;
const DRAWING = `drawing
m = part("plate.fg")
tb = title_block([(0, 24, 135, 12, "TITLE", "{title}"), (135, 24, 45, 12, "PART", "{iprop.part_number}"), (0, 12, 110, 12, "DWG NO", "{number}"), (110, 12, 70, 12, "REV", "{rev}"), (0, 0, 180, 12, "MATERIAL", "{material}")])
s1 = sheet("A3", units: "in", title_block: tb)
top = base_view(m, sheet: s1, dir: "top", scale: 2, at: (120, 170))
holes = hole_table(top)
revs = rev_table(rows: [("A", "2026-11-01", "First release", "DB"), ("B", "2026-11-20", "Hole moved", "DB")])
`;
const FILES = { "plate.fg": PLATE, "pin.fg": PIN, "bar.fg": BAR, "pair.fg": PAIR, "top.fg": TOP, "cut.fg": CUT, "d.fg": DRAWING };

// the Assemble tab's tool whose name has `word` in it (Bill of Materials' name has a no-break space)
async function asmTool(p, word) {
  await click(p, "tab:Assemble");
  // the ribbon shows the tab's tools a frame or two after the click: wait for this one
  const t0 = Date.now();
  while (Date.now() - t0 < 30000) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await settle(250);
    const s = await p.evaluate(() => window.forgecad.state());
    const name = s.places.map((x) => x.name).find((n) => n.startsWith("tool:") && n.includes(word));
    if (name) return click(p, name);
  }
  throw new Error(`no ${word} tool`);
}

const SHOTS = [
  [
    "web-asm-bom.png",
    "top.fg",
    async (p) => {
      await asmTool(p, "Materials");
      await click(p, "asm:bom:level:top");
    },
  ],
  [
    "web-asm-explode.png",
    "top.fg",
    async (p) => {
      await asmTool(p, "Explode");
      await click(p, "asm:explode:view:service");
      await settle(1500);
    },
  ],
  [
    "web-asm-cut.png",
    "cut.fg",
    async (p) => {
      await asmTool(p, "Cut");
      await click(p, "asm:cut:tool:cutter");
      await click(p, "asm:cut:through:base");
    },
  ],
  [
    "web-drawing-tables.png",
    "d.fg",
    async (p) => {
      await t.until(p, (s) => s.places.some((x) => x.name === "tab:Annotate"), "the drawing", 120000);
      await settle(1500);
    },
  ],
  [
    "web-in-context.png",
    "pin.fg",
    async (p) => {
      await tool(p, "Manage", "In Context");
    },
  ],
];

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
    // the tab changed, or it was the tab already shown
    if ((s.tab !== before || Date.now() - t0 > 2000) && has(`tool:${name}`)(s)) break;
  }
  await click(p, `tool:${name}`);
}
const built = (s) => s.path && s.seq > 0 && s.done === s.seq;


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
      await p.evaluate(([files, open]) => {
        for (const [n, text] of Object.entries(files)) {
          window.forgecad.fc.fs_write(`/project/gapsb/${n}`, new TextEncoder().encode(text));
        }
        window.forgecad.fc.app_open(`/project/gapsb/${open}`);
      }, [FILES, text]);
      await settle(1000);
      if (text !== "d.fg") await t.until(p, built, "built");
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

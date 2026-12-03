// PR C's tools in the browser, beside the native shots (files_ui.rs, dxf_ui.rs, flexible_ui.rs,
// export_step_ui.rs, open_step_ui.rs), one fresh page each:
//   FORGE_WEB_SHOTS=DIR node web/tests/gaps_c_shots.cjs OUT [NAME]   (OUT served as static files)
// Each writes its files into the page, opens one, drives a dialog by the places the native tests
// click, and keeps the picture.
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const only = process.argv[3];

const PLATE = `sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
`;
const PIN = `sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
`;
const TOP = `assembly

base = part("parts/plate.fg", ground: true)
peg = part("parts/pin.fg", at: pose(at: (10, 0, 5)), ground: true)
`;
const PEG = `sketch s(on: xy) {
  c = circle((100, 0), 5)
}
peg = extrude(s.c, 10)
`;
// a 40 x 20 outline on layer CUT, in inches, and a note
const DXF = (() => {
  const v = (x) => String(x / 25.4);
  return `0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n` +
    `0\nLWPOLYLINE\n8\nCUT\n90\n4\n70\n1\n10\n0\n20\n0\n10\n${v(40)}\n20\n0\n10\n${v(40)}\n20\n${v(20)}\n10\n0\n20\n${v(20)}\n` +
    `0\nTEXT\n8\nNOTES\n1\nPLATE\n0\nENDSEC\n0\nEOF\n`;
})();
const FRAME = `sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (40, 40))
}
plinth = extrude(plan, 20)
sketch top(on: plinth.end) {
  p = pt(0, 0)
}
o = anchor(plane(at: top.p, normal: top.plane.normal, x: plan.outline[0].dir))
`;
const LEAF = `sketch plan(on: xy) {
  outline = rect(corner: (-5, -5), size: (100, 10))
  p0 = pt(0, 0)
}
bar = extrude(plan, 4)
a = anchor(plane(at: plan.p0, normal: plan.plane.normal, x: plan.outline[0].dir))
`;
const DOOR = `assembly
frame = part("frame.fg", ground: true)
leaf = part("leaf.fg")
hinge = revolute(leaf.a, frame.o)
`;
const HUNG = `assembly
door = subassembly("door.fg", ground: true, flexible: true)
guide = part("leaf.fg", ground: true, at: pose(at: (0, 0, 20), z: (0, 0, 1), x: (0.5, 0.8660254037844386, 0)))
hold = fastened(door.leaf.a, guide.a)
`;
const FILES = {
  "parts/plate.fg": PLATE, "parts/pin.fg": PIN, "top.fg": TOP, "peg.fg": PEG, "plate.dxf": DXF,
  "frame.fg": FRAME, "leaf.fg": LEAF, "door.fg": DOOR, "hung.fg": HUNG,
};

const SHOTS = [
  ["web-files-where-used.png", "parts/pin.fg", async (p) => { await tool(p, "Manage", "Where Used"); }],
  ["web-files-save-as.png", "parts/pin.fg", async (p) => { await tool(p, "Manage", "Save As"); await click(p, "files:retarget:top.fg"); }],
  ["web-files-rename.png", "parts/pin.fg", async (p) => {
    await tool(p, "Manage", "Rename");
    // as it opens: Move off until a new path is typed, and why (the plan: the native shot)
    await placed(p, "files:to");
  }],
  ["web-files-pack.png", "top.fg", async (p) => { await tool(p, "Manage", "Pack and Go"); await click(p, "files:pack:flatten"); }],
  ["web-import-dxf.png", "peg.fg", async (p) => {
    await tool(p, "3D Model", "Import DXF");
    await click(p, "fg:dxf:layer:CUT");
  }],
  ["web-file-export-step.png", "peg.fg", async (p) => { await click(p, "file"); await placed(p, "file-menu:Export STEP"); }],
  ["web-asm-flexible.png", "hung.fg", async (p) => { await settle(1000); }],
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
          window.forgecad.fc.fs_write(`/project/gapsc/${n}`, new TextEncoder().encode(text));
        }
        window.forgecad.fc.app_open(`/project/gapsc/${open}`);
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

// The Manufacture workspace's pictures for research/cam/ui, one fresh page each (a page left
// running spins on an unanswered view pick in the offscreen software adapter; see cam.cjs):
//   FORGE_WEB_SHOTS=DIR node web/tests/cam_shots.cjs OUT [NAME]   (OUT served as static files)
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
const TURN = "/project/examples/machined/shaft_turn.fg";
const SHOP = "/project/examples/machined/flange_shop_cam.fg";
const MOULD = "/project/examples/machined/mold_core_cam.fg";
const LIVE = "/project/examples/machined/pin_turn.fg";
const TILTED = "/project/examples/machined/tilted_cam.fg";
const LOFT = "/project/examples/machined/loft_core_cam.fg";
const SHOTS = [
  ["cam-32-quality.png", ["quality"], (s) => s.cam.dialogs.includes("quality")],
  ["cam-33-op-quality.png", ["select top"], (s) => s.cam.selected === "top"],
  ["cam-30-programs.png", ["programs"], (s) => s.cam.dialogs.includes("programs")],
  ["cam-31-setup-time.png", ["select op1"], (s) => s.cam.selected === "op1"],
  ["cam-25-section.png", ["select rough"], (s) => s.cam.selected === "rough", TURN],
  ["cam-26-section-full.png", ["select fin"], (s) => s.cam.selected === "fin", TURN],
  ["cam-21-lathe-setup.png", ["edit op1"], (s) => s.cam.dialogs.includes("setup"), TURN],
  ["cam-22-turn-rough.png", ["select rough", "edit rough", "tab 2"], (s) => s.cam.dialogs.includes("op"), TURN],
  ["cam-23-lathe-tools.png", ["tools"], (s) => s.cam.dialogs.includes("tools"), TURN],
  ["cam-24-lathe-post.png", ["select prog", "post"], (s) => s.cam.dialogs.includes("post"), TURN],
  ["cam-3-op-dialog.png", ["select prof", "edit prof"], (s) => s.cam.dialogs.includes("op")],
  ["cam-4-op-passes.png", ["select prof", "edit prof", "tab 3", "set leave 0.2"], (s) => s.cam.dialogs.includes("op")],
  ["cam-5-drill-geometry.png", ["select bolts", "edit bolts", "tab 0"], (s) => s.cam.dialogs.includes("op")],
  ["cam-6-post.png", ["select prog", "post"], (s) => s.cam.dialogs.includes("post")],
  ["cam-7-tools.png", ["tools"], (s) => s.cam.dialogs.includes("tools")],
  // the tool library's pass: narrowed to ball mills, one shown (its cross-section); a tool derived
  ["cam-47-tools-ball.png", ["tools", "tools-kind ball", "tools-pick ball-6"], (s) => s.cam.dialogs.includes("tools")],
  ["cam-48-tools-derive.png", ["tools", "tools-pick flat-10", "tools-derive"], (s) => s.cam.dialogs.includes("tools")],
  ["cam-8-setup.png", ["new-setup"], (s) => s.cam.dialogs.includes("setup")],
  ["cam-9-setup-stock.png", ["new-setup", "tab 1"], (s) => s.cam.dialogs.includes("setup")],
  ["cam-10-checks.png", ["select op1", "checks"], (s) => s.cam.dialogs.includes("checks")],
  ["cam-12-op-linking.png", ["select prof", "edit prof", "tab 4"], (s) => s.cam.dialogs.includes("op")],
  ["cam-11-new-pocket.png", ["select bore", "new-op pocket", "tab 1"], (s) => s.cam.dialogs.includes("op")],
  ["cam-35-nc-programs-web.png", ["programs"], (s) => s.cam.dialogs.includes("programs"), TURN],
  ["cam-1-opened.png", [], (s) => true],
  // NC Programs with the program in inches (`units: "inch"`): Units reads Inches, generated again
  ["cam-50-units-inch.png", ["put prog units \"inch\"", "programs"], (s) => s.cam.dialogs.includes("programs") && s.cam.generated && !s.cam.generating],
  // NC Programs' Release Check: the verdict, the certification and each machine run (`forgecad cam F certify`)
  ["cam-51-release-check.png", ["programs", "release"], (s) => s.cam.dialogs.includes("programs") && s.cam.release !== null],
  // Post Process with the project's own post (cam/posts/shop-fanuc.toml, packed with the examples)
  ["cam-52-project-post.png", ["select prog", "post"], (s) => s.cam.dialogs.includes("post"), SHOP],
  // batch B: the part on its side, a contour's edge chain, a lathe setup's From
  ["cam-53-setup-orientation.png", ["put op1 up \"-y\"", "put op1 spin 90", "edit op1"], (s) => s.cam.dialogs.includes("setup") && s.cam.generated],
  ["cam-54-contour-chain.png", ["select prof", "edit prof", "tab 1", "pick-edge circle r=20 len=125.664 axis +z at 0,0,12"], (s) => s.cam.dialogs.includes("op")],
  ["cam-55-lathe-second-op.png", ["new-lathe-setup", "set chuck jaws", "set from op1"], (s) => s.cam.dialogs.includes("setup"), TURN],
  // batch C: live tools on a lathe with C (the pin: a flat, a hole into it, a hole in the face)
  ["cam-56-live-section.png", ["select fl"], (s) => s.cam.selected === "fl", LIVE],
  ["cam-57-live-cross-hole.png", ["new-op cross_hole"], (s) => s.cam.dialogs.includes("op"), LIVE],
  ["cam-58-live-tools.png", ["tools"], (s) => s.cam.dialogs.includes("tools"), LIVE],
  // 3+2 on a trunnion: the tilted setup's hole on the slope, its sheet (up along the hole, the rotaries)
  ["cam-59-indexed-side.png", ["select slope", "sim op=1;at=0.62;pause;part=solid"], (s) => s.cam.selected === "slope" && s.cam.generated, TILTED],
  ["cam-61-freeform-loft.png", ["select fin", "sim op=0;at=1;pause;stock=0;part=solid"], (s) => s.cam.selected === "fin" && s.cam.generated, LOFT],
  ["cam-60-indexed-setup.png", ["edit side"], (s) => s.cam.dialogs.includes("setup") && s.cam.generated, TILTED],
  // a mould's 3D ops listed (zlevel, parallel, waterline, pencil, rest), the parallel's sheet
  ["cam-49-mould-3d.png", ["select fin", "edit fin"], (s) => s.cam.dialogs.includes("op") && s.cam.ops?.length >= 5, MOULD],
  // opt-in roughing: a small 2D button; its Passes tab (engagement, one/two way, direction)
  ["cam-45-adaptive.png", ["select top", "new-op adaptive", "tab 2"], (s) => s.cam.dialogs.includes("op")],
  // and made ahead of Clear (which then only tidies): its own toolpath, two-way passes at 50°
  ["cam-46-adaptive-path.png", ["select skim", "new-op adaptive", "set to 12", "set passes \"two_way\"", "set engagement 50", "ok", "earlier adaptive2", "earlier adaptive2", "earlier adaptive2", "earlier adaptive2", "select adaptive2"],
    (s) => s.cam.selected === "adaptive2" && !s.cam.generating && s.cam.ops?.every((o) => o.status === "built")],
  // a small screen (UX-LEAD's 1024 × 700): the windows fit the view, nothing runs under a panel
  ["cam-40-small-op.png", ["select prof"], (s) => s.cam.selected === "prof", undefined, "1024x700"],
  ["cam-41-small-tools.png", ["tools"], (s) => s.cam.dialogs.includes("tools"), undefined, "1024x700"],
  ["cam-42-small-programs.png", ["programs"], (s) => s.cam.dialogs.includes("programs"), undefined, "1024x700"],
  ["cam-44-small-sheet.png", ["select prof", "edit prof"], (s) => s.cam.dialogs.includes("op"), undefined, "1024x700"],
];
const only = process.argv[3];
const s = http.createServer((q, r) => { const u = decodeURIComponent(new URL(q.url, "http://x").pathname); const f = path.join(root, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { "content-type": { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)] ?? "application/octet-stream" }); fs.createReadStream(f).pipe(r); });
s.listen(0, async () => {
  const b = await t.browser();
  for (const [name, cmds, ready, doc, size] of SHOTS) {
    if (only && !name.includes(only)) continue;
    const T0 = Date.now();
    const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=${size ?? "1440x900"}&storage=memory`);
    try {
      await t.until(p, (s) => s.ready, "ready");
      await p.evaluate(() => window.forgecad.loaded);
      await p.evaluate((d) => window.forgecad.fc.app_open(d), doc ?? "/project/examples/machined/flange_cam.fg");
      await t.until(p, (s) => s.cam && s.cam.generated && !s.cam.generating, "gen");
      for (const c of cmds) {
        // `sim WORDS`: the simulation's own words (Gui::camsim_command), once it has built
        if (c.startsWith("sim ")) {
          await t.until(p, (s) => s.camsim && s.camsim.total > 0, "the simulation", 300000);
          await p.evaluate((x) => window.forgecad.fc.app_camsim(x), c.slice(4));
        } else await p.evaluate((x) => window.forgecad.fc.app_cam(x), c);
      }
      await t.until(p, ready, name, 60000);
      const f = await t.pixels(p);
      console.log(`${name} ${t.shot(name, f)} ${((Date.now() - T0) / 1000).toFixed(1)}s`);
    } catch (e) { console.log(`${name} FAILED ${e.message.slice(0, 200)}`); }
    await p.close();
  }
  await b.close(); s.close();
});

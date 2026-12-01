// Open each .fg through the web app, select a real browser row and capture the shared editor.
// Run against the static ForgeCAD web build with FORGE_WEB_SHOTS set to the screenshot folder.
const t = require("./lib.cjs");
async function verifyAttachedPdf(page) {
  const path = "/project/examples/electronics/analog/analog-symbols.fg";
  const pdf = "%PDF-1.4\n%%EOF";
  await page.evaluate(({path,pdf}) => {
    const fc = window.forgecad.fc;
    fc.app_attach_pdf(path, "Amplifier", new TextEncoder().encode(pdf));
    fc.app_save();
  }, {path,pdf});
  await page.waitForFunction(({path,pdf}) => {
    const fc = window.forgecad.fc;
    const source = new TextDecoder().decode(fc.fs_read(path));
    const ref = source.match(/datasheets\/[a-f0-9]{64}\.pdf/);
    if (!ref) return false;
    const asset = path.slice(0,path.lastIndexOf("/") + 1) + ref[0];
    return new TextDecoder().decode(fc.fs_read(asset)) === pdf;
  }, {path,pdf}, {timeout:15000});
}
async function capture(browser, base, width, height, file, row, name) {
  const page = await t.page(browser, base + "/?offscreen=" + width + "x" + height + "&storage=memory");
  try {
    await t.until(page, s => s.ready, "app ready");
    await page.evaluate(() => window.forgecad.loaded);
    await page.evaluate(f => window.forgecad.fc.app_open("/project/examples/electronics/analog/" + f + ".fg"), file);
    const state = await t.until(page, s => s.places.some(p => p.name === row), row, 45000);
    await page.evaluate(id => window.forgecad.fc.app_click(id, 0, false), row);
    if (file === "sensor-interface") {
      const selected = row.replace(":component:", ":selected:");
      await t.until(page, s => s.places.some(p => p.name === selected), selected);
    } else {
      // Input arrives on successive frames. Wait for the selected row to acquire the
      // same highlight as its active sheet or symbol before reading back the whole window.
      const parent = file === "analog-symbols" ? "electronics:schchip:Amplifier" : "electronics:sheet:main";
      const rectangles = [row,parent].map(id => state.places.find(p => p.name === id).rect);
      await page.waitForFunction(async rects => {
        const image = await window.forgecad.pixels();
        if (!image) return false;
        const colour = ([x,y,w]) => {
          const offset = 4 * (Math.floor(y + 3) * image.width + Math.floor(x + w - 6));
          const p = image.rgba;
          return (p[offset] << 16) | (p[offset + 1] << 8) | p[offset + 2];
        };
        return colour(rects[0]) === colour(rects[1]);
      }, rectangles, {timeout:20000});
    }
    const frame = await t.pixels(page);
    if (frame.width !== width || frame.height !== height || frame.colours < 12) throw Error("Incomplete editor frame");
    console.log(t.shot("web-" + name + ".png", frame));
    if (name === "symbol") {
      for (const id of ["electronics:pin-name", "electronics:pin-direction"]) {
        await t.until(page, s => s.places.some(p => p.name === id), id);
      }
      await verifyAttachedPdf(page);
      await page.evaluate(() => window.forgecad.fc.app_click("electronics:schchip:Resistor", 0, false));
      await t.until(page, s => s.places.some(p => p.name === "electronics:ref-prefix"), "symbol reference prefix");
    }
    if (name === "schematic") {
      const click = (id, button = 0) => page.evaluate(([id, button]) => window.forgecad.fc.app_click(id, button, false), [id, button]);
      const shown = id => t.until(page, s => s.places.some(p => p.name === id), id, 20000);
      await click("electronics:anchor:U1.VDD");
      await shown("electronics:inspection:main/U1.VDD");
      await shown("electronics:check:main/U1.VDD:@analog.local_bypass");
      await shown("electronics:rail:main/supply.net");
      const bypass = "electronics:check:main/U1.VDD:@analog.local_bypass";
      await click(bypass);
      await shown("electronics:unassign:main/local_cap");
      await click("electronics:unassign:main/local_cap");
      await t.until(page, s => !s.places.some(p => p.name === "electronics:unassign:main/local_cap"), "removed assignment");
      await click(bypass);
      await shown("electronics:assign:main/C2.P");
      await click("electronics:assign:main/C2.P");
      await shown("electronics:inspection:main/U1.VDD");
      await click("electronics:dock:Parts");
      await shown("electronics:part:analog.Amplifier");
      await click("electronics:grid");
      await shown("electronics:grid:50 mil");
      // The bottom-edge popup measures its contents on its first frame and then
      // moves above the button. Click its final screen position.
      await page.evaluate(async () => {
        for (let i = 0; i < 3; i++) await window.forgecad.pixels();
      });
      await click("electronics:grid:50 mil");
      await shown("electronics:pitch:1.27");
    }
  } finally {
    await page.close();
  }
}
async function checkSupply(browser, base) {
  const page = await t.page(browser, base + "/?offscreen=1400x860&storage=memory");
  try {
    await t.until(page, s => s.ready, "app ready");
    await page.evaluate(() => window.forgecad.loaded);
    for (const [mv, fits] of [[3300, true], [12000, false]]) {
      await page.evaluate(mv => {
        const fc = window.forgecad.fc;
        const dir = "/project/examples/electronics/analog/";
        const source = new TextDecoder().decode(fc.fs_read(dir + "powered-amplifier.fg"));
        const path = dir + "supply-" + mv + ".fg";
        fc.fs_write(path, new TextEncoder().encode(source.replace("voltage_mv: 3300", "voltage_mv: " + mv)));
        fc.app_open(path);
      }, mv);
      const anchor = "electronics:anchor:U1.VDD";
      // this document's own anchor: its name first, then two frames of it drawn (an idle page
      // draws only when asked; a click before its first frame mapped onto the old layout)
      await t.until(page, s => s.name === "supply-" + mv + ".fg" && s.places.some(p => p.name === anchor), anchor);
      await page.evaluate(async () => {
        for (let i = 0; i < 2; i++) await window.forgecad.pixels();
      });
      await page.evaluate(id => window.forgecad.fc.app_click(id, 0, false), anchor);
      const result = "electronics:voltage:main/U1.VDD:main/J1.P1:" + fits;
      await t.until(page, s => s.places.some(p => p.name === result), result, 20000);
      console.log(t.shot("web-supply-" + mv + ".png", await t.pixels(page)));
    }
  } finally {
    await page.close();
  }
}
// File > New PCB in the page, then the whole loop: place, route, check, save, reopen; the Manage
// tab and the Issues chip. Every wait is on the app's state.
async function newBoard(browser, base) {
  const page = await t.page(browser, base + "/?offscreen=1400x860&storage=memory");
  try {
    await t.until(page, s => s.ready, "app ready");
    await page.evaluate(() => window.forgecad.loaded);
    const click = id => page.evaluate(id => window.forgecad.fc.app_click(id, 0, false), id);
    const type = text => page.evaluate(text => window.forgecad.fc.app_type(text, false), text);
    const shown = id => t.until(page, s => s.places.some(p => p.name === id), id, 30000);
    // a frame drawn first: an idle page draws only when asked, and a click before it lands on
    // the layout of the frame before
    const drawn = () => page.evaluate(() => window.forgecad.pixels());
    const press = async id => { await shown(id); await drawn(); await click(id); };
    // a field takes the keys the frame after its click: then the text, then a frame to take it
    const fill = async (id, text) => {
      await press(id);
      await t.frames(page, await page.evaluate(() => window.forgecad.state()), 2);
      await type(text);
      await t.frames(page, await page.evaluate(() => window.forgecad.state()), 2);
    };
    await t.fileMenuItem(page, "New PCB");
    await t.until(page, s => s.pcb, "a new board", 30000);
    await page.evaluate(() => {
      const fc = window.forgecad.fc;
      const lib = fc.fs_read("/project/examples/electronics/footprints/filter-bank.fg");
      fc.fs_write("/project/eda/footprints/filter-bank.fg", lib);
      fc.app_save_as("/project/eda/board.fg");
    });
    await t.until(page, s => s.name === "board.fg", "saved as board.fg");
    await press("tool:Place Footprint");
    await fill("pcb:library-path", "footprints/filter-bank.fg");
    await press("pcb:link");
    await t.until(page, s => s.pcb && s.pcb.offered > 0, "the library linked", 30000);
    await fill("pcb:new-net", "VIN");
    await press("pcb:add-net");
    await t.until(page, s => s.pcb && s.pcb.nets > 0, "the net added", 30000);
    await press("pcb:package");
    await press("pcb:footprint:lib1.chip0805");
    await fill("pcb:reference", "R1");
    for (const pad of ["1", "2"]) {
      await press("pcb:pad:" + pad);
      const st = await t.until(page, s => s.places.some(p => p.name.startsWith("pcb:pad-net:" + pad + ":")), "nets for pad " + pad);
      await click(st.places.find(p => p.name.startsWith("pcb:pad-net:" + pad + ":")).name);
    }
    await press("pcb:view");
    await t.until(page, s => s.pcb && s.pcb.footprints === 1, "R1 placed", 30000);
    await press("tool:Route Track");
    await press("pcb:view:left");
    await press("pcb:view:right");
    await page.evaluate(() => window.forgecad.fc.app_type("", true));
    await t.until(page, s => s.pcb && s.pcb.tracks === 1, "a track", 30000);
    await press("eda:issues");
    await t.until(page, s => s.pcb && s.pcb.checks, "the checks shown");
    console.log(t.shot("web-board-checks.png", await t.pixels(page)));
    await page.evaluate(() => window.forgecad.fc.app_save());
    await t.until(page, s => s.pcb && !s.pcb.dirty, "saved");
    // reopened from what was written
    await page.evaluate(() => {
      const fc = window.forgecad.fc;
      fc.fs_write("/project/eda/again.fg", fc.fs_read("/project/eda/board.fg"));
      fc.app_open("/project/eda/again.fg");
    });
    await t.until(page, s => s.name === "again.fg" && s.pcb && s.pcb.footprints === 1 && s.pcb.tracks === 1, "the board reopened");
    // Manage: the same tabs as a part's, with the board's exports and links
    await press("tab:Manage");
    for (const id of ["tool:Save", "tool:Open", "tool:Fabrication Files", "tool:Board as 3D Part", "tool:Settings"]) await shown(id);
    console.log(t.shot("web-board-manage.png", await t.pixels(page)));
    await press("tool:Board as 3D Part");
    await t.until(page, s => !s.pcb && s.name === "again-blank.fg", "the board's blank as a part");
  } finally {
    await page.close();
  }
}
async function run(browser, base) {
  // ELECTRONICS_ONLY=board: the New PCB loop alone
  if (process.env.ELECTRONICS_ONLY === "board") return newBoard(browser, base);
  await capture(browser, base, 1600, 1000, "sensor-interface", "electronics:component:U1", "schematic");
  await capture(browser, base, 1400, 860, "analog-symbols", "electronics:schpin:VDD", "symbol");
  await capture(browser, base, 1024, 700, "sensor-interface", "electronics:component:C2", "compact");
  await checkSupply(browser, base);
  await newBoard(browser, base);
}
module.exports = run;
// The page from a URL, or a build's folder (CI: target/web) served here as static files.
function serveStatic(root) {
  const http = require("node:http"), fs = require("node:fs"), path = require("node:path");
  const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".txt": "text/plain" };
  return new Promise(ok => {
    const s = http.createServer((q, r) => {
      const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
      const f = path.join(root, u === "/" ? "index.html" : u);
      if (!f.startsWith(root) || !fs.existsSync(f) || fs.statSync(f).isDirectory()) {
        r.writeHead(404);
        return r.end();
      }
      r.writeHead(200, { "content-type": types[path.extname(f)] ?? "application/octet-stream" });
      fs.createReadStream(f).pipe(r);
    });
    s.listen(0, () => ok({ url: `http://127.0.0.1:${s.address().port}`, close: () => s.close() }));
  });
}
if (require.main === module) (async () => {
  const arg = process.argv[2];
  const served = /^https?:/.test(arg) ? { url: arg, close() {} } : await serveStatic(require("node:path").resolve(arg));
  const browser = await t.browser();
  try { await run(browser, served.url); } finally { await browser.close(); served.close(); }
})().catch(e => {console.error(e); process.exitCode = 1;});

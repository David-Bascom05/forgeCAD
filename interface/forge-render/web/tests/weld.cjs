// Weldments in the browser, as tests/weld_ui.rs has them natively: the section picked in
// Parameters (the cut list follows the rebuild), a double click on the members statement, a
// member, an end cap and a corner plate opening each one's editor, and the cut list whole (every
// row and plate placed inside its panel) at 1400 and at 480 px wide.
//   [FORGE_WEB_SHOTS=DIR] node web/tests/weld.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");

const root = path.resolve(process.argv[2] ?? "web/out");
const s = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!f.startsWith(root) || !fs.existsSync(f) || fs.statSync(f).isDirectory()) {
    r.writeHead(404);
    return r.end();
  }
  const type = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }[path.extname(f)];
  r.writeHead(200, { "content-type": type ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});

const placed = (st, name) => st.places.find((x) => x.name === name);
const click = (p, name, double = false) => p.evaluate(([x, d]) => window.forgecad.fc.app_click(x, 0, d), [name, double]);
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

async function open(b, size) {
  const p = await t.page(b, `http://127.0.0.1:${s.address().port}/?offscreen=${size}&storage=memory`);
  await t.until(p, (st) => st.ready, "ready");
  await p.evaluate(() => window.forgecad.loaded);
  await p.evaluate(() => window.forgecad.fc.app_open("/project/examples/weldments/table_frame.fg"));
  await t.until(p, (st) => st.built?.checked && st.done >= st.seq && st.weld?.sections?.length === 3, "the frame built");
  return p;
}

async function press(p, name, double = false) {
  await t.until(p, (st) => placed(st, name), name, 60000);
  await click(p, name, double);
}

async function keep(p, name) {
  await pause(300);
  const f = await t.pixels(p);
  console.log(`  ${name} ${t.shot(name, f)}`);
}

/// The cut list up: every row's and plate's place inside the panel's.
async function wholeCutList(p, tag) {
  await press(p, "tab:Weldments");
  await press(p, "tool:Cut List");
  const st = await t.until(p, (st) => st.weld?.cutlist && placed(st, "weld:cutlist") && placed(st, "weld:cutlist:plate:5"), "the cut list");
  const win = placed(st, "weld:cutlist").rect;
  const inside = (r) => r[0] + r[2] <= win[0] + win[2] + 0.5 && r[0] >= win[0] - 0.5;
  for (let k = 0; k < 3; k++) {
    assert.ok(inside(placed(st, `weld:cutlist:row:${k}`).rect), `${tag}: row ${k} past the panel`);
    assert.ok(inside(placed(st, `weld:cutlist:members:${k}`).rect), `${tag}: row ${k}'s members past the panel`);
  }
  for (let k = 0; k < 6; k++) assert.ok(inside(placed(st, `weld:cutlist:plate:${k}`).rect), `${tag}: plate ${k} past the panel`);
  assert.ok(!placed(st, "weld:cutlist:elided"), `${tag}: a cell cut short`);
  await keep(p, `web-weld-cutlist-${tag}.png`);
  console.log(`ok - ${tag}: the cut list's 3 rows and 6 plates inside its panel, none cut short`);
}

s.listen(0, async () => {
  const b = await t.browser();
  let failed = 0;
  const run = async (what, f) => {
    try {
      await f();
    } catch (e) {
      failed++;
      console.log(`not ok - ${what}: ${e.stack ?? e}`);
    }
  };
  await run("the cut list at 1400", async () => {
    const p = await open(b, "1400x860");
    await wholeCutList(p, "1400");
    t.check(p);
    await p.close();
  });
  await run("the cut list at 480", async () => {
    const p = await open(b, "480x860");
    await wholeCutList(p, "480");
    t.check(p);
    await p.close();
  });
  await run("the section in Parameters", async () => {
    const p = await open(b, "1400x860");
    await press(p, "tab:Manage");
    await press(p, "tool:Parameters");
    await t.until(p, (st) => st.weld?.params, "Parameters up");
    await press(p, "fg:param:sec:size");
    await press(p, "fg:param:sec:size:50x50x3");
    await t.until(p, (st) => st.weld.sections.every((x) => x === "SHS 50x50x3") && st.done >= st.seq, "the cut list rebuilt in SHS 50x50x3", 120000);
    await press(p, "tab:Weldments");
    await press(p, "tool:Cut List");
    await t.until(p, (st) => st.weld?.cutlist, "the cut list");
    await keep(p, "web-weld-params-section.png");
    console.log("ok - the section picked in Parameters, the cut list rebuilt in it");
    t.check(p);
    await p.close();
  });
  await run("double clicks", async () => {
    const p = await open(b, "1400x860");
    await press(p, "tab:Weldments");
    // the tab's frame drawn before the double click: an idle page draws none till asked, and
    // two frames back to back put the tab's click within egui's double-click time of the row's
    await t.until(p, (st) => st.tab === 10, "the Weldments tab");
    for (const [row, want] of [
      ["fg:row:fr", (w) => w.edit === "fr"],
      ["fg:row:fr[4]", (w) => w.edit === "fr[4]"],
      ["fg:row:foot", (w) => w.tool === "endcap"],
      ["fg:row:brace", (w) => w.tool === "cornerplate"],
    ]) {
      await pause(600);
      await press(p, row, true);
      await t.until(p, (st) => st.weld && want(st.weld), `${row}'s editor`, 60000);
      if (row === "fg:row:fr[4]") await keep(p, "web-weld-member-editor.png");
      // closed again: its × or Cancel
      await press(p, row.startsWith("fg:row:fr") ? "weld:edit:close" : "fg:tool:cancel");
      await t.until(p, (st) => !st.weld.edit && !st.weld.tool, `${row}'s editor closed`, 60000);
      console.log(`ok - a double click on ${row} opens its editor`);
    }
    t.check(p);
    await p.close();
  });
  await b.close();
  s.close();
  process.exit(failed ? 1 : 0);
});

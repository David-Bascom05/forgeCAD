// File > Import… in the page: a FreeCAD document (made here, two bodies) picked, its Import
// dialog's bodies chosen, its loading state, its report, and the part file written to the
// project and opened, the same bytes `forgecad import` writes (when $FORGECAD's binary is there).
//   node web/tests/import_fcstd.cjs OUT                 (OUT: web/build.sh's output)
//   FORGE_WEB_SHOTS=DIR node web/tests/import_fcstd.cjs OUT   the review set at three sizes
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const t = require("./lib.cjs");

// ----- the document: as tests/import.rs makes it --------------------------------------------
const line = (a, b) =>
  `<Geometry type="Part::GeomLineSegment"><LineSegment StartX="${a[0]}" StartY="${a[1]}" StartZ="0" EndX="${b[0]}" EndY="${b[1]}" EndZ="0"/><Construction value="0"/></Geometry>`;
const circle = (c, r) =>
  `<Geometry type="Part::GeomCircle"><Circle CenterX="${c[0]}" CenterY="${c[1]}" CenterZ="0" NormalX="0" NormalY="0" NormalZ="1" Radius="${r}"/><Construction value="0"/></Geometry>`;
const geo = (g) => `<GeometryList count="${g.length}">${g.join("")}</GeometryList>`;
const place = (z) => `<PropertyPlacement Px="0" Py="0" Pz="${z}" Q0="0" Q1="0" Q2="0" Q3="1" A="0" Ox="0" Oy="0" Oz="1"/>`;
const rect = (w, h) => {
  const [x, y] = [w / 2, h / 2];
  return geo([line([-x, -y], [x, -y]), line([x, -y], [x, y]), line([x, y], [-x, y]), line([-x, y], [-x, -y])]);
};
const label = (s) => ["Label", `<String value="${s}"/>`];
const body = (name, shown, tip, group) => [name, "PartDesign::Body", [label(shown), ["Tip", `<Link value="${tip}"/>`],
  ["Group", `<LinkList count="${group.length}">${group.map((g) => `<Link value="${g}"/>`).join("")}</LinkList>`]]];
const sketch = (name, z, g) => [name, "Sketcher::SketchObject", [["Placement", place(z)], ["Geometry", g]]];
const feature = (name, shown, kind, base, sk, length, ty) => [name, kind, [label(shown), ["BaseFeature", `<Link value="${base}"/>`],
  ["Profile", `<LinkSub value="${sk}"/>`], ["Length", `<Float value="${length}"/>`], ["Type", `<Integer value="${ty}"/>`],
  ["Shape", `<Part file="Shape.brp"/>`]]];
// one straight edge, as FreeCAD stores a shape (forge-import's tests' own)
const EDGE = "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 0 -20 10 1 0 0\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n-30 -20 10\n0 0\n\n0101101\n*\nVe\n1e-07\n30 -20 10\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 -30 30\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n";
function documentXml() {
  const objs = [
    body("Body", "Bracket", "Pocket", ["Sketch", "Pad", "Sketch001", "Pocket"]),
    sketch("Sketch", 0, rect(60, 40)),
    feature("Pad", "Plate", "PartDesign::Pad", "", "Sketch", 8, 0),
    sketch("Sketch001", 8, geo([circle([15, 5], 4)])),
    feature("Pocket", "Bolt hole", "PartDesign::Pocket", "Pad", "Sketch001", 3, 0),
    body("Body001", "Cover", "Pocket001", ["Sketch002", "Pad001", "Sketch003", "Pocket001"]),
    sketch("Sketch002", 0, rect(30, 20)),
    feature("Pad001", "Lid", "PartDesign::Pad", "", "Sketch002", 4, 0),
    sketch("Sketch003", 4, geo([circle([0, 0], 3)])),
    feature("Pocket001", "Vent", "PartDesign::Pocket", "Pad001", "Sketch003", 2, 3),
  ];
  const types = objs.map(([n, ty]) => `<Object type="${ty}" name="${n}"/>`).join("");
  const data = objs.map(([n, , ps]) =>
    `<Object name="${n}"><Properties Count="${ps.length}">${ps.map(([k, v]) => `<Property name="${k}" type="x">${v}</Property>`).join("")}</Properties></Object>`).join("");
  return `<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion="4" FileVersion="1"><Objects Count="${objs.length}">${types}</Objects><ObjectData Count="${objs.length}">${data}</ObjectData></Document>\n`;
}

const SIZES = process.env.FORGE_WEB_SHOTS ? [[1400, 860], [1600, 1000], [1024, 700]] : [[1400, 860]];

(async () => {
  const root = path.resolve(process.argv[2] ?? "web/out");
  const { zip } = await import(path.join(root, "zip.js"));
  const enc = new TextEncoder();
  const made = zip([
    { path: "Document.xml", bytes: enc.encode(documentXml()) },
    { path: "Shape.brp", bytes: enc.encode(EDGE) },
  ]);
  const fcstd = Buffer.from(made instanceof Blob ? await made.arrayBuffer() : made);
  // the CLI's files, to compare with, where the binary is
  let cli = null;
  if (fs.existsSync(t.bins.forgecad)) {
    const dir = t.tmpdir("import-cli");
    fs.writeFileSync(path.join(dir, "Bracket.FCStd"), fcstd);
    require("node:child_process").execFileSync(t.bins.forgecad, ["import", path.join(dir, "Bracket.FCStd"), "-o", dir]);
    cli = fs.readFileSync(path.join(dir, "Bracket.Body.fg"), "utf8");
  }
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
  await new Promise((ok) => s.listen(0, ok));
  const b = await t.browser();
  const click = (p, name) => p.evaluate((x) => window.forgecad.fc.app_click(x, 0, false), name);
  const placed = (p, name) => t.until(p, (st) => st.audit?.places.some(([n]) => n === name), name, 60000);
  // (an idle app draws no frames of its own: the read-back draws the one kept)
  const keep = async (p, name) => {
    const f = await t.pixels(p);
    console.log(`${name} ${t.shot(name, f)}`);
  };
  try {
    for (const [w, h] of SIZES) {
      const tag = `${w}x${h}`;
      const p = await b.newPage({ viewport: { width: w, height: h } });
      p.problems = [];
      p.on("console", (m) => /panicked|forge worker/.test(m.text()) && p.problems.push(m.text()));
      p.on("pageerror", (e) => p.problems.push(`page error: ${e.message}`));
      await p.goto(`http://127.0.0.1:${s.address().port}/?offscreen=${w}x${h}&storage=memory`);
      await t.until(p, (st) => st.ready, "ready", 120000);
      await p.evaluate(() => window.forgecad.loaded);
      await p.evaluate(() => window.forgecad.fc.app_audit(true));
      // File: Import… under Open…
      await p.mouse.click(33, 55);
      let st = await placed(p, "file-menu:Import…");
      await keep(p, `web-${tag}-1-file-menu.png`);
      const [x, y, iw, ih] = st.audit.places.find(([n]) => n === "file-menu:Import…")[1];
      await p.mouse.click(x + iw / 2, y + ih / 2);
      // the page's picker, then the app's dialog
      await p.waitForSelector("#forge-import-file", { timeout: 30000, state: "attached" });
      await p.setInputFiles("#forge-import-file", { name: "Bracket.FCStd", mimeType: "application/zip", buffer: fcstd });
      st = await t.until(p, (st) => st.import?.stage === "choose", "the Import dialog", 60000);
      assert.deepEqual(st.import.bodies, [{ name: "Body", on: true }, { name: "Body001", on: true }]);
      st = await placed(p, "import:ok");
      assert.ok(!st.audit.places.some(([n]) => n === "import:choose"), "a page's folder is its project's");
      await keep(p, `web-${tag}-2-bodies.png`);
      // Cover left out; held, so the loading state stays up for its picture
      await click(p, "import:body:Body001");
      await t.until(p, (st) => st.import.bodies[1].on === false, "Cover unticked");
      await p.evaluate(() => window.forgecad.fc.app_import_hold(true));
      await click(p, "import:ok");
      st = await t.until(p, (st) => st.import?.stage === "asked" && st.import.loading_drawn > 0, "the loading state");
      st = await placed(p, "import:loading");
      await keep(p, `web-${tag}-3-loading.png`);
      await p.evaluate(() => window.forgecad.fc.app_import_hold(false));
      st = await t.until(p, (st) => st.import?.stage === "done", "the report", 120000);
      assert.deepEqual(st.import.report.parts, ["/project/Bracket.Body.fg"], JSON.stringify(st.import.report));
      assert.match(st.import.report.summary, /^Imported 1 of 1 body · 2 of 2 features translated/);
      // the part file in the project, opened and built
      const text = await p.evaluate(() => new TextDecoder().decode(window.forgecad.fc.fs_read("/project/Bracket.Body.fg")));
      assert.match(text, /^# FreeCAD body Body/);
      if (cli !== null) assert.equal(text, cli, "not the bytes forgecad import writes");
      st = await t.until(p, (st) => st.path === "/project/Bracket.Body.fg" && st.built?.checked && st.built.ok, "the part built", 120000);
      st = await placed(p, "import:summary");
      await keep(p, `web-${tag}-4-report.png`);
      await click(p, "import:done");
      await t.until(p, (st) => st.import === null, "the report closed");
      if (p.problems.length) throw new Error(p.problems.join("\n"));
      console.log(`ok - ${tag}: File > Import of a FreeCAD file${cli === null ? "" : " (the CLI's bytes)"}`);
      await p.close();
    }
  } finally {
    await b.close();
    s.close();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

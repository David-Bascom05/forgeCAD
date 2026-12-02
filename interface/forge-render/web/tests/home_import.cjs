// Home's Import in the page (research/hosted/HOME.md §3.5): a server folder's documents listed
// with the session cookie, files uploaded into it through the picker (setInputFiles) and by a drop
// (the server's pre-check, chunks, one write), the result list and the files on the server; a drop
// into the page's own project folder ("This browser", or the folder `forgecad web` serves).
//   node web/tests/home_import.cjs OUT   (OUT: web/build.sh's output; forge-server and forgecad
//   built release, or FORGE_SERVER / FORGECAD naming them). Its pictures are home_web.cjs's.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const t = require("./lib.cjs");

const PART = `shared L = 60
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, 30))
}
base = extrude(plan, 6)
`;
const PW = "a long walk by the harbour";
const server = process.env.FORGE_SERVER ?? path.join(t.bins.forgecad, "../forge-server");

const home = (p) => p.evaluate(() => window.forgecad?.state().home ?? null);
const click = (p, name, double = false) => p.evaluate(([n, d]) => window.forgecad.fc.app_click(n, 0, d), [name, double]);
const wait = async (p, f, what, ms = 60000) => {
  const t0 = Date.now();
  let h;
  while (Date.now() - t0 < ms) {
    h = await home(p);
    if (h && f(h)) return h;
    await new Promise((r) => setTimeout(r, 50));
  }
  const status = await p.evaluate(() => window.forgecad?.state().status);
  throw new Error(`timed out: ${what}: ${JSON.stringify(h)} (status: ${status})`);
};
/// Into a folder of the listing (double-clicked until the app is in it: its row is drawn a
/// frame after the listing comes).
const into = async (p, name) => {
  for (let k = 0; k < 20 && (await home(p)).dir !== name; k++) {
    await click(p, `docs:row:${name}`, true);
    // the folder taken before another double-click: one landing after it, on the row now drawn
    // where this one was (frame.fg), would open that document
    const t0 = Date.now();
    while (Date.now() - t0 < 2000 && (await home(p)).dir !== name) await new Promise((r) => setTimeout(r, 50));
  }
};
const done = (h) => h.import.rows.length > 0 && !h.import.running;

/// A drop of files (name, text) on the page at (x, y), as a person's drag from the desktop.
const drop = (p, files, x, y) =>
  p.evaluate(
    ([files, x, y]) => {
      const dt = new DataTransfer();
      for (const [name, text] of files) dt.items.add(new File([text], name));
      for (const type of ["dragover", "drop"]) {
        window.dispatchEvent(new DragEvent(type, { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true }));
      }
    },
    [files, x, y],
  );

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("home-web");
  const srvDir = t.tmpdir("home-web-srv");
  fs.mkdirSync(path.join(srvDir, "pump"));
  fs.writeFileSync(path.join(srvDir, "pump/frame.fg"), PART);
  const add = spawnSync(server, [srvDir, "user", "add", "ana", "--accounts"], {
    env: { ...process.env, FORGE_PASSWORD: PW },
    encoding: "utf8",
  });
  assert.equal(add.status, 0, add.stderr);
  const wport = 20000 + Math.floor(Math.random() * 20000);
  const sport = 40000 + Math.floor(Math.random() * 10000);
  const srv = spawn(server, [srvDir, "--accounts", "--port", String(sport), "--origin", `http://localhost:${wport}`], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if (process.env.VERBOSE) srv.stderr.on("data", (d) => process.stderr.write(d));
  let web, b;
  try {
    const raw = await t.readyUrl(srv, srv.stderr, / at (ws:\/\/\S+\/sync)$/);
    const ws = raw.replace("127.0.0.1", "localhost");
    const served = await t.serve(dir, app, ["--port", String(wport), "--sync", ws]);
    web = served.proc;
    b = await t.browser();
    const signedIn = async (p) => {
      const r = await p.context().request.post(`http://localhost:${sport}/api/signin`, {
        data: { name: "ana", password: PW },
        headers: { Origin: `http://localhost:${sport}` },
      });
      assert.equal(r.status(), 200, await r.text());
    };
    const url = `${served.url.replace("127.0.0.1", "localhost")}?offscreen=1400x860&sync=${encodeURIComponent(ws)}`;
    const p = await t.page(b, url, signedIn);
    await wait(p, (h) => h.active, "Home, with nothing open");

    // the server's place: its projects, then pump's documents
    for (let k = 0; k < 100 && !(await home(p)).place.startsWith("Server"); k++) {
      await click(p, "docs:place:server:localhost");
      await new Promise((r) => setTimeout(r, 100));
    }
    await wait(p, (h) => h.entries.includes("pump"), "the server's projects");
    await into(p, "pump");
    await wait(p, (h) => h.dir === "pump" && h.entries.includes("frame.fg"), "pump's documents");
    console.log("ok - the server's folder listed with the session cookie");

    // the picker (setInputFiles): uploaded into pump
    const src = t.tmpdir("home-web-src");
    fs.writeFileSync(path.join(src, "jig.fg"), PART);
    fs.writeFileSync(path.join(src, "notes.docx"), "not a document");
    // Import on for pump before the pick (an editor there), and the picker's console kept: if
    // the page's chooser never comes, the state and what the page said are the failure's words
    await wait(p, (h) => h.import_to?.on, "Import on for pump");
    const said = [];
    p.on("console", (m) => said.push(m.text().slice(0, 300)));
    const chooser = p.waitForEvent("filechooser", { timeout: 30000 }).catch(async (e) => {
      const s = await p.evaluate(() => window.forgecad?.state()).catch(() => null);
      const at = s?.places?.find((x) => x.name === "docs:import");
      throw new Error(
        `${e.message}; import_to ${JSON.stringify(s?.home?.import_to)}, docs:import at ` +
          `${JSON.stringify(at?.rect)}, status "${s?.status}", console: ${JSON.stringify(said.slice(-10))}`,
      );
    });
    // a person's click, not the app's injected one: a page may show its file chooser only with
    // a user's activation (Chromium: "File chooser dialog can only be shown with a user
    // activation"), which an injected click never gives
    const st = await p.evaluate(() => window.forgecad.state());
    const [x, y, w, hgt] = st.places.find((x) => x.name === "docs:import").rect;
    await p.mouse.click(x + w / 2, y + hgt / 2);
    await (await chooser).setFiles([path.join(src, "jig.fg"), path.join(src, "notes.docx")]);
    let h = await wait(p, done, "the picked files imported");
    const jig = h.import.rows.find((r) => r.name === "jig.fg");
    assert.equal(jig.state, "made", JSON.stringify(h.import));
    const docx = h.import.rows.find((r) => r.name === "notes.docx");
    assert.equal(docx.state, "refused");
    assert.match(docx.words, /^notes\.docx: ForgeCAD can't read \.docx\. It imports \.fg, STEP/);
    assert.equal(fs.readFileSync(path.join(srvDir, "pump/jig.fg"), "utf8"), PART);
    console.log(`ok - picked: ${h.import.summary}`);

    // a drop on the listing: uploaded too; the same name again is a clash with Keep both
    await drop(p, [["plate.fg", PART]], 900, 520);
    h = await wait(p, (h) => done(h) && h.import.rows.some((r) => r.name === "plate.fg" && r.state !== "working" && r.state !== "waiting"), "the dropped file imported");
    assert.equal(h.import.rows.find((r) => r.name === "plate.fg").state, "made", JSON.stringify(h.import));
    assert.equal(fs.readFileSync(path.join(srvDir, "pump/plate.fg"), "utf8"), PART);
    await drop(p, [["plate.fg", PART]], 900, 520);
    h = await wait(p, (h) => done(h) && h.import.rows.filter((r) => r.name === "plate.fg").length === 2, "the clash");
    const clash = h.import.rows.filter((r) => r.name === "plate.fg")[1];
    assert.equal(clash.state, "refused");
    assert.match(clash.words, /already here/);
    await wait(p, (h) => h.entries.includes("plate.fg"), "the listing again");
    const stage = path.join(srvDir, ".forgecad/server/staging");
    const left = fs.existsSync(stage) ? fs.readdirSync(stage).flatMap((a) => fs.readdirSync(path.join(stage, a))) : [];
    assert.deepEqual(left, [], "nothing left staged");
    console.log(`ok - dropped: ${h.import.summary}`);

    // Cancel while a chunk is on its way: the row says it stops after that chunk, then nothing is
    // left (no file, nothing staged). Each chunk is held back a little, so there is a "during".
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    await p.route("**/api/files/upload?**", async (r) => {
      await new Promise((res) => setTimeout(res, 400));
      await r.continue();
    });
    const big = "0\n".repeat(3 << 20);
    const rowsBefore = (await home(p)).import.rows.length;
    await drop(p, [["big.dxf", big]], 900, 520);
    const started = Date.now();
    let cancelAt = null;
    while (!cancelAt && Date.now() - started < 30000) {
      const st = await p.evaluate(() => window.forgecad.state());
      const row = st.home.import.rows.find((r) => r.name === "big.dxf");
      if (row?.state === "working") cancelAt = st.audit?.places?.find(([k]) => k === "import:cancel:big.dxf");
      if (!cancelAt) await new Promise((r) => setTimeout(r, 30));
    }
    assert.ok(cancelAt, "the row's Cancel while it uploads");
    await new Promise((r) => setTimeout(r, 500));
    await click(p, "import:cancel:big.dxf");
    let saying = false;
    for (let k = 0; k < 40 && !saying; k++) {
      const st = await p.evaluate(() => window.forgecad.state());
      saying = !!st.audit?.places?.some(([k]) => k === "import:cancelling:big.dxf");
      if (!saying) await new Promise((r) => setTimeout(r, 25));
    }
    assert.ok(saying, "Cancelling after the current 1 MB…");
    h = await wait(p, (h) => h.import.rows.length > rowsBefore && h.import.rows.find((r) => r.name === "big.dxf").state === "cancelled", "the upload cancelled");
    await p.unroute("**/api/files/upload?**");
    assert.ok(!fs.existsSync(path.join(srvDir, "pump/big.dxf")), "nothing written");
    const left2 = fs.existsSync(stage) ? fs.readdirSync(stage).flatMap((a) => fs.readdirSync(path.join(stage, a))) : [];
    assert.deepEqual(left2, [], "nothing left staged after a cancel");
    console.log("ok - Cancel mid-chunk: said, then nothing left behind");
    t.check(p);

    // the page's own project ("This browser", here forgecad web's folder): a drop goes there
    await click(p, "docs:place:folder:project");
    await wait(p, (h) => h.dir === "/project", "the project's place");
    await drop(p, [["bracket.fg", PART]], 900, 520);
    await wait(p, (h) => h.entries.includes("bracket.fg"), "the dropped file in the project");
    await p.evaluate(() => window.forgecad.settled());
    const t0 = Date.now();
    while (!fs.existsSync(path.join(dir, "bracket.fg")) && Date.now() - t0 < 20000) await new Promise((r) => setTimeout(r, 50));
    assert.equal(fs.readFileSync(path.join(dir, "bracket.fg"), "utf8"), PART);
    console.log("ok - a drop into the page's own project is kept there");
    await p.close();
    console.log("home_import: all ok");
  } finally {
    await b?.close();
    web?.kill();
    srv.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

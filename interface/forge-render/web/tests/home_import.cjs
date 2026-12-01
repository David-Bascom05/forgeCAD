// Home's Import in the page (research/hosted/HOME.md §3.5): a server folder's documents listed
// with the session cookie, files uploaded into it through the picker (setInputFiles) and by a drop
// (the server's pre-check, chunks, one write), the result list and the files on the server; a drop
// into the page's own project folder ("This browser", or the folder `forgecad web` serves).
//   node web/tests/home_import.cjs OUT   (OUT: web/build.sh's output; forge-server and forgecad
//   built release, or FORGE_SERVER / FORGECAD naming them). FORGE_WEB_SHOTS=DIR keeps pictures at
//   1400x860 and 480x800.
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
  for (let k = 0; k < 100 && (await home(p)).dir !== name; k++) {
    await click(p, `docs:row:${name}`, true);
    await new Promise((r) => setTimeout(r, 100));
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

async function shots(b, url, signedIn, tag) {
  if (!process.env.FORGE_WEB_SHOTS) return;
  for (const [w, h] of [[1400, 860], [480, 800]]) {
    const p = await t.page(b, url.replace(/offscreen=\d+x\d+/, `offscreen=${w}x${h}`), signedIn);
    // the project's part opens first: Home by its tab
    await p.waitForFunction(() => window.forgecad?.loaded);
    await p.evaluate(() => window.forgecad.loaded);
    await new Promise((r) => setTimeout(r, 500));
    await click(p, "home:tab");
    await wait(p, (s) => s.active, "Home");
    // (the server's place shows once the page has asked who is signed in: clicked until it is in)
    for (let k = 0; k < 100 && !(await home(p)).place.startsWith("Server"); k++) {
      // narrow: the places are behind the Places chip
      if (w <= 850) await click(p, "docs:places");
      await new Promise((r) => setTimeout(r, 100));
      await click(p, "docs:place:server:localhost");
      await new Promise((r) => setTimeout(r, 100));
    }
    await wait(p, (s) => s.entries.includes("pump"), "the server's projects");
    await into(p, "pump");
    await wait(p, (s) => s.entries.includes("jig.fg"), "pump listed");
    await new Promise((r) => setTimeout(r, 300));
    console.log(`  ${t.shot(`home-web-${tag}-${w}x${h}.png`, await t.pixels(p))}`);
    await p.close();
  }
}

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
    const chooser = p.waitForEvent("filechooser");
    await click(p, "docs:import");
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
    await shots(b, url, signedIn, "server");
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

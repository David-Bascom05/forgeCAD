// Home in the page, state by state (research/hosted/HOME.md §3, §4), at 1400x860 and 480x800:
// Recent with this browser's documents, its project folder as a list and a grid, New folder,
// Copy and Delete (naming the documents that use it) there, Import's tray, its drop highlight and
// its result, a server folder the account only views refusing a drag, and Account sending you to
// the server's own page. Each state is checked; FORGE_WEB_SHOTS=DIR keeps a picture of it.
//   node web/tests/home_web.cjs OUT   (OUT: web/build.sh's output; forge-server and forgecad
//   built release, or FORGE_SERVER / FORGECAD naming them)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const { request } = require("playwright");
const t = require("./lib.cjs");

const PART = `shared L = 60
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, 30))
}
base = extrude(plan, 6)
`;
// line 3 places plate.fg: Delete of plate.fg names it
const ASM = `assembly

base = part("plate.fg", ground: true)
`;
const PW = "a long walk by the harbour";
const BOSS = "the owner's own long password";
const server = process.env.FORGE_SERVER ?? path.join(t.bins.forgecad, "../forge-server");
const SIZES = [
  [1400, 860],
  [480, 800],
];

const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const state = (p) => p.evaluate(() => window.forgecad?.state() ?? null);
const home = async (p) => (await state(p))?.home ?? null;
const click = (p, name, double = false) => p.evaluate(([n, d]) => window.forgecad.fc.app_click(n, 0, d), [name, double]);
const placed = async (p, key) => ((await state(p))?.audit?.places ?? []).find(([k]) => k === key)?.[1] ?? null;
const wait = async (p, f, what, ms = 60000) => {
  const t0 = Date.now();
  let h;
  while (Date.now() - t0 < ms) {
    h = await home(p);
    if (h && f(h)) return h;
    await pause(50);
  }
  throw new Error(`timed out: ${what}: ${JSON.stringify(h)} (status: ${(await state(p))?.status})`);
};
const waitPlaced = async (p, key, what) => {
  const t0 = Date.now();
  while (Date.now() - t0 < 30000) {
    const r = await placed(p, key);
    if (r) return r;
    await pause(50);
  }
  throw new Error(`timed out: ${what} (${key} never drawn)`);
};
/// A place in the side list (behind the Places chip when narrow), until the app is in it.
const place = async (p, key, inPlace) => {
  for (let k = 0; k < 40 && !inPlace(await home(p)); k++) {
    // the chip only to open the list (it toggles: a second click on it closes what the first
    // opened), and the place clicked only once it is drawn
    if (!(await placed(p, key)) && (await placed(p, "docs:places"))) {
      await click(p, "docs:places");
      for (let j = 0; j < 20 && !(await placed(p, key)); j++) await pause(50);
    }
    if (await placed(p, key)) await click(p, key);
    for (let j = 0; j < 10 && !inPlace(await home(p)); j++) await pause(50);
  }
  assert.ok(inPlace(await home(p)), `never in ${key}`);
};
/// Into a folder of the listing: double-clicked, then a moment for it to take (a second
/// double-click queued behind the first lands on a row of the folder it opened).
const into = async (p, name) => {
  for (let k = 0; k < 40 && (await home(p)).dir !== name; k++) {
    if (await placed(p, `docs:row:${name}`)) await click(p, `docs:row:${name}`, true);
    for (let j = 0; j < 10 && (await home(p)).dir !== name; j++) await pause(50);
  }
  assert.equal((await home(p)).dir, name);
};
const files = (p, list, x, y, types) =>
  p.evaluate(
    ([list, x, y, types]) => {
      const dt = new DataTransfer();
      for (const [name, text] of list) dt.items.add(new File([text], name));
      for (const type of types) {
        window.dispatchEvent(new DragEvent(type, { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true }));
      }
    },
    [list, x, y, types],
  );
const shoot = async (p, name, w, h) => {
  await pause(400);
  console.log(`  ${t.shot(`home-web-${name}-${w}x${h}.png`, await t.pixels(p))}`);
};

/// This browser's project, at one size.
async function local(b, app, [w, h]) {
  const dir = t.tmpdir("home-web-local");
  fs.writeFileSync(path.join(dir, "plate.fg"), PART);
  fs.writeFileSync(path.join(dir, "frame.fg"), ASM);
  fs.writeFileSync(path.join(dir, "jig.fg"), PART);
  const served = await t.serve(dir, app);
  try {
    const p = await t.page(b, `${served.url}?offscreen=${w}x${h}`);
    await p.waitForFunction(() => window.forgecad?.loaded);
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    // two of its documents opened: Recent lists them, under This browser's folder
    await p.evaluate(() => window.forgecad.fc.app_open("/project/plate.fg"));
    await pause(1500);
    await click(p, "home:tab");
    await wait(p, (s) => s.active, "Home");
    await place(p, "docs:place:recent", (s) => s.place === "Recent");
    const recent = await wait(p, (s) => s.entries.includes("frame.fg") && s.entries.includes("plate.fg"), "Recent");
    console.log(`ok - ${w}x${h}: Recent lists this browser's documents (${recent.entries.join(", ")})`);
    await waitPlaced(p, "docs:row:plate.fg", "Recent's rows");
    await shoot(p, "recent", w, h);

    // the project's folder: a list, then a grid
    await place(p, "docs:place:folder:project", (s) => s.dir === "/project");
    await wait(p, (s) => ["frame.fg", "jig.fg", "plate.fg"].every((n) => s.entries.includes(n)), "the folder listed");
    await shoot(p, "folder-list", w, h);
    // (clicked until it takes: the Places chip's list, when narrow, may still be closing)
    for (let k = 0; k < 20 && !(await home(p)).grid; k++) {
      await click(p, "docs:view:grid");
      await pause(150);
    }
    await wait(p, (s) => s.grid, "the grid");
    await shoot(p, "folder-grid", w, h);
    for (let k = 0; k < 20 && (await home(p)).grid; k++) {
      await click(p, "docs:view:list");
      await pause(150);
    }
    await wait(p, (s) => !s.grid, "the list again");

    // New folder: its dialog, a name, Make
    await click(p, "docs:new_folder");
    await wait(p, (s) => s.new_folder, "New folder's dialog");
    await click(p, "docs:folder:name");
    await pause(100);
    await p.evaluate(() => window.forgecad.fc.app_type("fixtures", false));
    await pause(200);
    await shoot(p, "new-folder", w, h);
    await click(p, "docs:folder:make");
    await wait(p, (s) => !s.new_folder && s.entries.includes("fixtures"), "the folder made");
    // (an empty folder lives in the page's project; `forgecad web` mirrors files, so it reaches
    // the machine with its first file)
    console.log(`ok - ${w}x${h}: New folder`);

    // Copy: the chosen document beside itself
    await click(p, "docs:row:jig.fg");
    await pause(150);
    await click(p, "docs:copy");
    await wait(p, (s) => s.entries.includes("jig copy.fg"), "the copy");
    await p.evaluate(() => window.forgecad.settled());
    for (let k = 0; k < 100 && !fs.existsSync(path.join(dir, "jig copy.fg")); k++) await pause(100);
    assert.equal(fs.readFileSync(path.join(dir, "jig copy.fg"), "utf8"), PART, "the copy on the machine too");
    await shoot(p, "copy", w, h);
    console.log(`ok - ${w}x${h}: Copy`);

    // Delete of a used document: its confirmation names who uses it, in Where used's words
    await click(p, "docs:row:plate.fg");
    await pause(150);
    await click(p, "docs:delete");
    const c = (await wait(p, (s) => s.confirm, "Delete's confirmation")).confirm;
    assert.deepEqual(c.users, ["frame.fg"]);
    assert.equal(c.lines[0], "frame.fg, line 3: placed as base");
    await waitPlaced(p, "docs:confirm:use:0", "its user's row");
    await shoot(p, "delete-users", w, h);
    await click(p, "docs:confirm:cancel");
    await wait(p, (s) => !s.confirm, "the confirmation closed");
    assert.ok(fs.existsSync(path.join(dir, "plate.fg")), "Cancel deleted nothing");
    console.log(`ok - ${w}x${h}: Delete names frame.fg`);

    // Import: the drag's highlight, the tray, then its result
    const x = Math.floor(w / 2);
    const y = Math.floor(h * 0.55);
    await files(p, [["bracket.fg", PART]], x, y, ["dragover"]);
    await waitPlaced(p, "docs:drop", "the drop highlight");
    await shoot(p, "drop", w, h);
    await files(p, [["bracket.fg", PART], ["notes.docx", "not a document"], ["jig.fg", PART]], x, y, ["drop"]);
    const done = await wait(p, (s) => s.import.rows.length === 3 && !s.import.running, "the import");
    const row = (n) => done.import.rows.find((r) => r.name === n);
    assert.equal(row("bracket.fg").state, "made");
    assert.equal(row("notes.docx").state, "refused");
    assert.equal(row("jig.fg").state, "refused", "a clash");
    assert.match(row("jig.fg").words, /already here/);
    await wait(p, (s) => s.entries.includes("bracket.fg"), "the listing again");
    await p.evaluate(() => window.forgecad.settled());
    for (let k = 0; k < 100 && !fs.existsSync(path.join(dir, "bracket.fg")); k++) await pause(100);
    assert.equal(fs.readFileSync(path.join(dir, "bracket.fg"), "utf8"), PART, "kept on the machine");
    // the write's moment aside (.bracket.fg.writing) is never sent: no "Not kept"
    assert.doesNotMatch((await state(p)).status, /Not kept/);
    await shoot(p, "import-result", w, h);
    console.log(`ok - ${w}x${h}: Import: ${done.import.summary}`);
    t.check(p);
    await p.close();
  } finally {
    served.proc.kill();
  }
}

/// A server: a folder the account only views refuses a drag; Account is the server's own page.
async function hosted(b, app, srvDir, sport, ws, wport, [w, h]) {
  // the page's own project holds the server's document as the server has it: opened with
  // ?sync=, it syncs (a file only this browser has is refused by the server: "no such document")
  const dir = t.tmpdir("home-web-hosted");
  fs.mkdirSync(path.join(dir, "pump"));
  fs.writeFileSync(path.join(dir, "pump/frame.fg"), PART);
  const served = await t.serve(dir, app, ["--port", String(wport), "--sync", ws]);
  try {
    const signedIn = async (p) => {
      const r = await p.context().request.post(`http://localhost:${sport}/api/signin`, {
        data: { name: "ana", password: PW },
        headers: { Origin: `http://localhost:${sport}` },
      });
      assert.equal(r.status(), 200, await r.text());
    };
    const url = `${served.url.replace("127.0.0.1", "localhost")}?offscreen=${w}x${h}&sync=${encodeURIComponent(ws)}`;
    const p = await t.page(b, url, signedIn);
    await p.waitForFunction(() => window.forgecad?.loaded);
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    await pause(1500);
    const st = await state(p);
    assert.doesNotMatch(st.status ?? "", /Not synced/, "the server's own document syncs");
    await click(p, "home:tab");
    await wait(p, (s) => s.active, "Home");
    await place(p, "docs:place:server:localhost", (s) => s.place.startsWith("Server"));
    await wait(p, (s) => s.entries.includes("shared"), "the server's projects");
    // a project ana edits: its documents, listed with the session cookie
    await into(p, "pump");
    await wait(p, (s) => s.dir === "pump" && s.entries.includes("frame.fg"), "pump listed");
    assert.doesNotMatch((await state(p)).status ?? "", /not in/, "nothing opened on the way in");
    await shoot(p, "server", w, h);
    for (let k = 0; k < 50 && (await home(p)).dir !== ""; k++) {
      await click(p, "docs:crumb:0");
      await pause(100);
    }
    await wait(p, (s) => s.entries.includes("shared"), "the server's projects again");
    await into(p, "shared");
    await wait(p, (s) => s.dir === "shared" && s.dir_role === "viewer" && s.entries.includes("spec.fg"), "shared, as a viewer");
    await files(p, [["jig.fg", PART]], Math.floor(w / 2), Math.floor(h * 0.55), ["dragover"]);
    await waitPlaced(p, "docs:drop", "the refusal highlight");
    await shoot(p, "viewer-drop", w, h);
    await files(p, [["jig.fg", PART]], Math.floor(w / 2), Math.floor(h * 0.55), ["drop"]);
    await pause(500);
    assert.equal((await home(p)).import.rows.length, 0, "the drop isn't taken");
    assert.match((await state(p)).status, /You can't add files to shared: you're a viewer/);
    assert.ok(!fs.existsSync(path.join(srvDir, "shared/jig.fg")));
    console.log(`ok - ${w}x${h}: a viewer's folder refuses the drop`);

    // Account: the server's own page, a link away
    await click(p, "home:nav:account");
    await wait(p, (s) => s.section === "Account", "Account");
    await waitPlaced(p, "account:server_page", "the server page's link");
    await shoot(p, "account", w, h);
    const opened = p.context().waitForEvent("page", { timeout: 10000 });
    await click(p, "account:server_page");
    const tab = await opened;
    assert.match(tab.url(), new RegExp(`localhost:${sport}/console/#/me`));
    await tab.close();
    console.log(`ok - ${w}x${h}: Account links to the server's page`);
    t.check(p);
    await p.close();
  } finally {
    served.proc.kill();
  }
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const srvDir = t.tmpdir("home-web-srv");
  fs.mkdirSync(path.join(srvDir, "pump"));
  fs.mkdirSync(path.join(srvDir, "shared"));
  fs.writeFileSync(path.join(srvDir, "pump/frame.fg"), PART);
  fs.writeFileSync(path.join(srvDir, "shared/spec.fg"), PART);
  for (const [name, pw] of [
    ["boss", BOSS],
    ["ana", PW],
  ]) {
    const add = spawnSync(server, [srvDir, "user", "add", name, "--accounts"], {
      env: { ...process.env, FORGE_PASSWORD: pw },
      encoding: "utf8",
    });
    assert.equal(add.status, 0, add.stderr);
  }
  const sport = 40000 + Math.floor(Math.random() * 10000);
  // the pages' ports, known before: the server trusts their origins (--origin)
  const wports = SIZES.map(() => 20000 + Math.floor(Math.random() * 20000));
  const srv = spawn(server, [srvDir, "--accounts", "--port", String(sport), ...wports.flatMap((w) => ["--origin", `http://localhost:${w}`])], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if (process.env.VERBOSE) srv.stderr.on("data", (d) => process.stderr.write(d));
  let b;
  try {
    const raw = await t.readyUrl(srv, srv.stderr, / at (ws:\/\/\S+\/sync)$/);
    const ws = raw.replace("127.0.0.1", "localhost");
    // the owner shares: ana edits pump, and only views shared
    const boss = await request.newContext({ baseURL: `http://localhost:${sport}`, extraHTTPHeaders: { Origin: `http://localhost:${sport}` } });
    assert.equal((await boss.post("/api/signin", { data: { name: "boss", password: BOSS } })).status(), 200);
    for (const g of [
      { scope: "pump", name: "ana", role: "editor" },
      { scope: "shared", name: "ana", role: "viewer" },
    ]) {
      const r = await boss.post("/api/sharing/grants", { data: g });
      assert.equal(r.status(), 200, await r.text());
    }
    await boss.dispose();
    b = await t.browser();
    for (const [k, size] of SIZES.entries()) {
      await local(b, app, size);
      await hosted(b, app, srvDir, sport, ws, wports[k], size);
    }
    console.log("home_web: all ok");
  } finally {
    await b?.close();
    srv.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

// Imported STEP through the real structural editor and its project file picker.
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");
const edges = require("./fea_edge_swap.cjs");

const fixture = path.join(t.repo, "examples/structural/imported_plate");
const name = "study.fg";
const spacing = 0.5;
const source = fs.readFileSync(path.join(fixture, name), "utf8");
const refined = source.replace("hole_size_mm = 1", `hole_size_mm = ${spacing}`);
const rebound = refined.replace("bore_center_mm = (29, 6, 1.5)", "bore_center_mm = (29, 9, 1.5)");
const fg = (...args) => execFileSync(t.bins.forgecad, args, { encoding: "utf8" });
const signature = (study) => fg("fea", study, "--mesh-signature").trim();

async function state(p, step, predicate) {
  return t.until(p, (s) => s.fea?.path === "/project/study.fg" && predicate(s), step, 60000);
}

async function click(p, key, menu = false) {
  const rect = (s) => menu
    ? s.audit?.places.find(([name]) => name === key)?.[1]
    : s.places.find((place) => place.name === `fea:${key}`)?.rect;
  const s = await t.until(p, (s) => rect(s)?.[2] > 0, `${key} available`, 30000);
  const [x, y, w, h] = rect(s);
  await p.mouse.click(x + w / 2, y + h / 2);
}

async function replace(p, dir, name, bytes) {
  await click(p, "file", true);
  await click(p, "file-menu:Open…", true);
  const picker = p.locator("#forge-open");
  await picker.waitFor({ state: "visible" });
  await p.locator("#forge-open-file").setInputFiles({
    name,
    mimeType: "application/octet-stream",
    buffer: Buffer.from(bytes),
  });
  await picker.waitFor({ state: "hidden" });
  await p.evaluate(() => window.forgecad.settled());
  assert.deepEqual(fs.readFileSync(path.join(dir, name)), Buffer.from(bytes));
}

function rimCenter(fea, y) {
  const [min, max] = fea.rim_bounds.CUT_clearance;
  assert.ok(Math.abs((max[0] + min[0]) / 2 - 29) <= 0.011, "bore X centre disagrees with STEP");
  assert.ok(Math.abs((max[1] + min[1]) / 2 - y) <= 0.011, "bore Y centre disagrees with STEP");
  assert.equal(min[2], 1.5);
  assert.equal(max[2], 1.5);
}

function deck(folder, y) {
  const output = path.join(folder, "pull.inp");
  fg("fea", path.join(folder, name), "--case-deck", "pull", output);
  const report = fg("fea", output, "--check-deck");
  assert.match(report, /^shell thickness 3 mm$/m);
  assert.match(report, /^resultant N \(1\.200000000000e2, 0\.000000000000e0, 0\.000000000000e0\)$/m);
  const moment = report.match(/^moment about origin N mm \(([^)]+)\)$/m);
  assert.ok(moment, report);
  assert.deepEqual(moment[1].split(", ").map(Number), [0, 180, -120 * y]);
  return fs.readFileSync(output);
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("fea-imported");
  const oracle = t.tmpdir("fea-imported-oracle");
  let browser, server;
  try {
    for (const folder of [dir, oracle]) {
      for (const file of [name, "imported.fg", "plate.step"]) {
        fs.copyFileSync(path.join(fixture, file), path.join(folder, file));
      }
    }
    const study = path.join(dir, name);
    const oracleStudy = path.join(oracle, name);
    const original = signature(study);
    fs.writeFileSync(oracleStudy, refined);
    const fine = signature(oracleStudy);
    assert.notEqual(fine, original, "refining the bore must change the mesh");

    server = await t.serve(dir, app);
    browser = await t.browser();
    const p = await t.page(browser, `${server.url}?open=${name}&offscreen=1280x800&threads=0`);
    await t.until(p, (s) => s.ready, "unthreaded app ready", 60000);
    await p.evaluate(() => window.forgecad.loaded);
    const ready = (s) => s.fea.viewport_ready && !s.fea.pending && !s.fea.error;
    const initial = await state(p, "imported plate drawn", ready);
    assert.ok(initial.fea.elements > 0);
    assert.equal(initial.fea.hole_size_mm, 1);
    rimCenter(initial.fea, 6);
    const liveSignature = () => p.evaluate(() => window.forgecad.meshSignature());
    assert.equal(await liveSignature(), original);

    // Split the actual STEP-derived S3 through the inspector and compare with cold CLI author/export.
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    const originalDeck = deck(dir, 6);
    const mesh = edges.parseDeck(originalDeck.toString("utf8"));
    await click(p, "xy");
    await edges.pick(p, mesh, {id:55});
    await click(p, "edit-edge");
    await click(p, "split-mode");
    await click(p, "edge-2");
    await state(p, "STEP split proposal", s => s.fea.split_node === mesh.nodes.size+1);
    await click(p, "split");
    const divided = await state(p, "STEP triangles split immediately", s => ready(s) && s.fea.elements === mesh.cells.size+2);
    assert.ok(initial.fea.shell_jobs_started > 0);
    assert.equal(divided.fea.shell_jobs_started, initial.fea.shell_jobs_started);
    fs.writeFileSync(oracleStudy, source);
    fs.writeFileSync(oracleStudy, fg("fea", oracleStudy, "--split-edge", "55", "2"));
    assert.equal(await liveSignature(), signature(oracleStudy));
    await click(p, "save");
    await state(p, "split saved", s=>!s.fea.dirty && !s.fea.saving);
    await p.evaluate(()=>window.forgecad.settled());
    assert.deepEqual(deck(dir, 6), deck(oracle, 6));
    await click(p, "undo");
    await state(p, "original imported mesh restored", s=>ready(s) && s.fea.elements===mesh.cells.size);
    assert.equal(await liveSignature(), original);
    await click(p, "save");
    await state(p, "undo saved", s=>!s.fea.dirty && !s.fea.saving);
    await p.evaluate(()=>window.forgecad.settled());
    assert.deepEqual(deck(dir, 6), originalDeck);
    fs.writeFileSync(oracleStudy, refined);

    const pick = async () => {
      const visible = await state(p, "visible imported S3 sample",
        (s) => ready(s) && s.fea.sample_element > 0);
      await click(p, "sample");
      return state(p, "pointer selected the displayed S3 cell",
        (s) => s.fea.selected_element === visible.fea.sample_element);
    };
    await pick();

    await click(p, "size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type(String(spacing));
    await click(p, "apply");
    const after = await state(p, "bore remeshed", (s) => ready(s) && s.fea.hole_size_mm === spacing);
    assert.ok(after.fea.elements > initial.fea.elements);
    assert.equal(await liveSignature(), fine);
    await click(p, "save");
    await state(p, "refined study saved", (s) =>
      s.fea.status.startsWith("Saved ") && !s.fea.dirty && !s.fea.saving);
    await p.evaluate(() => window.forgecad.settled());
    assert.equal(fs.readFileSync(study, "utf8"), refined);
    assert.deepEqual(deck(dir, 6), deck(oracle, 6));

    // Replace only the STEP with a genuinely revised solid. The browser still has
    // the picked mesh and the old centre recipe; neither can certify a new case.
    const picked = await pick();
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    const movedPart = path.join(oracle, "plate.fg");
    const movedStep = path.join(oracle, "plate.step");
    fs.writeFileSync(movedPart, fs.readFileSync(path.join(fixture, "plate.fg"), "utf8").replace("pt(29, 6)", "pt(29, 9)"));
    fg("export", movedPart, "ap242", "-o", movedStep);
    const movedBytes = fs.readFileSync(movedStep);
    const oldBytes = fs.readFileSync(path.join(dir, "plate.step"));
    assert.equal(movedBytes.length, oldBytes.length, "exercise same-length STEP replacement");
    assert.notDeepEqual(movedBytes, oldBytes);
    await replace(p, dir, "plate.step", movedBytes);
    await state(p, "moved STEP clears stale mesh, rim, and selection", (s) =>
      s.fea.revision > picked.fea.revision && !s.fea.pending
      && /bore_center_mm.*does not match/i.test(s.fea.error ?? s.fea.status)
      && !s.fea.viewport_ready && !s.fea.nodes && !s.fea.elements
      && !s.fea.selected_element && !s.fea.rim_bounds?.CUT_clearance);
    assert.equal(await liveSignature(), null);
    const refused = spawnSync(t.bins.forgecad, ["fea", study, "--case-deck", "pull", path.join(dir, "stale.inp")],
      { encoding: "utf8" });
    assert.equal(refused.status, 1, refused.stderr);
    assert.match(refused.stderr, /bore_center_mm.*does not match/i);
    assert.equal(fs.existsSync(path.join(dir, "stale.inp")), false);
    assert.equal(fs.readFileSync(study, "utf8"), refined);

    // Rebind through the authored recipe and reopen it via the ordinary picker.
    fs.writeFileSync(oracleStudy, rebound);
    const moved = signature(oracleStudy);
    assert.notEqual(moved, fine);
    await replace(p, dir, name, rebound);
    const recovered = await state(p, "updated bore recipe restores the imported mesh", ready);
    rimCenter(recovered.fea, 9);
    assert.equal(recovered.fea.hole_size_mm, spacing);
    assert.equal(await liveSignature(), moved);
    assert.deepEqual(deck(dir, 9), deck(oracle, 9));
    await pick();
    t.check(p);
    console.log("ok - imported STEP picking, bore refinement, saved deck, and invalidation/rebind agree with the CLI");
  } finally {
    await browser?.close();
    server?.proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
    fs.rmSync(oracle, { recursive: true, force: true });
  }
})().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});

// Open and edit a real shell study through the served application's canvas.
// Run with node web/tests/fea.cjs OUT, where OUT is the web/build.sh output.
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

const example = path.join(t.repo, "examples/structural");
const file = "plate_study.fg";
const part = "shell_plate.fg";
const qualityStudy = "quality_study.fg";
const conflictStudy = "conflict_study.fg";
const text = (p) => fs.readFileSync(p, "utf8");

function inspect(study) {
  const report = execFileSync(t.bins.forgecad, ["fea", study, "--inspect"], { encoding: "utf8" });
  const number = (pattern) => {
    const match = report.match(pattern);
    assert.ok(match, `missing ${pattern} in CLI output:\n${report}`);
    return Number(match[1]);
  };
  return {
    nodes: number(/^nodes (\d+)$/m),
    elements: number(/^S3 triangles (\d+)$/m),
    worst_element: number(/^minimum triangle quality .* at element (\d+)$/m),
  };
}

function matches(f, mesh) {
  return f && !f.pending && f.viewport_ready && Object.keys(mesh).every((key) => f[key] === mesh[key]);
}

function rect(s, key) {
  return s.places.find((place) => place.name === `fea:${key}`)?.rect;
}

async function click(p, key) {
  const s = await t.until(p, (s) => rect(s, key)?.[2] > 0, `${key} control visible`, 30000);
  const [x, y, w, h] = rect(s, key);
  await p.mouse.click(x + w / 2, y + h / 2);
}

async function meshState(p, mesh, size, reason) {
  return t.until(p, (s) => matches(s.fea, mesh) && s.fea.hole_size_mm === size, reason, 60000);
}

function editPart(dir, operation) {
  execFileSync(t.bins.forgecad, ["edit", path.join(dir, part), JSON.stringify(operation)], { stdio: "pipe" });
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("fea");
  const oracle = t.tmpdir("fea-oracle");
  let b, server;
  try {
    // The named centre parameter lets an ordinary CAD edit move the cut without changing its identity.
    const plate = text(path.join(example, part))
      .replace("shared bore_r", "shared bore_x = 30\nshared bore_r")
      .replace("width / 2", "bore_x");
    // Both target sizes pass the same quality gate on the baseline and revised part.
    const baseline = text(path.join(example, "shell_plate_study.fg")).replace("min_quality = 0.18", "min_quality = 0.10")
      + 'static_cases = {pull: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (100, 0, 0)}]}}\n';
    const study = path.join(dir, file);
    fs.writeFileSync(path.join(dir, part), plate);
    fs.writeFileSync(study, baseline);
    fs.writeFileSync(path.join(dir, conflictStudy), baseline);
    fs.writeFileSync(path.join(dir, qualityStudy), text(path.join(example, "shell_plate_study.fg"))
      .replace("hole_size_mm = 1", "hole_size_mm = 0.5"));
    fs.writeFileSync(path.join(oracle, part), plate);
    fs.writeFileSync(path.join(oracle, file), baseline.replace("hole_size_mm = 1", "hole_size_mm = 0.5"));
    const coarse = inspect(study);
    const fine = inspect(path.join(oracle, file));
    assert.ok(fine.elements > coarse.elements, "fixture must respond to a smaller hole size");

    const assembly = "seam_plate";
    for (const folder of [dir, oracle]) {
      fs.cpSync(path.join(example, assembly), path.join(folder, assembly), { recursive: true });
    }
    server = await t.serve(dir, app);
    b = await t.browser();
    const open = async (name = file) => {
      const p = await t.page(b, `${server.url}?open=${name}&offscreen=1280x800`);
      await t.until(p, (s) => s.ready, "application ready", 60000);
      await p.evaluate(() => window.forgecad.loaded);
      await t.until(p, (s) => s.fea?.path === `/project/${name}`, "the structural document opened", 60000);
      return p;
    };

    let p = await open();
    const initial = await meshState(p, coarse, 1, "initial mesh agrees with the native CLI");
    const boreX = (f) => {
      const [min, max] = f.rim_bounds.CUT_clearance;
      // The first rim vertex is on +X. With an odd segment count the -X extremum lies between vertices.
      assert.ok(Math.abs(max[0] - min[0] - 8) <= 0.011, "rim diameter exceeds the chord bound");
      return max[0] - 4;
    };
    assert.ok(Math.abs(boreX(initial.fea) - 30) < 1e-8);
    await click(p, "worst");
    await t.until(p, (s) => s.fea.selected_element === coarse.worst_element, "worst S3 selected", 30000);

    // Locating the worst cell also changes the camera. Read the next rendered frame before picking.
    await p.evaluate(async () => { await window.forgecad.pixels(); });
    const s = await t.until(p, (s) =>
      s.fea.viewport_ready && rect(s, "sample") && s.fea.sample_element > 0 && s.fea.sample_element !== coarse.worst_element,
      "a second visible triangle to pick", 30000);
    const [x, y, w, h] = rect(s, "sample");
    await p.mouse.click(x + w / 2, y + h / 2);
    await t.until(p, (st) => st.fea.selected_element === s.fea.sample_element, "pointer picked the displayed triangle", 30000);

    await click(p, "size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("0.5");
    await click(p, "apply");
    await meshState(p, fine, 0.5, "edited local size remeshed the cut");
    await click(p, "undo");
    await meshState(p, coarse, 1, "undo restored the coarse mesh");
    await click(p, "redo");
    await meshState(p, fine, 0.5, "redo restored the refined mesh");
    if (process.env.FEA_SCREENSHOT) {
      await click(p, "worst");
      await t.until(p, (s) => s.fea.selected_element === fine.worst_element && s.fea.viewport_ready, "refined worst element drawn", 30000);
      // Headless WebGPU renders offscreen. Save the app's actual rendered frame.
      const png = await p.evaluate(async () => {
        const frame = await window.forgecad.pixels();
        const canvas = document.createElement("canvas");
        canvas.width = frame.width;
        canvas.height = frame.height;
        const image = new ImageData(new Uint8ClampedArray(frame.rgba), frame.width, frame.height);
        canvas.getContext("2d").putImageData(image, 0, 0);
        return canvas.toDataURL("image/png").split(",")[1];
      });
      fs.writeFileSync(process.env.FEA_SCREENSHOT, Buffer.from(png, "base64"));
    }
    await click(p, "save");
    await t.until(p, (s) => s.fea?.status.startsWith("Saved "), "study saved", 30000);
    await p.evaluate(() => window.forgecad.settled());
    const saved = text(study);
    assert.match(saved, /^hole_size_mm\s*=\s*0\.5\s*$/m);
    assert.match(saved, /^hole_feature\s*=\s*"clearance"\s*$/m);
    assert.deepEqual(inspect(study), fine);
    // Reproduce the saved editor case headlessly and read the two independent exports back.
    const exportCase = (folder) => {
      const deck = path.join(folder, "pull.inp");
      execFileSync(t.bins.forgecad, ["fea", path.join(folder, file), "--case-deck", "pull", deck]);
      execFileSync(t.bins.forgecad, ["fea", deck, "--check-deck"]);
      return fs.readFileSync(deck);
    };
    assert.deepEqual(exportCase(dir), exportCase(oracle));
    const expectedSignature = execFileSync(t.bins.forgecad, ["fea", study, "--mesh-signature"], { encoding: "utf8" }).trim();
    assert.equal(await p.evaluate(() => window.forgecad.meshSignature()), expectedSignature);
    t.check(p);
    await p.close();

    // A new Playwright page/context reloads the saved project from the server, with no browser edits in memory.
    p = await open();
    await meshState(p, fine, 0.5, "saved controls and mesh survived reopening");
    t.check(p);
    await p.close();

    // A second writer changes the served study while this browser still holds the original ETag.
    p = await open(conflictStudy);
    await meshState(p, coarse, 1, "stale-save fixture opened");
    await click(p, "size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("0.5");
    await click(p, "apply");
    const draft = await meshState(p, fine, 0.5, "unsaved study draft remeshed");
    assert.equal(draft.fea.dirty, true);
    const externalPath = path.join(dir, conflictStudy);
    const external = baseline.replace("hole_size_mm = 1", "hole_size_mm = 0.75");
    fs.writeFileSync(externalPath, external);
    const [refusal] = await Promise.all([
      p.waitForResponse((r) => r.request().method() === "PUT" && new URL(r.url()).pathname.endsWith("/" + conflictStudy),
        { timeout: 30000 }),
      click(p, "save"),
    ]);
    assert.equal(refusal.status(), 412, "the server must reject the old study version");
    assert.ok(await refusal.request().headerValue("if-match"), "the save must be conditional");
    await t.until(p, (s) => /save as/i.test(s.fea?.status) && /could not save|conflict|changed|stale/i.test(s.fea.status),
      "the inspector reports a persistence conflict and a recovery action", 30000);
    await p.evaluate(() => window.forgecad.settled());
    const conflicted = await meshState(p, fine, 0.5, "refused save preserved the local draft mesh");
    assert.equal(conflicted.fea.dirty, true, "a refused save must keep the draft dirty");
    assert.equal(text(externalPath), external, "the competing writer's bytes must survive");

    // Use the canvas menu and project picker without refreshing the page or its in-memory filesystem.
    await p.evaluate(async () => {
      window.forgecad.fc.app_audit(true);
      await window.forgecad.pixels();
    });
    const clickMenu = async (name) => {
      const state = await t.until(p, (s) => s.audit?.places.some(([key]) => key === name),
        `menu control ${name} available`, 30000);
      const [, [x, y, w, h]] = state.audit.places.find(([key]) => key === name);
      await p.mouse.click(x + w / 2, y + h / 2);
    };
    const recovered = "recovered_study.fg";
    await clickMenu("file");
    const [prompt] = await Promise.all([
      p.waitForEvent("dialog", { timeout: 30000 }).then(async (dialog) => {
        await dialog.accept(recovered);
        return dialog.message();
      }),
      clickMenu("file-menu:Save As…"),
    ]);
    assert.match(prompt, /save as/i);
    await t.until(p, (s) => s.fea?.path === `/project/${recovered}` && !s.fea.dirty && !s.fea.saving,
      "Save As persisted the draft in the new study", 60000);
    await p.evaluate(() => window.forgecad.settled());
    assert.equal(text(path.join(dir, recovered)), baseline.replace("hole_size_mm = 1", "hole_size_mm = 0.5"));
    assert.equal(text(externalPath), external);
    const otherMesh = inspect(externalPath);
    await clickMenu("file");
    await clickMenu("file-menu:Open…");
    await p.locator("#forge-open-list").getByRole("button", { name: conflictStudy, exact: true }).click();
    await t.until(p, (s) => s.fea?.path === `/project/${conflictStudy}`, "original study reopened", 30000);
    const reopened = await meshState(p, otherMesh, 0.75, "original study reopened with the competing writer's mesh");
    assert.equal(reopened.fea.dirty, false);
    t.check(p);
    await p.close();

    // The strict native gate rejects this mesh; the editor retains it so its failing cell can be inspected.
    const quality = spawnSync(t.bins.forgecad, ["fea", path.join(dir, qualityStudy), "--inspect"], { encoding: "utf8" });
    assert.equal(quality.status, 1, quality.stderr);
    assert.match(quality.stderr, /minimum quality/i);
    p = await open(qualityStudy);
    const below = await meshState(p, fine, 0.5, "below-threshold mesh remains inspectable");
    assert.match(below.fea.quality_issue, /below the study minimum/);
    await click(p, "worst");
    await t.until(p, (s) => s.fea.selected_element === fine.worst_element, "selected failing quality cell", 30000);
    // A fine rim meeting coarse far-field cells produces a worse triangle in this fixture.
    // Restore the local spacing, keeping the authored acceptance threshold in force.
    await click(p, "size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("1");
    await click(p, "apply");
    const repaired = await meshState(p, coarse, 1, "corrected sizing clears the quality failure");
    assert.equal(repaired.fea.quality_issue, null);
    await click(p, "save");
    await t.until(p, (s) => s.fea?.status.startsWith("Saved "), "repaired study saved", 30000);
    await p.evaluate(() => window.forgecad.settled());
    assert.match(text(path.join(dir, qualityStudy)), /^min_quality = 0\.18$/m);
    assert.deepEqual(inspect(path.join(dir, qualityStudy)), coarse);
    t.check(p);
    await p.close();

    editPart(dir, { op: "SetParam", param: "bore_x", value: { value: 39, dim: "Length" } });
    const moved = inspect(study);
    assert.notDeepEqual(moved, fine, "revised fixture must be distinguishable from the old mesh");
    p = await open();
    const revised = await meshState(p, moved, 0.5, "same authored cut remeshed at its new CAD location");
    assert.ok(Math.abs(boreX(revised.fea) - 39) < 1e-8, "named bore did not follow its CAD coordinate");
    await click(p, "worst");
    await t.until(p, (s) => s.fea.selected_element === moved.worst_element, "picked the revised worst element", 30000);
    t.check(p);
    await p.close();

    // Keep the geometry, change only the cut identity. The old name must refuse in both entry points.
    editPart(dir, { op: "Rename", from: "clearance", to: "other_hole" });
    const refused = spawnSync(t.bins.forgecad, ["fea", study, "--inspect"], { encoding: "utf8" });
    assert.equal(refused.status, 1, refused.stderr);
    assert.match(refused.stderr, /clearance/i);
    p = await open();
    await t.until(p, (s) => !s.fea.pending && /clearance/i.test(s.fea.status)
      && !s.fea.nodes && !s.fea.elements && !s.fea.selected_element,
      "broken CAD binding refused without a stale mesh or selection", 60000);
    assert.equal(text(study), saved, "a broken source binding must preserve the saved study");
    t.check(p);
    await p.close();

    // Edit a real member of a joined model. Its outer seam must still match the frame exactly.
    const insert = path.join(assembly, "insert_study.fg");
    const initialInsert = inspect(path.join(dir, insert));
    const sourceInsert = text(path.join(oracle, insert)).replace("hole_size_mm = 0.4", "hole_size_mm = 0.1");
    fs.writeFileSync(path.join(oracle, insert), sourceInsert);
    const fineInsert = inspect(path.join(oracle, insert));
    assert.ok(fineInsert.elements > initialInsert.elements);
    p = await open(insert);
    await meshState(p, initialInsert, 0.4, "joined model's insert opened");
    await click(p, "size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("0.1");
    await click(p, "apply");
    await meshState(p, fineInsert, 0.1, "insert bore remeshed");
    await click(p, "save");
    await t.until(p, (s) => s.fea?.status.startsWith("Saved "), "refined insert saved", 30000);
    await p.evaluate(() => window.forgecad.settled());
    const assembled = (folder) => {
      const deck = path.join(folder, "joined.inp");
      execFileSync(t.bins.forgecad, ["fea", path.join(folder, assembly, "study.fg"), "--assembly-case-deck", "pull", deck]);
      execFileSync(t.bins.forgecad, ["fea", deck, "--check-deck"]);
      return fs.readFileSync(deck);
    };
    const joined = assembled(dir);
    assert.deepEqual(joined, assembled(oracle));
    if (process.env.FEA_ASSEMBLY_DECK) fs.writeFileSync(process.env.FEA_ASSEMBLY_DECK, joined);
    t.check(p);
    console.log("ok - browser shell picking, sizing, undo/redo, persistence and CAD revisions agree with the CLI");
  } finally {
    await b?.close();
    server?.proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
    fs.rmSync(oracle, { recursive: true, force: true });
  }
})().catch((error) => {
  console.error(error.stack ?? error);
  process.exitCode = 1;
});

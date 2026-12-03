// Exercise a pressure-loaded CAD bracket through the workbench's visible browser controls.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const t = require("./lib.cjs");
const read = file => fs.readFileSync(file, "utf8");
const cli = (...args) => execFileSync(t.bins.forgecad, ["fea", ...args], { encoding: "utf8" });
const signature = file => cli(file, "--mesh-signature").trim();
const liveSignature = p => p.evaluate(() => window.forgecad.meshSignature());
const place = (s, name) => s.places.find(p => p.name === `fea:${name}`)?.rect;
const wait = (p, label, predicate) => t.until(p, s => ["solid", "solid_assembly"].includes(s.fea?.kind) && predicate(s.fea, s), label, 60000);
async function click(p, key) {
  const found = await wait(p, `${key} visible`, (_, s) => place(s, key)?.[2] > 0);
  const [x, y, w, h] = place(found, key);
  await p.mouse.click(x + w / 2, y + h / 2);
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("solid-bracket");
  const oracle = t.tmpdir("solid-oracle");
  const study = path.join(dir, "study.fg");
  const part = path.join(dir, "bracket.fg");
  const control = path.join(oracle, "study.fg");
  const cad = read(path.join(t.repo, "examples/machined/bracket.fg"));
  const source = read(path.join(t.repo, "examples/structural/bracket_pressure_study.fg"))
    .replace("../machined/bracket.fg", "bracket.fg");
  let browser, server;
  try {
    fs.writeFileSync(study, source);
    fs.writeFileSync(part, cad);
    const fixtures = path.join(t.repo, "examples/structural/solid_assembly");
    fs.writeFileSync(path.join(dir, "analysis.fg"), read(path.join(fixtures, "analysis.fg")).replace("../../machined/bracket_fea.fg", "member.fg"));
    fs.writeFileSync(path.join(dir, "brackets.fg"), read(path.join(fixtures, "brackets.fg")).replaceAll("../../machined/bracket.fg", "bracket.fg"));
    fs.writeFileSync(path.join(dir, "member.fg"), source);
    const named = source.split("\n").filter(line => !line.startsWith("loaded =") && !line.startsWith("pressure_mpa =")).join("\n")
      + '\nsolid_cases = {bearing: {loaded: "bore_h.wall", pressure_mpa: 10}, pull: {loaded: "plate.side(plan.outline[1])", force_n: (1000,0,0)}}\nactive_case = "bearing"\n';
    fs.writeFileSync(path.join(dir, "cases.fg"), named);
    fs.writeFileSync(path.join(dir, "strict.fg"), source + "\nmin_quality = 1\n");
    fs.writeFileSync(path.join(oracle, "bracket.fg"), cad);
    fs.writeFileSync(control, source.replace("local_mm = 2", "local_mm = 2.5"));
    const before = signature(study), resized = signature(control);
    assert.notEqual(before, resized);
    server = await t.serve(dir, app);
    browser = await t.browser();
    const open = async (file = "study.fg", kind = "solid") => {
      const p = await t.page(browser, `${server.url}?open=${file}&offscreen=1280x800`);
      await t.until(p, s => s.ready, "workbench ready", 60000);
      await p.evaluate(() => window.forgecad.loaded);
      await wait(p, "solid study opened", f => f.kind === kind && (kind === "solid_assembly" || f.path === `/project/${file}`) && !f.pending);
      return p;
    };
    let p = await open();
    const base = (await wait(p, "pressure bracket ready", f => f.elements > 0 && !f.quality_issue)).fea;
    assert.equal(await liveSignature(p), before);
    assert.ok(base.exterior_faces > 0);
    await click(p, "local-size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("2.5");
    await click(p, "apply-local");
    await wait(p, "bore remeshed", f => !f.pending && f.dirty && f.local_mm === 2.5);
    assert.equal(await liveSignature(p), resized);
    await click(p, "undo");
    await wait(p, "original bore restored", f => !f.pending && f.local_mm === 2 && f.elements === base.elements);

    await click(p, "worst");
    await wait(p, "worst Tet10 selected", f => f.selected_element === base.worst_element);
    await click(p, "isolate");
    await wait(p, "selected volume isolated", f => f.isolated_element === base.worst_element && f.rasterized);
    await click(p, "nodes");
    await p.evaluate(async () => { await window.forgecad.pixels(); });
    await wait(p, "isolated faces drawn", f => f.rasterized && f.isolated_element === base.worst_element);
    // The isolated tetrahedron is fitted to this viewport. Pick its projected center.
    await click(p, "mesh");
    await wait(p, "isolated element node picked", f => f.selected_element === base.worst_element && f.selected_node > 0);
    await click(p, "isolate");
    await p.evaluate(async () => { await window.forgecad.pixels(); });
    await wait(p, "complete volume visible", f => !f.isolated_element && f.rasterized);
    await click(p, "elements");
    await click(p, "sample");
    const selected = (await wait(p, "surface picked its owning Tet10", f => f.selected_element > 0 && f.selected_element !== base.worst_element)).fea.selected_element;
    if (process.env.FEA_SOLID_SCREENSHOT) {
      const screenshot = await p.evaluate(async () => {
        const {width, height, rgba} = await window.forgecad.pixels();
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);
        return canvas.toDataURL("image/png").split(",")[1];
      });
      fs.writeFileSync(process.env.FEA_SOLID_SCREENSHOT, Buffer.from(screenshot, "base64"));
    }
    fs.writeFileSync(control, source);
    const revised = cli(control, "--split-tet", String(selected));
    fs.writeFileSync(control, revised);
    const expected = signature(control);
    await click(p, "split");
    await wait(p, "selected cell split", f => !f.pending && f.dirty && f.elements === base.elements + 3
      && f.nodes === base.nodes + 5 && f.exterior_faces === base.exterior_faces);
    assert.equal(await liveSignature(p), expected);
    assert.equal(read(study), source);
    await click(p, "undo");
    await wait(p, "split undone", f => !f.pending && f.elements === base.elements);
    assert.equal(await liveSignature(p), before);
    await click(p, "redo");
    await wait(p, "same split replayed", f => !f.pending && f.elements === base.elements + 3);
    assert.equal(await liveSignature(p), expected);
    await click(p, "save");
    await wait(p, "edited study saved", f => !f.dirty && f.status.startsWith("Saved "));
    await p.evaluate(() => window.forgecad.settled());
    const saved = read(study);
    assert.equal(saved.trimEnd(), revised.trimEnd());
    assert.equal(signature(study), expected);
    t.check(p);
    await p.close();

    fs.writeFileSync(part, cad.replace("shared t = 14", "shared t = 16"));
    p = await open();
    // the split is an anchored mesh control: on the thicker part it reattaches or says why not,
    // the study still meshes, and the browser shows what native forgecad makes of the same text
    const followed = await wait(p, "the split follows the revised CAD", f => !f.pending && !f.error && f.elements > 0
      && f.controls?.length === 1 && f.controls[0].kind === "split" && f.controls[0].detail && !f.selected_element);
    assert.equal(await liveSignature(p), signature(study));
    assert.ok(followed.fea.controls[0].detail.length > 0);
    assert.equal(read(study), saved);
    t.check(p);
    await p.close();

    fs.writeFileSync(part, cad);
    p = await open("strict.fg");
    const draft = (await wait(p, "quality failure keeps mesh inspectable", f => f.quality_issue && f.elements === base.elements)).fea;
    await click(p, "worst");
    await wait(p, "worst cell selected in rejected mesh", f => f.selected_element === draft.worst_element);
    t.check(p);
    await p.close();

    p = await open("cases.fg");
    assert.equal(await liveSignature(p), signature(path.join(dir, "cases.fg")));
    await click(p, "case:pull");
    await wait(p, "pull case rebound", f => f.active_case === "pull" && !f.pending && f.dirty);
    fs.writeFileSync(control, named.replace('active_case = "bearing"', 'active_case = "pull"'));
    assert.equal(await liveSignature(p), signature(control));
    t.check(p);
    await p.close();

    p = await open("analysis.fg", "solid_assembly");
    await wait(p, "two posed brackets rendered", f => f.rasterized && f.occurrences === 2 && f.definitions === 1);
    assert.equal(await liveSignature(p), signature(path.join(dir, "analysis.fg")));
    await click(p, "sample");
    await wait(p, "placed bracket cell picked", f => ["left", "right"].includes(f.selected_occurrence) && f.selected_element > 0);
    await click(p, "open-study");
    await wait(p, "picked bracket study opened", f => f.kind === "solid" && f.path === "/project/member.fg" && f.elements === base.elements);
    t.check(p);
    console.log(`ok - browser bracket sizing, isolation, Tet10 ${selected} split, undo/redo, persistence, a CAD change followed, quality, named cases and posed assembly picking`);
  } finally {
    await browser?.close();
    server?.proc.kill();
    for (const folder of [dir, oracle]) fs.rmSync(folder, { recursive: true, force: true });
  }
})().catch(error => { console.error(error.stack ?? error); process.exitCode = 1; });

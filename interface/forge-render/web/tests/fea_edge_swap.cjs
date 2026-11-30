// Pick an S3 diagonal in the actual editor and compare the saved case to its native solver deck.
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");
const fg = (...args) => execFileSync(t.bins.forgecad, ["fea", ...args], { encoding: "utf8" });
const signature = study => fg(study, "--mesh-signature").trim();
const sorted = ids => [...ids].sort((a, b) => a - b);
const key = (a, b) => sorted([a, b]).join(",");

function parseDeck(bytes) {
  const nodes = new Map(),
    cells = new Map(),
    incidences = new Map(),
    physical = [],
    analysis = [];
  let card = "";
  for (const line of bytes.split("\n")) {
    if (line.startsWith("*")) card = line.split(",")[0];
    if (card !== "*ELEMENT" || line.startsWith("*")) physical.push(line);
    if ((card !== "*ELEMENT" && card !== "*NODE") || line.startsWith("*")) analysis.push(line);
    if (line.startsWith("*") || !line.trim()) continue;
    const [id, ...row] = line.split(",").map(Number);
    if (card === "*NODE") nodes.set(id, row);
    if (card !== "*ELEMENT") continue;
    assert.equal(row.length, 3);
    cells.set(id, row);
    for (let i = 0; i < 3; i++) {
      const [a, b, c] = [row[i], row[(i + 1) % 3], row[(i + 2) % 3]];
      const k = key(a, b);
      if (!incidences.has(k)) incidences.set(k, []);
      incidences.get(k).push({id, slot: i + 1, a, b, c});
    }
  }
  const boundary = [...incidences].filter(([, s]) => s.length === 1).map(([k]) => k).sort();
  return {nodes, cells, incidences, physical, boundary, analysis};
}

// Work only from the native solver deck. Choose a convex two-triangle patch with a short
// alternative diagonal and two well-shaped alternatives, plus an independent single-sided edge.
function choose(mesh) {
  const point = id => mesh.nodes.get(id);
  const length = (a, b) => Math.hypot(...point(a).map((x, i) => x - point(b)[i]));
  const cross = (a, b, c) => {
    const [p, q, r] = [a, b, c].map(point);
    return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
  };
  const quality = (a, b, c) => 2 * Math.sqrt(3) * Math.abs(cross(a, b, c)) / (length(a, b) ** 2 + length(b, c) ** 2 + length(c, a) ** 2);
  let border, best;
  for (const edges of mesh.incidences.values()) {
    const [e, f] = edges;
    assert.ok(edges.length === 1 || edges.length === 2);
    if (!f) {
      if (!border || Math.abs(cross(e.a, e.b, e.c)) > Math.abs(cross(border.a, border.b, border.c))) border = e;
      continue;
    }
    if (cross(e.c, f.c, e.a) * cross(e.c, f.c, e.b) >= 0 || length(e.c, f.c) > 6) continue;
    const q = Math.min(quality(e.c, f.c, e.a), quality(e.c, f.c, e.b));
    if (q > 0.25 && (!best || q > best.q)) best = {
      e,
      f,
      q
    };
  }
  assert.ok(border && best, "fixture needs a boundary and an eligible convex diagonal");
  return {
    border,
    ...best
  };
}
function checkSwapped(before, after, e, f) {
  assert.deepEqual(after.physical, before.physical, "every node, named rim, material, support and CLOAD card is identical");
  assert.deepEqual(after.boundary, before.boundary, "orphan or extra boundary edge");
  assert.deepEqual([...after.cells.keys()], [...before.cells.keys()]);
  const changed = [...before.cells].filter(([id, row]) => row.join() !== after.cells.get(id).join()).map(([id]) => id);
  assert.deepEqual(sorted(changed), sorted([e.id, f.id]));
  assert.ok(!after.incidences.has(key(e.a, e.b)));
  assert.deepEqual(sorted(after.incidences.get(key(e.c, f.c)).map(x => x.id)), sorted(changed));
  const triangles = changed.map(id => sorted(after.cells.get(id)).join()).sort();
  assert.deepEqual(triangles, [sorted([e.a, e.c, f.c]).join(), sorted([e.b, e.c, f.c]).join()].sort());
  for (const id of changed) {
    const sign = mesh => {
      const [a, b, c] = mesh.cells.get(id).map(n => mesh.nodes.get(n));
      return Math.sign((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]));
    };
    assert.ok(sign(before) !== 0 && sign(before) === sign(after), "orientation changed");
  }
}

function checkSplit(before, after, e, f) {
  const mid = before.nodes.size + 1;
  assert.equal(after.nodes.size, mid);
  const endpoints = [e.a, e.b].map(n => before.nodes.get(n));
  const middle = after.nodes.get(mid);
  // Both the deck and the idealizer may round the last bit of a translated midpoint.
  middle.forEach((x, k) => assert.ok(Math.abs(x - (endpoints[0][k]+endpoints[1][k])/2) <= 1e-12));
  for (const [id, point] of before.nodes) assert.deepEqual(after.nodes.get(id), point);
  assert.deepEqual(after.analysis, before.analysis, "rim sets, material, restraints and nodal loads must be byte-identical");
  assert.deepEqual(after.boundary, before.boundary);
  assert.ok(!after.incidences.has(key(e.a, e.b)), "old interior edge survives the split");
  for (const end of [e.a, e.b, e.c, f.c]) assert.equal(after.incidences.get(key(mid, end)).length, 2);
  assert.equal(after.cells.size, before.cells.size + 2);
  for (const [id, tri] of before.cells) {
    if (id !== e.id && id !== f.id) assert.deepEqual(after.cells.get(id), tri);
  }
  const patch = [e.id, f.id, before.cells.size+1, before.cells.size+2].map(id => after.cells.get(id));
  const expected = [e, f].flatMap(({a,b,c}) => [[a,mid,c], [mid,b,c]]);
  // Rotating a triangle's first corner preserves winding; reversing its order does not.
  const oriented = (tri) => {
    const i = tri.indexOf(Math.min(...tri));
    return [tri[i],tri[(i+1)%3],tri[(i+2)%3]].join();
  };
  assert.deepEqual(patch.map(oriented).sort(), expected.map(oriented).sort());
}
const place = (s, key) => s.audit?.places.find(([k]) => k === `fea:${key}`)?.[1];
const state = (p, msg, test) => t.until(p, s => s.fea?.path === "/project/study.fg" && test(s), msg, 60000);
const ready = s => s.fea.viewport_ready && !s.fea.pending && !s.fea.error;
async function click(p, key) {
  const s = await state(p, `${key} control`, s => place(s, key)?.[2] > 0);
  const [x, y, w, h] = place(s, key);
  await p.mouse.click(x + w / 2, y + h / 2);
}
async function pick(p, mesh, edge) {
  const s = await state(p, "XY mesh visible", s => ready(s) && s.fea.view === "XY" && place(s, "mesh"));
  const v = s.fea,
    [x, y, w, h] = place(s, "mesh"),
    [rw, rh] = v.raster_size;
  const nodes = mesh.cells.get(edge.id).map(n => mesh.nodes.get(n));
  const [cx, cy] = [0, 1].map(i => nodes.reduce((sum, n) => sum + n[i] / 3, 0));
  const scale = Number(v.pixels_per_mm_exact);
  await p.mouse.click(x + w / 2 + (cx - Number(v.center_exact[0])) * scale * w / rw, y + h / 2 - (cy - Number(v.center_exact[1])) * scale * h / rh);
  await state(p, `independent S3 ${edge.id} picked`, s => s.fea.selected_element === edge.id);
}
async function captureProposal(p, proposal, before, e, file) {
  if (!file) return;
  // Move the displayed patch to the center using the ordinary canvas pan, then zoom in.
  const v = proposal.fea;
  const [x, y, w, h] = place(proposal, "mesh");
  const [rw, rh] = v.raster_size;
  const mid = [0, 1].map(i => (before.nodes.get(e.a)[i] + before.nodes.get(e.b)[i]) / 2);
  const scale = Number(v.pixels_per_mm_exact);
  const dx = (mid[0] - Number(v.center_exact[0])) * scale * w / rw;
  const dy = (Number(v.center_exact[1]) - mid[1]) * scale * h / rh;
  await p.mouse.move(x+w/2+dx, y+h/2+dy);
  await p.mouse.down();
  await p.evaluate(async () => { await window.forgecad.pixels(); });
  await p.mouse.move(x+w/2, y+h/2, {steps: 9});
  await p.evaluate(async () => { await window.forgecad.pixels(); });
  await p.mouse.up();
  await state(p, "patch centered", s => ready(s) && Math.abs(Number(s.fea.center_exact[1])-mid[1]) < 1);
  for (let n = 1; n <= 2; n++) {
    await click(p, "in");
    await state(p, "enlarged mesh", s => ready(s) && Number(s.fea.pixels_per_mm_exact) > scale * 1.5**n);
  }
  await p.mouse.move(x+15, y+15);
  const png = await p.evaluate(async () => {
    const frame = await window.forgecad.pixels();
    const canvas = document.createElement("canvas");
    canvas.width = frame.width;
    canvas.height = frame.height;
    canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(frame.rgba), frame.width, frame.height), 0, 0);
    return canvas.toDataURL("image/png").split(",")[1];
  });
  fs.writeFileSync(file, Buffer.from(png, "base64"));
}
async function exercise() {
  const dir = t.tmpdir("fea-edge"),
    output = path.join(dir, "pull.inp"),
    study = path.join(dir, "study.fg"),
    cad = path.join(dir, "shell_plate.fg");
  const examples = path.join(t.repo, "examples/structural");
  const source = fs.readFileSync(path.join(examples, "shell_plate_study.fg"), "utf8") + 'static_cases = {pull: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (100, 0, 0)}]}}\n';
  const part = fs.readFileSync(path.join(examples, "shell_plate.fg"), "utf8");
  const deck = () => {
    fg(study, "--case-deck", "pull", output);
    fg(output, "--check-deck");
    return fs.readFileSync(output, "utf8");
  };
  let b, server;
  try {
    fs.writeFileSync(study, source);
    fs.writeFileSync(cad, part);
    const original = deck();
    const before = parseDeck(original);
    const baseSig = signature(study);
    const {border, e, f} = choose(before);
    server = await t.serve(dir, path.resolve(process.argv[2] ?? "web/out"));
    b = await t.browser();
    const p = await t.page(b, `${server.url}?open=study.fg&offscreen=1280x800&threads=0`);
    await t.until(p, s => s.ready, "application ready", 60000);
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    await state(p, "initial mesh", ready);
    const liveSig = () => p.evaluate(() => window.forgecad.meshSignature());
    async function save() {
      await click(p, "save");
      await state(p, "saved recipe", s => !s.fea.dirty && !s.fea.saving);
      await p.evaluate(() => window.forgecad.settled());
    }
    async function changeWidth(width) {
      fs.writeFileSync(cad, part.replace("shared width = 60", `shared width = ${width}`));
      await p.evaluate(() => window.forgecad.mirror.reload("shell_plate.fg"));
    }
    // A CAD change no longer refuses the study: the edit, recorded as an anchored mesh control,
    // reattaches or says why not, and the browser and native agree on the revised part.
    async function followCad(kind, lastDeck) {
      const was = (await state(p, "current revision", ready)).fea.revision;
      await changeWidth(64);
      const s = await state(p, `revised CAD remeshes and reports the ${kind}`, s => ready(s) && s.fea.revision > was
        && s.fea.controls?.length === 1 && s.fea.controls[0].kind === kind && s.fea.controls[0].detail);
      assert.equal(await liveSig(), signature(study));
      assert.notEqual(deck(), lastDeck);
      return s.fea.controls[0];
    }
    assert.equal(await liveSig(), baseSig);
    await click(p, "xy");
    await pick(p, before, border);
    await click(p, "edit-edge");
    await click(p, `edge-${border.slot}`);
    await state(p, "rim edge reports refusal", s => /protected CAD rim/i.test(s.fea.edge_rejection) && !place(s, "swap") && !s.fea.dirty);
    await click(p, "split-mode");
    await state(p, "split rejects the same protected rim", s => /protected CAD rim/i.test(s.fea.edge_rejection) && !place(s, "split") && !s.fea.dirty);
    await pick(p, before, e);
    await click(p, `edge-${e.slot}`);
    const proposalSplit = await state(p, "midpoint proposal on the selected edge", s => s.fea.split_node === before.nodes.size+1 && place(s, "split"));
    assert.equal(proposalSplit.fea.replacement_edge, null);
    await captureProposal(p, proposalSplit, before, e, process.env.FEA_SPLIT_SCREENSHOT);
    await click(p, "split");
    const splitDrawn = await state(p, "two cells become four", s => ready(s) && s.fea.dirty && !s.fea.selected_element && s.fea.nodes === before.nodes.size+1 && s.fea.elements === before.cells.size+2);
    assert.ok(proposalSplit.fea.shell_jobs_started > 0, "the first mesh came from a full shell preparation");
    assert.equal(splitDrawn.fea.shell_jobs_started, proposalSplit.fea.shell_jobs_started);
    assert.equal(splitDrawn.fea.revision, proposalSplit.fea.revision + 1);
    assert.equal(fs.readFileSync(study, "utf8"), source);
    const splitSignature = await liveSig();
    assert.notEqual(splitSignature, baseSig);
    await save();
    const splitSource = fs.readFileSync(study, "utf8"), splitDeck = deck();
    assert.equal(signature(study), splitSignature);
    checkSplit(before, parseDeck(splitDeck), e, f);
    await click(p, "undo");
    const undoDrawn = await state(p, "undo restores unsplit cells", s => ready(s) && s.fea.can_redo && s.fea.nodes === before.nodes.size);
    assert.equal(undoDrawn.fea.shell_jobs_started, splitDrawn.fea.shell_jobs_started + 1);
    assert.equal(await liveSig(), baseSig);
    await save();
    assert.equal(fs.readFileSync(study, "utf8"), source);
    assert.equal(deck(), original);
    await click(p, "redo");
    await state(p, "redo regenerates midpoint", s => ready(s) && s.fea.nodes === before.nodes.size+1);
    assert.equal(await liveSig(), splitSignature);
    await save();
    assert.equal(fs.readFileSync(study, "utf8"), splitSource);
    assert.equal(deck(), splitDeck);
    await followCad("split", splitDeck);
    await changeWidth(60);
    await state(p, "restoring the exact CAD recovers the saved split", s => ready(s) && s.fea.nodes === before.nodes.size+1);
    assert.equal(await liveSig(), splitSignature);
    await click(p, "undo");
    await state(p, "return to unsplit geometry for diagonal edit", s => ready(s) && s.fea.nodes === before.nodes.size);
    await save();
    assert.equal(deck(), original);
    await click(p, "xy");
    await pick(p, before, e);
    await click(p, `edge-${e.slot}`);
    await click(p, "swap-mode");
    const proposal = await state(p, "interior pair accepted", s => s.fea.replacement_edge && place(s, "swap"));
    assert.deepEqual(sorted(proposal.fea.replacement_edge), sorted([e.c, f.c]));
    await captureProposal(p, proposal, before, e, process.env.FEA_EDGE_SCREENSHOT);
    await click(p, "swap");
    const swapDrawn = await state(p, "edited diagonal drawn", s => ready(s) && s.fea.dirty && !s.fea.selected_element);
    assert.equal(swapDrawn.fea.shell_jobs_started, proposal.fea.shell_jobs_started);
    assert.equal(swapDrawn.fea.revision, proposal.fea.revision + 1);
    const swapped = await liveSig();
    assert.notEqual(swapped, baseSig);
    assert.equal(fs.readFileSync(study, "utf8"), source);
    await save();
    assert.equal(signature(study), swapped);
    const edited = fs.readFileSync(study, "utf8"),
      editedDeck = deck();
    checkSwapped(before, parseDeck(editedDeck), e, f);
    await click(p, "undo");
    await state(p, "original mesh restored", s => ready(s) && s.fea.dirty && s.fea.can_redo);
    assert.equal(await liveSig(), baseSig);
    await save();
    assert.equal(fs.readFileSync(study, "utf8"), source);
    assert.equal(deck(), original);
    await click(p, "redo");
    await state(p, "diagonal replayed", s => ready(s) && s.fea.dirty);
    assert.equal(await liveSig(), swapped);
    await save();
    assert.equal(fs.readFileSync(study, "utf8"), edited);
    assert.equal(deck(), editedDeck);
    await followCad("swap", editedDeck);
    await click(p, "undo");
    await state(p, "undo on updated CAD recovers", s => ready(s) && s.fea.dirty);
    await save();
    assert.equal(fs.readFileSync(study, "utf8"), source);
    assert.equal(await liveSig(), signature(study));
    assert.notEqual(await liveSig(), baseSig);
    t.check(p);
    console.log(`ok - S3 ${e.id}/${f.id} split around midpoint N${before.nodes.size+1}, then independently swapped; saved deck connectivity, loads, rims, undo, redo and a CAD change followed`);
  } finally {
    await b?.close();
    server?.proc.kill();
    fs.rmSync(dir, {
      recursive: true,
      force: true
    });
  }
}

module.exports = {parseDeck, click, pick, state, place, ready};
if (require.main === module) exercise().catch(e => {
  console.error(e);
  process.exitCode = 1;
});

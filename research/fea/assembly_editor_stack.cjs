// node research/fea/assembly_editor_stack.cjs WEB_OUT [OCCURRENCES]
// Identical pierced sheets covering the same pixels in XY, separated along Z.
// Check frontmost-cell picking and an open through-hole at the shared footprint.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("../../interface/forge-render/web/tests/lib.cjs");

function writeStack(dir, count) {
  const fixture = path.join(t.repo, "examples/structural");
  for (const file of ["shell_plate.fg", "shell_plate_study.fg"]) {
    fs.copyFileSync(path.join(fixture, file), path.join(dir, file));
  }
  fs.writeFileSync(path.join(dir, "analysis.fg"), 'structural\nassembly = "stack.fg"\nshell_studies = {plate: "shell_plate_study.fg"}\n');
  const groups = [];
  const name = (prefix, n) => prefix + String(n).padStart(4, "0");
  let top;
  for (let first = 0; first < count; first += 250) {
    const size = Math.min(250, count - first);
    const definition = "layer_group_" + size + ".fg";
    const file = path.join(dir, definition);
    if (!fs.existsSync(file)) {
      const leaves = Array.from({ length: size }, (_, i) =>
        name("p", i) + ' = part("shell_plate.fg", ground: true, at: (0,0,' + (2 * i) + 'mm))');
      fs.writeFileSync(file, "assembly\n" + leaves.join("\n") + "\n");
    }
    const group = name("g", groups.length);
    groups.push(group + ' = subassembly("' + definition + '", ground: true, at: pose(at: (0,0,' + (2 * first) + 'mm)))');
    top = group + "." + name("p", size - 1);
  }
  fs.writeFileSync(path.join(dir, "stack.fg"), "assembly\n" + groups.join("\n") + "\n");
  return top;
}

function rect(state, name) {
  return state.audit?.places.find(([key]) => key === "fea:" + name)?.[1];
}

async function click(p, state, name) {
  const [x, y, w, h] = rect(state, name);
  await p.mouse.click(x + w / 2, y + h / 2);
}

(async () => {
  const out = path.resolve(process.argv[2]);
  const count = Number(process.argv[3] ?? 50000);
  assert.ok(Number.isSafeInteger(count) && count >= 2);
  const dir = t.tmpdir("fea-stacked");
  let b, server;
  try {
    const top = writeStack(dir, count);
    const native = execFileSync(t.bins.forgecad, ["fea", path.join(dir, "analysis.fg"), "--mesh-signature"], { encoding: "utf8" }).trim();
    server = await t.serve(dir, out);
    b = await t.browser();
    const start = performance.now();
    const p = await t.page(b, server.url + "?open=analysis.fg&offscreen=1280x800");
    await t.until(p, (s) => s.ready, "app ready", 600000);
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    let s = await t.until(p, (s) => s.fea?.occurrences === count && !s.fea.pending && rect(s, "xy"), "all assigned occurrences", 600000);
    const xy = performance.now();
    await click(p, s, "xy");
    s = await t.until(p, (s) => s.fea?.view?.toUpperCase() === "XY" && s.fea.viewport_ready && rect(s, "sample"), "stack visible in XY", 600000);
    const ready = performance.now();
    assert.equal(await p.evaluate(() => window.forgecad.meshSignature()), native);
    assert.equal(s.fea.remeshed, 1);
    assert.equal(s.fea.stack_culled, count - 1);
    assert.equal(s.fea.candidate_occurrences, 1);
    assert.equal(s.fea.visited_occurrences, 1);
    assert.equal(s.fea.processed_occurrences, count);
    assert.equal(s.fea.sample_occurrence, top);
    const id = s.fea.sample_element;
    await click(p, s, "sample");
    s = await t.until(p, (s) => s.fea?.selected_occurrence === top && s.fea.selected_element === id, "pick highest physical layer");
    const [left, up, width, height] = rect(s, "mesh");
    const f = s.fea;
    const [rw, rh] = f.raster_size;
    const [cx, cy] = f.center_exact.map(Number);
    const scale = Number(f.pixels_per_mm_exact);
    // Every definition has its bore at (30,16) with radius 4 mm.
    await p.mouse.click(left + width/2 + (30-cx)*scale*width/rw,
      up + height/2 - (16-cy)*scale*height/rh);
    await t.until(p, (s) => s.fea?.viewport_ready && s.fea.revision === f.revision
      && s.fea.view === "XY" && !s.fea.selected_occurrence && !s.fea.selected_element,
    "ray through every bore stays empty", 30000);
    console.log(JSON.stringify({ count, top, element: id, prepared_ms: Math.round(xy-start),
      xy_to_ready_ms: Math.round(ready-xy), index_frames: f.index_frames, raster_frames: f.raster_frames,
      stack_culled: f.stack_culled, candidate_occurrences: f.candidate_occurrences,
      visited_occurrences: f.visited_occurrences, processed_occurrences: f.processed_occurrences,
      rasterized_elements: f.rasterized_elements, signature: native }));
    t.check(p);
  } finally {
    await b?.close();
    server?.proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
})().catch((e) => { console.error(e.stack ?? e); process.exitCode = 1; });

// node web/tests/fea_assembly.cjs OUT. FEA_ASSEMBLY_SCALE=<even occurrence count>
// adds a retained-scene timing run using the same generator as native assembly benchmarks.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { performance } = require("node:perf_hooks");
const t = require("./lib.cjs");

const read = (p) => fs.readFileSync(p, "utf8");
const fixtures = path.join(t.repo, "interface/forge-fea-lang/tests/fixtures/assembly_revision");
const examples = path.join(t.repo, "examples/structural");
const cli = (...args) => execFileSync(t.bins.forgecad, ["fea", ...args], { encoding: "utf8" }).trim();

function setup(dir) {
  for (const name of ["analysis.fg", "kit.fg", "scene.fg"]) fs.copyFileSync(path.join(fixtures, name), path.join(dir, name));
  const plate = read(path.join(examples, "shell_plate.fg"));
  for (const label of ["front", "back"]) {
    fs.writeFileSync(path.join(dir, label + ".fg"), plate);
    fs.writeFileSync(path.join(dir, label + "_study.fg"), read(path.join(examples, "shell_plate_study.fg"))
      .replace("shell_plate.fg", label + ".fg").replace("min_quality = 0.18", "min_quality = 0.10"));
  }
}

async function ready(p, rebuilds, hits, occurrences, ms = 120000) {
  let lastReport = performance.now();
  return t.until(p, (s) => {
    const f = s.fea;
    if (f?.path !== "/project/analysis.fg" || f.pending) return false;
    if (occurrences > 1000 && performance.now() - lastReport > 15000) {
      console.log("waiting for assembly", JSON.stringify({ status: f.status, indexed: f.indexed_occurrences,
        phase: f.viewport_phase, index_frames: f.index_frames, draw_frames: f.raster_frames,
        processed: f.processed_occurrences, projected: f.rasterized_elements, issues: f.quality_issues,
        remeshed: f.remeshed, reused: f.reused }));
      lastReport = performance.now();
    }
    if (f.error) throw new Error(f.error);
    return f.viewport_ready && f.remeshed === rebuilds && f.reused === hits && f.occurrences === occurrences;
  }, `assembly with ${rebuilds} rebuilt and ${hits} reused definitions`, ms);
}

async function parity(p, dir) {
  const native = cli(path.join(dir, "analysis.fg"), "--mesh-signature");
  assert.ok(native);
  assert.equal(await p.evaluate(() => window.forgecad.meshSignature()), native);
  return native;
}

async function clickPlace(p, name) {
  const s = await t.until(p, (s) => s.audit?.places.some(([key]) => key === name), name, 30000);
  const [, [x, y, w, h]] = s.audit.places.find(([key]) => key === name);
  await p.mouse.click(x + w / 2, y + h / 2);
}

async function picker(p) {
  await clickPlace(p, "file");
  await clickPlace(p, "file-menu:Open…");
  await p.locator("#forge-open").waitFor({ state: "visible" });
}

// Use the normal browser file importer to change a project dependency while its structural tab stays open.
async function replaceFile(p, dir, name, source) {
  await picker(p);
  await p.locator("#forge-open-file").setInputFiles({ name, mimeType: "text/plain", buffer: Buffer.from(source) });
  await p.locator("#forge-open").waitFor({ state: "hidden" });
  await p.evaluate(() => window.forgecad.settled());
  assert.equal(read(path.join(dir, name)), source);
  await picker(p);
  await p.locator("#forge-open-list").getByRole("button", { name: "analysis.fg", exact: true }).click();
}

async function open(b, server) {
  const p = await t.page(b, server.url + "?open=analysis.fg&offscreen=1280x800");
  await t.until(p, (s) => s.ready, "app ready", 120000);
  await p.evaluate(() => window.forgecad.loaded);
  await p.evaluate(() => window.forgecad.fc.app_audit(true));
  return p;
}

// A new browser context loads the saved project with an empty placement and mesh cache.
async function compareFresh(b, server, edited, expectedSignature) {
  const fresh = await open(b, server);
  try {
    const state = await ready(fresh, edited.fea.definitions, 0, edited.fea.occurrences);
    assertFullPlacement(state);
    assert.equal(await fresh.evaluate(() => window.forgecad.meshSignature()), expectedSignature);
    assert.deepEqual(state.fea.placements, edited.fea.placements);
    assert.deepEqual(state.fea.definition_list, edited.fea.definition_list);
    t.check(fresh);
  } finally {
    await fresh.close();
  }
}

function assertFullPlacement(state) {
  assert.equal(state.fea.placement_incremental, false);
  assert.equal(state.fea.placement_ground_pose_update, false);
  assert.ok(state.fea.placement_parts_built > 0, "evaluated the changed or newly opened parts");
}

function assertGroundedPlacement(state) {
  assert.equal(state.fea.placement_incremental, true);
  assert.equal(state.fea.placement_ground_pose_update, true);
  assert.equal(state.fea.placement_parts_built, 0);
  assert.equal(state.fea.placement_partitions_solved, 0);
}

// Read the native local S3 connectivity. Choose a large triangle so rounding a pointer to the
// nearest raster pixel leaves the ray comfortably inside its independently predicted cell.
function pickOracle(dir, study = "front_study.fg", acceptPoint = () => true) {
  const deck = path.join(dir, "pointer.inp");
  cli(path.join(dir, study), "--shell-deck", deck);
  const nodes = new Map();
  let section, best;
  for (const line of read(deck).split(/\r?\n/)) {
    if (line.startsWith("*")) {
      section = line.split(",")[0].toUpperCase();
      continue;
    }
    if (!line.trim()) continue;
    const [id, ...values] = line.split(",").map(Number);
    if (section === "*NODE") nodes.set(id, values);
    if (section !== "*ELEMENT") continue;
    const [a, b, c] = values.map((v) => nodes.get(v));
    if (![a, b, c].every(acceptPoint)) continue;
    const cross = Math.abs((b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0]));
    const side = (p, q) => Math.hypot(p[0]-q[0], p[1]-q[1]);
    const clearance = cross / (3 * Math.max(side(a,b), side(b,c), side(c,a)));
    if (!best || best.clearance < clearance) {
      best = { id, clearance, center: a.map((v, i) => (v+b[i]+c[i])/3) };
    }
  }
  assert.ok(best?.clearance > 0);
  return best;
}

async function clickWorldXY(p, s, world, clearance) {
  const v = s.fea;
  const [, [left, top, width, height]] = s.audit.places.find(([key]) => key === "fea:mesh");
  const [rw, rh] = v.raster_size;
  assert.ok(clearance * Number(v.pixels_per_mm_exact) > 1.5, "oracle triangle is sufficiently large to pick");
  const px = left + width / 2 + (world[0] - Number(v.center_exact[0])) * Number(v.pixels_per_mm_exact) * width / rw;
  const py = top + height / 2 - (world[1] - Number(v.center_exact[1])) * Number(v.pixels_per_mm_exact) * height / rh;
  assert.ok(px > left && px < left+width && py > top && py < top+height);
  await p.mouse.click(px, py);
}

async function pickFront(p, cell, flipped) {
  // the view opens on the first occurrence; Fit Assembly shows them all
  await clickPlace(p, "fea:fit");
  await clickPlace(p, "fea:xy");
  const s = await t.until(p, (s) => s.fea?.view?.toUpperCase() === "XY" && s.fea.viewport_ready && s.fea.whole,
    "whole assembly in an XY raster", 30000);
  const [x, y, z] = cell.center;
  // Both plates coincide exactly in XY. kit.front_b sits 10 mm above kit.back_b.
  const world = flipped ? [14+y, 30-85-x, 42+10+z] : [5-y, 10+85+x, 20+10+z];
  await clickWorldXY(p, s, world, cell.clearance);
  const picked = await t.until(p, (s) => s.fea?.selected_occurrence === "kit.front_b"
    && s.fea.selected_element === cell.id, "frontmost occurrence and exact local S3 from native deck", 30000);
  assert.equal(picked.fea.selected_definition, "front");
  world.forEach((coordinate, i) => assert.ok(Math.abs(Number(picked.fea.selected_centroid_exact[i]) - coordinate) < 1e-6));
}

async function exercise(b, app, dir) {
  setup(dir);
  const server = await t.serve(dir, app);
  try {
    const p = await open(b, server);
    const initial = await ready(p, 2, 0, 4);
    assertFullPlacement(initial);
    assert.equal(initial.fea.reference, 1);
    assert.equal(initial.fea.suppressed, 1);
    const initialSignature = await parity(p, dir);
    const cell = pickOracle(dir);
    await pickFront(p, cell, false);
    const scene = read(path.join(dir, "scene.fg")).replace("(5,10,20), x: (0,1,0)", "(14,30,42), x: (0,-1,0)");
    await replaceFile(p, dir, "scene.fg", scene);
    const placed = await ready(p, 0, 2, 4);
    assertGroundedPlacement(placed);
    const poseSignature = await parity(p, dir);
    assert.notEqual(poseSignature, initialSignature, "saved root pose changed the assembly");
    await compareFresh(b, server, placed, poseSignature);
    await clickPlace(p, "fea:fit");
    await pickFront(p, cell, true);
    if (process.env.FEA_ASSEMBLY_SCREENSHOT) {
      const png = await p.evaluate(async () => {
        const frame = await window.forgecad.pixels();
        const canvas = document.createElement("canvas");
        canvas.width = frame.width;
        canvas.height = frame.height;
        canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(frame.rgba), frame.width, frame.height), 0, 0);
        return canvas.toDataURL("image/png").split(",")[1];
      });
      fs.writeFileSync(process.env.FEA_ASSEMBLY_SCREENSHOT, Buffer.from(png, "base64"));
    }
    const moved = read(path.join(dir, "front.fg")).replace("width / 2", "39");
    await replaceFile(p, dir, "front.fg", moved);
    const revised = await ready(p, 1, 1, 4);
    assertFullPlacement(revised);
    const geometrySignature = await parity(p, dir);
    assert.notEqual(geometrySignature, poseSignature, "saved cut change altered the assembly mesh");
    await compareFresh(b, server, revised, geometrySignature);
    await pickFront(p, pickOracle(dir), true);
    await replaceFile(p, dir, "front.fg", moved.replace("clearance =", "different_cut ="));
    await t.until(p, (s) => s.fea?.path === "/project/analysis.fg" && !s.fea.pending
      && /clearance/i.test(s.fea.status) && !s.fea.viewport_ready && !s.fea.selected_occurrence,
      "broken feature refuses without displaying the old assembly", 120000);
    assert.equal(await p.evaluate(() => window.forgecad.meshSignature()), null);
    await replaceFile(p, dir, "front.fg", moved);
    await t.until(p, (s) => s.fea?.path === "/project/analysis.fg" && s.fea.viewport_ready && !s.fea.pending,
      "restored named cut recovered the assembly", 120000);
    await parity(p, dir);

    // Follow the picked occurrence into its real recipe. Saving one local mesh edit
    // must invalidate that definition in the inactive assembly tab and no other one.
    await pickFront(p, pickOracle(dir), true);
    await clickPlace(p, "fea:open-study");
    await t.until(p, (s) => s.fea?.path === "/project/front_study.fg" && s.fea.viewport_ready,
      "picked instance opens the assigned mesh recipe", 60000);
    await clickPlace(p, "fea:size");
    await p.keyboard.press("Control+a");
    await p.keyboard.type("0.5");
    await clickPlace(p, "fea:apply");
    await t.until(p, (s) => s.fea?.hole_size_mm === 0.5 && s.fea.viewport_ready, "edited child mesh", 60000);
    await clickPlace(p, "fea:save");
    await t.until(p, (s) => s.fea?.status?.startsWith("Saved "), "child recipe persisted", 30000);
    await p.evaluate(() => window.forgecad.settled());
    await clickPlace(p, "doc:tab:analysis.fg");
    await ready(p, 1, 1, 4);
    await parity(p, dir);
    await pickFront(p, pickOracle(dir), true);
    t.check(p);
    await p.close();
  } finally { server.proc.kill(); }
}

async function scale(b, app, dir, count) {
  const definitions = Number(process.env.FEA_ASSEMBLY_DEFINITIONS ?? 2);
  assert.ok(Number.isSafeInteger(definitions) && definitions >= 2 && definitions % 2 === 0);
  assert.ok(Number.isSafeInteger(count) && count >= definitions && count % definitions === 0);
  execFileSync("python3", ["-c", "from pathlib import Path; from assembly_mesh_scale import write_model; import sys; write_model(Path(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3]))", dir, String(count), String(definitions)],
    { cwd: path.join(t.repo, "research/fea"), env: { ...process.env, PYTHONDONTWRITEBYTECODE: "1" } });
  const server = await t.serve(dir, app);
  try {
    const begin = performance.now();
    const p = await open(b, server);
    const base = await ready(p, definitions, 0, count, 600000);
    assertFullPlacement(base);
    const initialMs = performance.now() - begin;
    console.log("scale", 'cold', count, definitions, Math.round(initialMs), "ms");
    const wasmBytes = () => p.evaluate(async () => (await window.forgecad.fc.default()).memory.buffer.byteLength);
    const initialMemory = await wasmBytes();
    await parity(p, dir);
    const scene = read(path.join(dir, "assembly.fg")).replace("0mm, 0)", "55mm, 0)");
    const revision = performance.now();
    // Keep the assembly editor active. Reload the externally modified project file through
    // the browser's storage backend, without also opening a separate 50k-part CAD viewport.
    const reload = async (name, source) => {
      fs.writeFileSync(path.join(dir, name), source);
      await p.evaluate((name) => window.forgecad.mirror.reload(name), name);
    };
    await reload("assembly.fg", scene);
    const moved = await ready(p, 0, definitions, count, 600000);
    assertGroundedPlacement(moved);
    const revisionMs = performance.now() - revision;
    console.log("scale", 'pose', count, definitions, Math.round(revisionMs), "ms");
    await parity(p, dir);
    const plate = read(path.join(dir, "plate.fg"));
    assert.ok(plate.includes("shared width = 60"));
    const resized = performance.now();
    await reload("plate.fg", plate.replace("shared width = 60", "shared width = 96"));
    const changed = await ready(p, 1, definitions-1, count, 600000);
    assertFullPlacement(changed);
    const geometryMs = performance.now() - resized;
    console.log("scale", 'width', count, definitions, Math.round(geometryMs), "ms");
    await parity(p, dir);
    // Frame a named occurrence, then verify its actual local element is pickable in the crowded scene.
    const ordinal = Math.min(1, count / definitions - 1);
    const target = "g_0.p[" + ordinal + "]";
    await clickPlace(p, "fea:xy");
    await t.until(p, (s) => s.fea?.view?.toUpperCase() === "XY" && s.fea.indexed_occurrences === count,
      "XY placements available for framing", 600000);
    await clickPlace(p, "fea:occurrence");
    await p.keyboard.press("Control+a");
    await p.keyboard.type(target);
    const framed = performance.now();
    await clickPlace(p, "fea:frame");
    const focused = await t.until(p, (s) => s.fea?.viewport_ready
      && Math.abs(Number(s.fea.center_exact[0]) - (ordinal * 220 + 48)) < 1e-6
      && Math.abs(Number(s.fea.center_exact[1]) - 71) < 1e-6,
      "focused occurrence has a pickable mesh", 60000);
    const focusMs = performance.now() - framed;
    // Keep the first ray below the next row at y=100, including after the 83 mm edit.
    const cell = pickOracle(dir, "plate_study.fg", ([, y]) => y < 16);
    await clickWorldXY(p, focused, [ordinal * 220 + cell.center[0], 55 + cell.center[1]], cell.clearance);
    await t.until(p, (s) => s.fea?.selected_occurrence === target
      && s.fea.selected_element === cell.id, "picked a local element of the requested occurrence", 30000);
    // A focused edit must follow the original occurrence to its new position,
    // clear the old pick, and allow a new ray to hit the independently known cell.
    const following = performance.now();
    await reload("assembly.fg", scene.replace("55mm, 0)", "83mm, 0)"));
    const followed = await ready(p, 0, definitions, count, 600000);
    const followMs = performance.now() - following;
    assertGroundedPlacement(followed);
    assert.equal(followed.fea.selected_element, null);
    assert.equal(followed.fea.selected_occurrence, null);
    assert.ok(Math.abs(Number(followed.fea.center_exact[0]) - (ordinal * 220 + 48)) < 1e-6);
    assert.ok(Math.abs(Number(followed.fea.center_exact[1]) - 99) < 1e-6);
    await parity(p, dir);
    await clickWorldXY(p, followed, [ordinal * 220 + cell.center[0], 83 + cell.center[1]], cell.clearance);
    await t.until(p, (s) => s.fea?.selected_occurrence === target && s.fea.selected_element === cell.id,
      "independent ray hits the moved occurrence in the retained camera", 30000);
    if (scene.split("\n").some((line) => line.startsWith('g_1 = subassembly("group_plate_2_'))) {
      // In the 500-definition fixture, the thinner g_1 plate at y=100 lies above
      // the edited plate at y=83. This strip lies inside both outlines and clear
      // of both holes. Read its front S3 and depth independently from its native deck.
      const front = pickOracle(dir, "plate_2_study.fg", ([x, y]) => x > 0 && x < 24 && y > 0 && y < 14);
      assert.ok(front.center[2] > cell.center[2], "second row lies closer to the XY camera");
      await clickWorldXY(p, followed, [ordinal * 220 + front.center[0], 100 + front.center[1]], front.clearance);
      await t.until(p, (s) => s.fea?.selected_occurrence === "g_1.p[" + ordinal + "]"
        && s.fea.selected_element === front.id, "independent overlap ray selects front row", 30000);
    }
    const counted = cli(path.join(dir, "analysis.fg"), "--assembly-mesh");
    const instancedNodes = Number(counted.match(/^instanced nodes (\d+)$/m)[1]);
    const instancedElements = Number(counted.match(/^instanced S3 elements (\d+)$/m)[1]);
    console.log(JSON.stringify({ occurrences: count, definitions, instanced_nodes_after_edit: instancedNodes,
      instanced_s3_after_edit: instancedElements, wasm_bytes_initial: initialMemory, wasm_bytes_after_edit: await wasmBytes(), threaded: await p.evaluate(() => window.forgecad.threaded), initial_ms: Math.round(initialMs), placement_edit_ms: Math.round(revisionMs),
      shared_part_edit_ms: Math.round(geometryMs), initial_remeshed: base.fea.remeshed,
      placement_remeshed: moved.fea.remeshed, geometry_remeshed: changed.fea.remeshed,
      overview_index_frames: base.fea.index_frames, overview_raster_frames: base.fea.raster_frames,
      frame_occurrence_ms: Math.round(focusMs), focused_placement_edit_ms: Math.round(followMs),
      followed_visited_occurrences: followed.fea.visited_occurrences, focused_visited_occurrences: focused.fea.visited_occurrences,
      focused_rasterized_elements: focused.fea.rasterized_elements, candidate_occurrences: moved.fea.candidate_occurrences, rasterized_elements: moved.fea.rasterized_elements }));
    t.check(p);
    await p.close();
  } finally { server.proc.kill(); }
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("fea-assembly"), large = t.tmpdir("fea-assembly-scale");
  let b;
  try {
    b = await t.browser();
    await exercise(b, app, dir);
    console.log("ok - grounded pose reuse and source fallback match fresh browser and native assemblies");
    if (process.env.FEA_ASSEMBLY_SCALE) await scale(b, app, large, Number(process.env.FEA_ASSEMBLY_SCALE));
    console.log("ok - retained assembly meshes, transformed picks, cut refusal and recovery");
  } finally {
    await b?.close();
    for (const d of [dir, large]) fs.rmSync(d, { recursive: true, force: true });
  }
})().catch((e) => { console.error(e.stack ?? e); process.exitCode = 1; });

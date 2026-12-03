// Run from the repository root: node research/fea/editor_scale.cjs target/web
// Optional FEA_SCALE_SCREENSHOT saves the selected element on the folded sheet in isometric view.
// Times are observations on this machine; correctness gates compare the CLI and UI.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { performance } = require("node:perf_hooks");
const t = require("../../interface/forge-render/web/tests/lib.cjs");

const study = "slotted_channel_study.fg";
const part = "slotted_channel.fg";
const fixtures = path.join(t.repo, "examples/structural");

function writeFixture(dir) {
  fs.copyFileSync(path.join(fixtures, part), path.join(dir, part));
  let source = fs.readFileSync(path.join(fixtures, study), "utf8");
  for (const [key, value] of Object.entries({ size_mm: 0.25, hole_size_mm: 0.05, max_chord_mm: 0.0000390625 })) {
    const field = new RegExp(`^${key}\\s*=.*$`, "m");
    assert.match(source, field);
    source = source.replace(field, `${key} = ${value}`);
  }
  fs.writeFileSync(path.join(dir, study), source);
}

function nativeCounts(dir) {
  const report = execFileSync(t.bins.forgecad, ["fea", path.join(dir, study), "--inspect"], { encoding: "utf8" });
  const read = (r) => {
    const match = report.match(r);
    assert.ok(match, `missing ${r} in native report:\n${report}`);
    return Number(match[1]);
  };
  return {
    nodes: read(/^nodes (\d+)$/m),
    elements: read(/^S3 triangles (\d+)$/m),
    worst_element: read(/^minimum triangle quality .* at element (\d+)$/m),
  };
}

function location(s, name) {
  const rect = s.places.find((p) => p.name === `fea:${name}`)?.rect;
  assert.ok(rect && rect[2] > 0 && rect[3] > 0, `missing ${name} in the editor`);
  return [rect[0] + rect[2] / 2, rect[1] + rect[3] / 2];
}

// Wait for a real ready frame and a visible sample in it. After a view change,
// require the cell or its projected pixel to have changed, so the old frame cannot pass.
async function ready(p, previous) {
  await p.waitForFunction((previous) => {
    const s = window.forgecad?.state?.();
    if (s?.fea?.error) throw Error(s.fea.error);
    if (!s?.fea?.viewport_ready || !s.fea.sample_element) return false;
    const rect = s.places.find((p) => p.name === "fea:sample")?.rect;
    return rect && (!previous || s.fea.sample_element !== previous.id
      || rect[0] !== previous.rect[0] || rect[1] !== previous.rect[1]);
  }, previous ?? null, { polling: "raf", timeout: 600000 });
  t.check(p);
  return p.evaluate(() => window.forgecad.state());
}

async function pick(p, s) {
  const id = s.fea.sample_element;
  assert.notEqual(id, s.fea.selected_element, "sample must exercise a new selection");
  const xy = location(s, "sample");
  const start = performance.now();
  await p.mouse.click(...xy);
  await p.waitForFunction((id) => window.forgecad.state().fea?.selected_element === id,
    id, { polling: "raf", timeout: 60000 });
  const ms = performance.now() - start;
  t.check(p);
  return { element: id, pixel: xy, elapsed_ms: Math.round(ms) };
}

async function screenshot(p, output) {
  const image = await p.evaluate(async () => {
    const { width, height, rgba } = await window.forgecad.pixels();
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const pixels = new ImageData(new Uint8ClampedArray(rgba), width, height);
    canvas.getContext("2d").putImageData(pixels, 0, 0);
    return canvas.toDataURL("image/png").split(",")[1];
  });
  fs.writeFileSync(output, Buffer.from(image, "base64"));
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "target/web");
  const dir = t.tmpdir("fea-editor-scale");
  let b, server;
  try {
    writeFixture(dir);
    const nativeStart = performance.now();
    const native = nativeCounts(dir);
    const nativeMs = Math.round(performance.now() - nativeStart);
    assert.ok(native.elements >= 100000, "fixture should exercise a six-figure S3 mesh");
    server = await t.serve(dir, app);
    b = await t.browser();

    const opened = performance.now();
    const p = await t.page(b, `${server.url}?open=${study}&offscreen=1280x800`);
    let s = await ready(p);
    const openMs = Math.round(performance.now() - opened);
    for (const [field, value] of Object.entries(native)) assert.equal(s.fea[field], value, field);
    assert.equal(s.fea.path, `/project/${study}`);
    assert.equal(s.fea.quality_issue, null);

    const isoPick = await pick(p, s);
    if (process.env.FEA_SCALE_SCREENSHOT) await screenshot(p, process.env.FEA_SCALE_SCREENSHOT);
    s = await p.evaluate(() => window.forgecad.state());
    const previous = { id: s.fea.sample_element, rect: s.places.find((p) => p.name === "fea:sample").rect };
    const changed = performance.now();
    await p.mouse.click(...location(s, "xy"));
    s = await ready(p, previous);
    const viewMs = Math.round(performance.now() - changed);
    for (const [field, value] of Object.entries(native)) assert.equal(s.fea[field], value, field);
    const xyPick = await pick(p, s);
    assert.notEqual(xyPick.element, isoPick.element);
    console.log(JSON.stringify({
      study, ...native, native_inspect_ms: nativeMs, open_to_ready_ms: openMs,
      iso_pick: isoPick, xy_view_to_ready_ms: viewMs, xy_pick: xyPick,
    }, null, 2));
  } finally {
    await b?.close();
    server?.proc.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
})().catch((error) => {
  console.error(error.stack ?? error);
  process.exitCode = 1;
});

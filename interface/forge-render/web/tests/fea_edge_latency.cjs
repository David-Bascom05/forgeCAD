// Interactive dense-plate timing, outside correctness CI. Four A/B/B/A blocks with four measured
// samples per action per block give eight per build: node web/tests/fea_edge_latency.cjs BEFORE AFTER 4
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");
const {parseDeck, click, state, place, ready} = require("./fea_edge_swap.cjs");
const examples = path.join(t.repo, "examples/structural");
const element = 37735, edge = 2;

// Select the best-covered pixel of the native deck cell. The complete 59k-cell plate fits
// the canvas here, so a centroid rounded to integer CSS coordinates can pick its neighbor.
async function pickDense(p, points) {
  const s = await state(p, "dense XY mesh", s => ready(s) && s.fea.view === "XY");
  const v = s.fea, [left, top, width, height] = place(s, "mesh");
  const [rw, rh] = v.raster_size, scale = Number(v.pixels_per_mm_exact);
  const tri = points.map(([x,y]) => [rw/2 + (x-Number(v.center_exact[0]))*scale,
    rh/2 - (y-Number(v.center_exact[1]))*scale]);
  const cross = ([x,y], [u,v], [a,b]) => ((u-x)*(b-y) - (v-y)*(a-x)) / Math.hypot(u-x,v-y);
  const orientation = Math.sign(cross(...tri));
  let best;
  for (let y = Math.floor(Math.min(...tri.map(v => v[1]))); y <= Math.ceil(Math.max(...tri.map(v => v[1]))); y++) {
    for (let x = Math.floor(Math.min(...tri.map(v => v[0]))); x <= Math.ceil(Math.max(...tri.map(v => v[0]))); x++) {
      const clearance = Math.min(...tri.map((a,i) => orientation * cross(a, tri[(i+1)%3], [x+0.5,y+0.5])));
      if (clearance > 0 && (!best || clearance > best.clearance)) best = {x,y,clearance};
    }
  }
  assert.ok(best, "the reference S3 must cover a sample");
  await p.mouse.click(left + (best.x+0.5)*width/rw, top + (best.y+0.5)*height/rh);
  await state(p, "native dense S3 selected", s => s.fea.selected_element === element);
}

async function timeClick(p, kind, revision) {
  // Time from the real input event inside the page. The ordinary test harness polls at 250ms;
  // these two timestamps instead sample every animation frame using the browser's monotonic clock.
  await p.evaluate(rev => {
    window.feaEditTiming = new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error("edit did not publish and draw")), 30000);
      window.addEventListener("pointerup", () => {
        const start = performance.now();
        const first = window.forgecad.state().frames;
        let published;
        function sample() {
          const s = window.forgecad.state(), elapsed = performance.now() - start;
          if (s.fea.revision > rev && !s.fea.pending && !s.fea.error) {
            published ??= elapsed;
            if (s.fea.viewport_ready) {
              clearTimeout(timeout);
              resolve({published_ms: published, pickable_ms: elapsed, app_frames: s.frames - first});
              return;
            }
          }
          requestAnimationFrame(sample);
        }
        requestAnimationFrame(sample);
      }, {once:true,capture:true});
    });
  }, revision);
  await click(p, kind);
  return p.evaluate(() => window.feaEditTiming);
}

async function block(browser, app, dir, mesh, samples) {
  const server = await t.serve(dir, app);
  const rows = [];
  let p;
  try {
    p = await t.page(browser, `${server.url}?open=study.fg&offscreen=1280x800&threads=0`);
    await t.until(p,s=>s.ready,"dense editor ready",60000);
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate(() => window.forgecad.fc.app_audit(true));
    const points = mesh.cells.get(element).map(n => mesh.nodes.get(n));
    const initial = await state(p,"full dense study ready", ready);
    assert.equal(initial.fea.elements, mesh.cells.size);
    const original = await p.evaluate(() => window.forgecad.meshSignature());
    for (let iteration = 0; iteration <= samples; iteration++) {
      for (const kind of (iteration % 2 ? ["split","swap"] : ["swap","split"])) {
        await click(p,"xy");
        await pickDense(p,points);
        const selected = await state(p,"edge tools available", s=>place(s,"edit-edge"));
        if (!place(selected,"edge-1")) await click(p,"edit-edge");
        await click(p,`${kind}-mode`);
        await click(p,`edge-${edge}`);
        const proposal = await state(p,"admissible dense edge", s=>place(s,kind));
        const timing = await timeClick(p,kind,proposal.fea.revision);
        const edited = await state(p,"published edit ready",ready);
        assert.equal(edited.fea.elements, mesh.cells.size + (kind === "split" ? 2 : 0));
        const jobs = edited.fea.shell_jobs_started;
        if (iteration) rows.push({iteration,kind,...timing,
          ...(typeof jobs === "number" ? {cold_jobs: jobs-proposal.fea.shell_jobs_started} : {})});
        await click(p,"undo");
        await state(p,"baseline restored",s=>ready(s)&&!s.fea.dirty&&s.fea.can_redo);
        assert.equal(await p.evaluate(() => window.forgecad.meshSignature()), original);
      }
    }
    t.check(p);
    return rows;
  } finally {
    await p?.close();
    server.proc.kill();
  }
}

(async () => {
  const args = process.argv.slice(2), samples = Number(args[2] ?? 4);
  assert.ok(args[0] && args[1] && Number.isInteger(samples) && samples > 0, "usage: fea_edge_latency.cjs BEFORE AFTER [SAMPLES_PER_BLOCK]");
  const apps = args.slice(0,2).map(a => path.resolve(a));
  const dir = t.tmpdir("editor-edge-latency");
  let b;
  try {
    fs.writeFileSync(path.join(dir,"shell_plate.fg"), fs.readFileSync(path.join(examples,"shell_plate.fg"),"utf8")
      .replace("width = 60", "width = 360").replace("height = 32", "height = 260").replace("bore_r = 4", "bore_r = 7"));
    const study = path.join(dir,"study.fg"), deck = path.join(dir,"plate.inp");
    fs.writeFileSync(study, fs.readFileSync(path.join(examples,"shell_plate_study.fg"),"utf8")
      .replace("size_mm = 6", "size_mm = 2.4").replace("min_quality = 0.18", "min_quality = 0.10"));
    execFileSync(t.bins.forgecad,["fea",study,"--shell-deck",deck]);
    const mesh = parseDeck(fs.readFileSync(deck,"utf8"));
    assert.equal(mesh.cells.size,58997);
    // Only the study and CAD file will be mirrored into the browser.
    fs.unlinkSync(deck);
    b = await t.browser();
    const blocks = [];
    for (const which of [0,1,1,0]) {
      blocks.push({app:apps[which], rows:await block(b,apps[which],dir,mesh,samples)});
    }
    console.log(JSON.stringify({nodes:mesh.nodes.size,elements:mesh.cells.size,blocks}, null, 2));
  } finally {
    await b?.close();
    fs.rmSync(dir,{recursive:true,force:true});
  }
})().catch(e=>{console.error(e);process.exitCode=1;});

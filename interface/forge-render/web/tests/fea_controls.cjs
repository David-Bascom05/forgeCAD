// node web/tests/fea_controls.cjs OUT: manual mesh controls in the browser editor. Smooth here,
// Collapse (offered only where it will apply) and Lock here are written into the study, listed
// with their status, marked when selected and removed; the saved text meshes natively to the
// very mesh the browser shows. FORGE_WEB_SHOTS=DIR keeps web-fea-controls-*.png at the three
// review sizes.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const t = require("./lib.cjs");

const SIZES = [[1400, 860], [1600, 1000], [1024, 700]];
const signature = (study) => execFileSync(t.bins.forgecad, ["fea", study, "--mesh-signature"], { encoding: "utf8" }).trim();
const place = (s, key) => s.places?.find((p) => p.name === `fea:${key}`)?.rect;
// a solid view says nothing of its viewport; a shell view must have drawn
const ready = (s) => s.fea?.path === "/project/study.fg" && (s.fea.viewport_ready ?? true) && !s.fea.pending && !s.fea.error;
const state = (p, msg, test) => t.until(p, (s) => ready(s) && test(s), msg, 120000);
async function click(p, key) {
  const s = await state(p, `${key} control`, (s) => place(s, key)?.[2] > 0);
  const [x, y, w, h] = place(s, key);
  await p.mouse.click(x + w / 2, y + h / 2);
}
// click until the state shows it took (a click on a layout read a frame early can miss)
async function press(p, key, msg, test) {
  for (let i = 0; i < 5; i++) {
    await click(p, key);
    try {
      return await t.until(p, (s) => ready(s) && test(s), msg, 5000);
    } catch {}
  }
  return state(p, msg, test);
}
async function shot(p, name, [w, h]) {
  const f = await t.pixels(p);
  console.log(name, `${w}x${h}`, t.shot(`web-fea-controls-${name}-${w}x${h}.png`, f));
}

(async () => {
  const examples = path.join(t.repo, "examples/structural");
  const app = path.resolve(process.argv[2] ?? "web/out");
  let browser, server;
  try {
    browser = await t.browser();
    for (const size of SIZES) {
      const dir = t.tmpdir("fea-controls");
      const study = path.join(dir, "study.fg");
      fs.writeFileSync(study, fs.readFileSync(path.join(examples, "shell_plate_study.fg"), "utf8"));
      fs.copyFileSync(path.join(examples, "shell_plate.fg"), path.join(dir, "shell_plate.fg"));
      server = await t.serve(dir, app);
      const open = () => t.page(browser, `${server.url}?open=study.fg&offscreen=${size[0]}x${size[1]}`, (p) => p.setViewportSize({ width: size[0], height: size[1] }));
      let p = await open();
      await t.until(p, (s) => s.ready, "application ready", 120000);
      await state(p, "meshed", (s) => place(s, "sample"));
      const live = () => p.evaluate(() => window.forgecad.meshSignature());
      assert.equal(await live(), signature(study));
      async function save() {
        await click(p, "save");
        await state(p, "saved", (s) => !s.fea.dirty && !s.fea.saving);
        assert.equal(await live(), signature(study), "the saved text meshes natively to the mesh shown");
      }

      // Smooth here around the worst element
      await click(p, "worst");
      await click(p, "smooth-here");
      await state(p, "smooth listed", (s) => s.fea.controls?.length === 1 && s.fea.controls[0].kind === "smooth");
      await save();
      assert.match(fs.readFileSync(study, "utf8"), /mesh_controls = \[\("smooth", \(/);
      await click(p, "control-1");
      await state(p, "control marked", (s) => s.fea.selected_control === 1 && place(s, "control-mark"));
      await shot(p, "smooth-selected", size);

      // the worst element sits on the bore's rim: Collapse is not offered on any of its edges
      await click(p, "worst");
      await click(p, "edit-edge");
      await click(p, "collapse-mode");
      for (const e of [1, 2, 3]) {
        const s = await press(p, `edge-${e}`, `edge ${e} weighed`, (s) => s.fea.edge_slot === e);
        assert.ok(!place(s, "collapse"), "a refused collapse offered");
      }
      // Go to element: the first one with an edge that will collapse
      let found = null;
      for (let id = 1; id <= 60 && !found; id++) {
        await click(p, "goto");
        await p.keyboard.press("Control+a");
        await p.keyboard.type(String(id));
        await click(p, "go");
        await state(p, `S3 ${id} selected`, (s) => s.fea.selected_element === id && place(s, "edge-1"));
        for (const e of [1, 2, 3]) {
          const s = await press(p, `edge-${e}`, `S3 ${id} edge ${e} weighed`, (s) => s.fea.selected_element === id && s.fea.edge_slot === e);
          if (place(s, "collapse")) {
            found = [id, e];
            break;
          }
        }
      }
      assert.ok(found, "no element among the first 60 offers a collapse");
      await shot(p, "collapse-offered", size);
      const before = (await p.evaluate(() => window.forgecad.state())).fea.nodes;
      await click(p, "collapse");
      await state(p, "collapse applied", (s) => s.fea.controls?.length === 2 && s.fea.controls[1].applied && s.fea.nodes === before - 1);

      // Lock here: three controls, all applied, saved and meshed natively the same
      await click(p, "worst");
      await click(p, "lock-here");
      await state(p, "lock listed", (s) => s.fea.controls?.length === 3 && s.fea.controls.every((c) => c.applied));
      await save();
      await click(p, "control-3");
      await state(p, "lock marked", (s) => s.fea.selected_control === 3 && place(s, "control-mark"));
      await shot(p, "three-listed", size);

      // remove the smoothing: two left, renumbered; undo brings it back
      await click(p, "control-1");
      await state(p, "smooth selected", (s) => s.fea.selected_control === 1);
      await click(p, "remove-control");
      await state(p, "two left", (s) => s.fea.controls?.length === 2 && s.fea.controls[0].kind === "collapse");
      await save();
      assert.doesNotMatch(fs.readFileSync(study, "utf8"), /"smooth"/);
      await click(p, "undo");
      await state(p, "smoothing back", (s) => s.fea.controls?.length === 3);
      console.log(`ok - ${size.join("x")}: smooth, collapse at S3 ${found[0]} edge ${found[1]}, lock; listed, marked, removed, undone; saved text meshes natively the same`);

      // sizes: Size here on the worst element, then Edge size on one of its CAD rim edges
      await p.close();
      fs.writeFileSync(study, fs.readFileSync(path.join(examples, "shell_plate_study.fg"), "utf8"));
      p = await open();
      await t.until(p, (s) => s.ready, "application ready", 120000);
      await state(p, "the plain study again", (s) => (s.fea.controls?.length ?? 0) === 0 && place(s, "sample"));
      const plain = (await p.evaluate(() => window.forgecad.state())).fea.elements;
      await click(p, "worst");
      await click(p, "size-here");
      await state(p, "size listed", (s) => s.fea.controls?.length === 1 && s.fea.controls[0].kind === "size" && s.fea.controls[0].applied && s.fea.elements > plain);
      await save();
      await click(p, "worst");
      const opened = await state(p, "worst selected", (s) => place(s, "edit-edge"));
      if (!place(opened, "edge-size-mode")) await click(p, "edit-edge");
      await press(p, "edge-size-mode", "edge size mode", (s) => place(s, "edge-1"));
      let rim = 0;
      for (const e of [1, 2, 3]) {
        const s = await press(p, `edge-${e}`, `edge ${e} weighed`, (s) => s.fea.edge_slot === e);
        if (place(s, "set-edge-size")) { rim = e; break; }
      }
      assert.ok(rim, "no CAD rim edge on the worst element");
      await shot(p, "edge-size-offered", size);
      await click(p, "edge-size");
      await p.keyboard.type("0.5");
      await click(p, "set-edge-size");
      await state(p, "edge size listed", (s) => s.fea.controls?.length === 2 && s.fea.controls.every((c) => c.applied));
      await save();
      assert.match(fs.readFileSync(study, "utf8"), /\("edge_size", \(/);
      await click(p, "fit");
      await shot(p, "sizes-listed", size);
      console.log(`ok - ${size.join("x")}: size here and edge size written, applied and meshed natively the same`);

      // a solid: pick a face on the part, then Size this face
      await p.close();
      const general = path.join(examples, "general_solid");
      fs.copyFileSync(path.join(general, "blind_pocket.fg"), path.join(dir, "blind_pocket.fg"));
      fs.writeFileSync(study, fs.readFileSync(path.join(general, "blind_pocket_study.fg"), "utf8"));
      p = await open();
      await t.until(p, (s) => s.ready, "application ready", 120000);
      await state(p, "solid meshed, saying how it solves", (s) => place(s, "sample") && place(s, "solver"));
      assert.equal(await live(), signature(study));
      await press(p, "sample", "a face picked", (s) => place(s, "size-face"));
      await shot(p, "face-size-offered", size);
      await click(p, "size-face");
      await state(p, "face size listed", (s) => s.fea.controls?.length === 1 && s.fea.controls[0].kind === "face_size" && s.fea.controls[0].applied);
      await save();
      assert.match(fs.readFileSync(study, "utf8"), /\("face_size", \(/);
      console.log(`ok - ${size.join("x")}: a solid face size written, applied and meshed natively the same`);
      await p.close();
      server.proc.kill();
      server = null;
    }
  } finally {
    await browser?.close();
    server?.proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

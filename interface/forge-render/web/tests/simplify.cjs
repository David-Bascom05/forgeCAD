// Simplify in the page, as the native test drives it (tests/simplify_ui.rs): the ribbon's
// Simplify, the preview's changes as `forgecad simplify preview --json` gives them, a detail kept
// and let go by a click, OK, the derived document as `forgecad simplify create` writes it (its
// source revision aside: the page's project is at /project, the CLI's at its folder), the source
// edited, Update from source.
//   node web/tests/simplify.cjs OUT   (OUT: web/build.sh's output)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const t = require("./lib.cjs");

const PLATE = `shared w = 40
shared h = 30
shared t = 6
shared r = 1
shared big = 3
shared x = 10
sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (w, h))
  small = circle((-x, 0), r)
  large = circle((x, 0), big)
}
plate = extrude(plan, t)
`;

// a click as the tests' hand gives it, after a few frames: a real pointer moving to the
// row draws those (the panel lays out a new preview's rows over a frame or two)
const click = async (p, name) => {
  for (let i = 0; i < 3; i++) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await new Promise((r) => setTimeout(r, 150));
  }
  await p.evaluate((n) => window.forgecad.fc.app_click(n, 0, false), name);
};
const cli = (dir, args) => JSON.parse(execFileSync(t.bins.forgecad, ["simplify", ...args, "--json"], { cwd: dir }).toString());
// the recipe's line, its source revision aside (it hashes where the source is)
// FORGE_WEB_SHOTS=DIR keeps the page as it stands
const snap = async (p, name) => {
  if (!process.env.FORGE_WEB_SHOTS) return;
  // the app's own frame (the page draws offscreen: a page screenshot is blank)
  for (let i = 0; i < 3; i++) {
    await p.evaluate(() => window.forgecad.fc.app_wake());
    await new Promise((r) => setTimeout(r, 150));
  }
  t.shot(`${name}.png`, await t.pixels(p));
};
const unrevised = (text) => text.replace(/"revision":"[0-9a-f]{32}"/, '"revision":"…"');

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("simplify");
  fs.writeFileSync(path.join(dir, "plate.fg"), PLATE);
  const { url, proc } = await t.serve(dir, app);
  const b = await t.browser();
  try {
    const p = await t.page(b, `${url}?open=plate.fg&offscreen=1280x800`);
    await t.until(p, (s) => s.built?.checked, "the first build");
    await t.loaded(p);
    await click(p, "tool:Simplify");
    let s = await t.until(p, (s) => s.simplify?.panel?.report && !s.simplify.panel.busy, "the first preview", 120000);
    const ours = JSON.parse(s.simplify.panel.report);
    const want = cli(dir, ["preview", "plate.fg", "--holes", "5"]);
    assert.deepEqual(ours.changes, want.changes, "the page's preview is the CLI's");
    assert.equal(ours.faces, want.faces);
    assert.deepEqual(
      want.changes.map((c) => c.action).filter((a) => a.endsWith("bore")).sort(),
      ["fill bore", "keep bore"],
    );
    await snap(p, "web-simplify-1-preview");
    console.log("ok - the preview: the CLI's changes (1 hole ≤ 5 mm goes, 1 stays)");

    // a detail kept by a click, and let go
    await click(p, "simplify:detail:0");
    await t.until(p, (s) => s.simplify.panel.kept === 1 && !s.simplify.panel.busy, "the hole kept", 120000);
    await click(p, "simplify:detail:0");
    s = await t.until(p, (s) => s.simplify.panel.kept === 0 && !s.simplify.panel.busy && s.simplify.panel.report, "the hole let go", 120000);
    console.log("ok - a click keeps a detail, and lets it go");

    // OK: the derived document, opened; on disk as the CLI writes it
    await click(p, "simplify:ok");
    await t.until(p, (s) => s.path === "/project/plate-simplified.fg" && s.built?.checked, "the derived part", 120000);
    const derived = path.join(dir, "plate-simplified.fg");
    await t.until(p, () => fs.existsSync(derived), "the derived document on disk", 60000);
    cli(dir, ["create", "plate.fg", "--holes", "5", "-o", "cli.fg"]);
    const page = fs.readFileSync(derived, "utf8");
    const native = fs.readFileSync(path.join(dir, "cli.fg"), "utf8");
    assert.equal(unrevised(page), unrevised(native), "the page's document is the CLI's");
    const step = page.match(/simplified-[0-9a-f]{32}\.step/)[0];
    assert.ok(fs.existsSync(path.join(dir, step)), `${step} on disk`);
    s = await t.until(p, (s) => s.simplify.link?.changed === false, "the link checked", 120000);
    assert.equal(s.simplify.link.source, "plate.fg");
    console.log("ok - OK wrote the CLI's document and its snapshot, opened it, its link up to date");

    // the source edited in the page: the link sees it; Update from source makes it again
    await p.evaluate(() => window.forgecad.fc.app_open("/project/plate.fg"));
    await t.until(p, (s) => s.path === "/project/plate.fg" && s.built?.checked, "the source again", 120000);
    await p.evaluate(() =>
      window.forgecad.fc.app_apply('{"op":"SetParam","param":"w","value":{"value":60,"dim":"Length"}}'),
    );
    await t.until(p, (s) => s.dirty, "the edit");
    await p.evaluate(() => window.forgecad.fc.app_save());
    await t.until(p, (s) => !s.dirty, "the save");
    await p.evaluate(() => window.forgecad.fc.app_open("/project/plate-simplified.fg"));
    await t.until(p, (s) => s.path === "/project/plate-simplified.fg" && s.simplify.link?.changed === true, "the change seen", 120000);
    await snap(p, "web-simplify-4-source-changed");
    await click(p, "simplify:link:update");
    await t.until(
      p,
      (s) => s.simplify.link && !s.simplify.link.busy && s.simplify.link.changed === false && s.built?.checked,
      "the update",
      120000,
    );
    await t.until(p, () => fs.readFileSync(derived, "utf8") !== page, "the updated document on disk", 60000);
    await snap(p, "web-simplify-5-updated");
    console.log("ok - the source edited: the link said so, Update from source made it again");
    t.check(p);
  } finally {
    await b.close();
    proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

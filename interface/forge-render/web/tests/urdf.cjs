// The URDF environment in the browser (research/export/urdf-editor.md, research/ui-audit/urdf),
// on `forgecad web`'s files, so what the page writes is on disk to compare with the CLI's:
//   node web/tests/urdf.cjs OUT   (OUT: web/build.sh's output)
// New URDF Setup from the assembly's browser (its top row's menu) enters the environment with
// nothing written; a joint limit set there writes `arm2.urdf.fg` (`urdf` first); reopened, the
// setup is the same and the environment is entered on it; the example's `arm2.urdf.fg` opens and
// exports the same files `forgecad export F urdf` writes, its text untouched.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const t = require("./lib.cjs");

const T0 = Date.now();
const log = (m) => console.log(`[${((Date.now() - T0) / 1000).toFixed(1)}s] ${m}`);

async function settle(p) {
  const f0 = (await p.evaluate(() => window.forgecad.state())).frames;
  const t0 = Date.now();
  while (Date.now() - t0 < 5000) {
    if ((await p.evaluate(() => window.forgecad.state())).frames > f0) return;
    await new Promise((r) => setTimeout(r, 50));
  }
}

async function click(p, name, button = 0) {
  log(`click ${name}`);
  await t.until(p, (s) => s.places?.some((x) => x.name === name), `\`${name}\` on screen`, 120000);
  await p.evaluate(([n, b]) => window.forgecad.fc.app_click(n, b, false), [name, button]);
  await settle(p);
}

/// Every file under `dir`, by its path there, with its bytes.
function tree(dir) {
  const out = {};
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const f = path.join(d, e.name);
      if (e.isDirectory()) walk(f);
      else out[path.relative(dir, f)] = fs.readFileSync(f).toString("base64");
    }
  };
  walk(dir);
  return out;
}

/// `forgecad export FILE urdf -o OUT`: its exit and words.
function cli(file, out) {
  const r = spawnSync(t.bins.forgecad, ["export", file, "urdf", "-o", out]);
  return { ok: r.status === 0, text: `${r.stdout}${r.stderr}` };
}

/// The frame now, kept as NAME under FORGE_WEB_SHOTS (research/ui-audit/urdf/after).
async function picture(p, name) {
  await t.pixels(p);
  const f = await t.pixels(p);
  log(`${name}: ${t.shot(name, f)}`);
  if (f.colours < 8) throw new Error(`${name}: a blank frame`);
}

/// Waits until `f()` holds: the page writes to `forgecad web`'s files a moment after it says so.
async function landed(f, what, ms = 60000) {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    try {
      if (f()) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`timed out waiting for ${what} on disk`);
}

const built = (s) => s.urdf && s.urdf.open && s.urdf.built && s.env === "urdf";

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("urdf");
  fs.cpSync(path.join(t.repo, "examples/urdf"), path.join(dir, "urdf"), { recursive: true });
  const ex = path.join(dir, "urdf");
  const example = path.join(ex, "arm2.urdf.fg");
  const exampleText = fs.readFileSync(example, "utf8");
  // a copy of the assembly with no setup yet, for New URDF Setup
  for (const f of ["arm2.fg", "base.fg", "link.fg", "finger.fg"]) fs.copyFileSync(path.join(ex, f), path.join(dir, f));
  const setup = path.join(dir, "arm2.urdf.fg");
  const { url, proc } = await t.serve(dir, app);
  const b = await t.browser();
  let failed = 0;
  const run = async (name, f) => {
    const t1 = Date.now();
    try {
      await f();
      console.log(`ok ${name} ${((Date.now() - t1) / 1000).toFixed(1)}s`);
    } catch (e) {
      failed++;
      console.log(`FAILED ${name}: ${e.message.slice(0, 600)}`);
    }
  };
  try {
    await run("New URDF Setup from the assembly, a limit, saved, reopened", async () => {
      const p = await t.page(b, `${url}?open=arm2.fg&offscreen=1600x1000`);
      await t.until(p, (s) => s.built?.checked && s.done === s.seq && /arm2\.fg$/.test(s.path ?? ""), "the assembly built");
      await click(p, "asm:row:a:", 1);
      await click(p, "asm:menu:urdf-new");
      let s = await t.until(p, (s) => built(s) && /arm2\.urdf\.fg$/.test(s.urdf.file), "in the URDF environment");
      assert.equal(s.urdf.pending, true, "nothing written by entering");
      assert.ok(!fs.existsSync(setup), "nothing written by entering");
      await picture(p, "web-09-urdf-new-setup.png");
      // a joint limit set from the sheet: the first save writes the setup
      await click(p, "urdf:joint:shoulder");
      await click(p, "urdf:limit:override");
      await click(p, "urdf:limit:apply");
      s = await t.until(p, (s) => s.urdf && !s.urdf.pending && s.urdf.built, "the setup written");
      await landed(() => /joint\(src\.shoulder, limit: /.test(fs.readFileSync(setup, "utf8")), "the limit");
      const text = fs.readFileSync(setup, "utf8");
      assert.match(text, /\nurdf\n/);
      assert.match(text, /src = source\("arm2\.fg"\)/);
      assert.match(text, /joint\(src\.shoulder, limit: /);
      await p.evaluate(() => window.forgecad.fc.app_save());
      await settle(p);
      // its Export as the CLI's: this setup has no efforts, so both refuse, for the same reason
      await click(p, "tool:Export URDF");
      s = await t.until(p, (s) => s.urdf && /not exported|wrote/i.test(s.urdf.said), "the export's answer");
      const c = cli(setup, path.join(dir, "cli-new"));
      assert.equal(c.ok, false, c.text);
      assert.match(s.urdf.said, /MissingLimits/);
      assert.match(c.text, /MissingLimits/);
      // out: the setup listed under its assembly
      await p.evaluate(() => window.forgecad.fc.app_env("exit"));
      await t.until(p, (s) => s.env === null && s.places.some((x) => x.name.startsWith("asm:row:u:") && x.name.endsWith("arm2.urdf.fg")), "its setup's row");
      await picture(p, "web-10-assembly-browser-with-setup.png");
      t.check(p);
      await p.close();
      // reopened: the environment on it, the limit kept
      const q = await t.page(b, `${url}?open=arm2.urdf.fg&offscreen=1600x1000`);
      s = await t.until(q, (s) => built(s) && s.urdf.framed, "the setup reopened in URDF");
      assert.match(s.urdf.file, /arm2\.urdf\.fg$/);
      assert.equal(s.urdf.pending, false);
      assert.equal(s.urdf.error, null);
      t.check(q);
      await q.close();
    });

    await run("the example's setup opens and exports as the CLI does", async () => {
      const p = await t.page(b, `${url}?open=urdf/arm2.urdf.fg&offscreen=1600x1000`);
      await t.until(p, (s) => built(s) && s.urdf.framed, "the example in URDF");
      await picture(p, "web-11-urdf-example-setup.png");
      await click(p, "tool:Export URDF");
      const s = await t.until(p, (s) => s.urdf && /not exported|wrote/i.test(s.urdf.said), "the export's answer");
      assert.match(s.urdf.said, /^wrote/, s.urdf.said);
      const mine = path.join(ex, "arm2_urdf");
      const c = cli(example, path.join(dir, "cli-example"));
      assert.ok(c.ok, c.text);
      const want = tree(path.join(dir, "cli-example"));
      await landed(() => JSON.stringify(tree(mine)) === JSON.stringify(want), "the page's export, as the CLI's").catch(() => {});
      assert.deepEqual(tree(mine), want, "the page's files are the CLI's");
      assert.equal(fs.readFileSync(example, "utf8"), exampleText, "opening and exporting changed nothing");
      // the environment by its key
      await p.evaluate(() => window.forgecad.fc.app_env("exit"));
      await t.until(p, (s) => s.env === null, "out");
      await p.evaluate(() => window.forgecad.fc.app_env("urdf"));
      await t.until(p, (s) => s.env === "urdf", "`urdf` enters URDF");
      t.check(p);
      await p.close();
    });
  } finally {
    await b.close();
    proc.kill();
  }
  if (failed) {
    console.log(`${failed} failed`);
    process.exit(1);
  }
})();

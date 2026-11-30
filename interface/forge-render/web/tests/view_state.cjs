// The design's section view in the browser (tests/view_state.rs natively): View > Section cuts
// the design; an environment shows its own view, uncut; its Finish gives the cut back, the
// button saying so. Every wait is on the page's state, not on frames.
//   node web/tests/view_state.cjs OUT   (OUT: web/build.sh's, served static)
const path = require("node:path"), http = require("node:http"), fs = require("node:fs");
const t = require("./lib.cjs");
const root = process.argv[2];
if (!root) throw new Error("usage: node web/tests/view_state.cjs OUT");

const PLATE = `shared t = 6
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 40))
}
plate = extrude(plan, t)
`;

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = http.createServer((q, r) => {
  const u = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const f = path.join(root, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) {
    r.writeHead(404);
    return r.end();
  }
  r.writeHead(200, { "content-type": types[path.extname(f)] ?? "application/octet-stream" });
  fs.createReadStream(f).pipe(r);
});

// a click where the last frame drew it: an idle page draws none of its own, so two are asked
// for first (reading pixels draws one) (a tab moved by an environment's ribbon is clicked where it is now)
async function click(p, name) {
  await t.pixels(p);
  await t.pixels(p);
  await p.evaluate((n) => window.forgecad.fc.app_click(n, 0, false), name);
}
// the picture, kept when FORGE_WEB_SHOTS asks (research/ui-audit/view-state/)
async function picture(p, name) {
  if (!process.env.FORGE_WEB_SHOTS) return;
  await t.pixels(p);
  const f = await t.pixels(p);
  console.log(`  ${name}: ${t.shot(name, f)}`);
}
const cut = (on) => (s) => s.section && s.section.drawn === on && s.section.view_button === on;

server.listen(0, async () => {
  const base = `http://127.0.0.1:${server.address().port}/?offscreen=1400x860&storage=memory`;
  const b = await t.browser();
  let failed = 0;
  const run = async (name, f) => {
    const T0 = Date.now();
    try {
      await f();
      console.log(`ok ${name} ${((Date.now() - T0) / 1000).toFixed(1)}s`);
    } catch (e) {
      failed++;
      console.log(`FAILED ${name}: ${e.message.slice(0, 400)}`);
    }
  };

  await run("section: the design's, round trips through environments", async () => {
    const p = await t.page(b, base);
    await t.until(p, (s) => s.ready, "ready");
    await p.evaluate(() => window.forgecad.loaded);
    await p.evaluate((text) => {
      window.forgecad.fc.fs_write("/project/vs/plate.fg", new TextEncoder().encode(text));
      window.forgecad.fc.app_open("/project/vs/plate.fg");
    }, PLATE);
    await t.until(p, (s) => /plate/.test(s.path) && s.done === s.seq, "built");
    await click(p, "tab:View");
    await t.until(p, (s) => s.tab === 3, "on the View tab");
    await click(p, "tool:Section");
    await t.until(p, cut(true), "View > Section: cut and the button on");
    await picture(p, "web-1-design-cut.png");
    for (const env of ["thermoform", "render"]) {
      await p.evaluate((e) => window.forgecad.fc.app_env(e), env);
      await t.until(p, (s) => s.env === env && cut(false)(s) && !s.section.inspect_button, `in ${env}: uncut`);
      if (env === "thermoform") {
        await click(p, "tab:View");
        await t.until(p, (s) => s.tab === 3, "on the View tab");
        await picture(p, "web-2-environment-uncut.png");
      }
      await p.evaluate(() => window.forgecad.fc.app_env("exit"));
      await t.until(p, (s) => s.env === null && cut(true)(s), `back from ${env}: cut again, the button on`);
      if (env === "thermoform") await picture(p, "web-3-finish-design-cut.png");
    }
    // off in the design stays off through a round trip
    await click(p, "tab:View");
    await t.until(p, (s) => s.tab === 3, "on the View tab");
    for (let k = 0; k < 3; k++) await click(p, "tool:Section");
    await t.until(p, cut(false), "Section cycled off");
    await p.evaluate(() => window.forgecad.fc.app_env("render"));
    await t.until(p, (s) => s.env === "render" && cut(false)(s), "in Render Studio: uncut");
    await p.evaluate(() => window.forgecad.fc.app_env("exit"));
    await t.until(p, (s) => s.env === null && cut(false)(s), "back: still uncut");
    t.check(p);
    await p.close();
  });

  await b.close();
  server.close();
  process.exit(failed ? 1 : 0);
});

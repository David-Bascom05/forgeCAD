// A stock deploy serves the app as its console (research/hosted/HOME.md §5: "a default deploy must
// still give admins a graphical admin"). The server is installed the real way, deploy/install.sh
// with a web build into a fresh prefix, and the installed binary is started as
// deploy/forge-server.service starts it, on loopback: no --web flag, so the web build beside the
// binary (<prefix>/share/forgecad/web) is the one served. An admin signs in at the server's own
// page, which links into the app; /console/ opens the app on Home › Organization.
// FORGE_WEB_SHOTS=DIR keeps console-stock-deploy-{signed-in,org}.png.
//   node web/tests/stock_deploy.cjs OUT   (OUT: web/build.sh's output; forge-server built release,
//   or FORGE_SERVER naming it)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const t = require("./lib.cjs");

const BOSS = "the owner's own long password";
const server = process.env.FORGE_SERVER ?? path.join(t.bins.forgecad, "../forge-server");
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  // installed as deploy/install.sh installs it
  const prefix = t.tmpdir("stock-prefix");
  const inst = spawnSync("sh", [path.join(t.repo, "deploy/install.sh"), app, prefix], {
    env: { ...process.env, FORGE_SERVER: server },
    encoding: "utf8",
  });
  assert.equal(inst.status, 0, inst.stderr);
  const bin = path.join(prefix, "bin/forge-server");
  assert.ok(fs.existsSync(path.join(prefix, "share/forgecad/web/index.html")), "the web build beside the binary");
  // the project folder and the backup stamps, as the service names them
  const dir = t.tmpdir("stock-project");
  fs.mkdirSync(path.join(dir, "pump"));
  fs.writeFileSync(path.join(dir, "pump/frame.fg"), "shared t = 6\n");
  const stamps = t.tmpdir("stock-stamps");
  const add = spawnSync(bin, [dir, "user", "add", "boss", "--role", "owner", "--accounts"], {
    env: { ...process.env, FORGE_PASSWORD: BOSS },
    encoding: "utf8",
  });
  assert.equal(add.status, 0, add.stderr);
  // forge-server.service's flags but --proxy, --db and --origin (they need the proxy, Postgres
  // and a public name); no --web: the stock default
  // a free port outside Linux's ephemeral range, never one given before in this run
  const port = await t.port();
  const srv = spawn(bin, [dir, "--accounts", "--port", String(port), "--backup-stamps", stamps], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if (process.env.VERBOSE) srv.stderr.on("data", (d) => process.stderr.write(d));
  let b;
  try {
    await t.readyUrl(srv, srv.stderr, / at (ws:\/\/\S+\/sync)$/);
    const base = `http://localhost:${port}`;
    b = await t.browser();
    const ctx = await b.newContext({ viewport: { width: 1400, height: 860 } });
    // /console/ is the installed web build, opened on Organization
    const r = await ctx.request.get(`${base}/console/`, { maxRedirects: 0 });
    assert.equal(r.status(), 302);
    assert.equal(r.headers().location, "/console/?home=org");
    const idx = await ctx.request.get(`${base}/console/index.html`);
    assert.equal(idx.status(), 200);
    assert.equal(await idx.text(), fs.readFileSync(path.join(prefix, "share/forgecad/web/index.html"), "utf8"));
    console.log("ok - the installed server serves its web build at /console/, with no --web");

    // the admin signs in at the server's own page, which leads into the app
    const p = await ctx.newPage();
    await p.goto(base);
    await p.getByLabel("Name").fill("boss");
    await p.getByLabel("Password").fill(BOSS);
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
    await p.getByRole("heading", { level: 1, name: "Signed in" }).waitFor();
    const into = p.getByRole("navigation", { name: "Into the app" });
    await into.getByRole("link", { name: "Organization" }).waitFor();
    assert.equal(await p.getByText("not on this copy of the server").count(), 0);
    if (process.env.FORGE_WEB_SHOTS) {
      fs.mkdirSync(process.env.FORGE_WEB_SHOTS, { recursive: true });
      await p.screenshot({ path: path.join(process.env.FORGE_WEB_SHOTS, "console-stock-deploy-signed-in.png") });
    }
    await into.getByRole("link", { name: "Organization" }).click();
    await p.waitForURL(/\/console\/\?home=org$/);
    console.log("ok - signed in at /, Organization leads into the app");

    // the app there, on Home › Organization, the admin's members listed
    const q = await t.page(b, `${base}/console/?home=org&offscreen=1400x860`, async (pg) => {
      await pg.context().addCookies(await ctx.cookies());
    });
    await q.waitForFunction(() => window.forgecad?.loaded);
    await q.evaluate(() => window.forgecad.fc.app_audit(true));
    const t0 = Date.now();
    let h = null;
    while (Date.now() - t0 < 60000) {
      h = (await q.evaluate(() => window.forgecad.state())).home;
      if (h.active && h.section === "Org" && h.org.loaded && h.org.members.includes("boss owner")) break;
      await pause(100);
    }
    assert.ok(h.section === "Org" && h.org.members.includes("boss owner"), JSON.stringify(h));
    await pause(600);
    console.log(`  ${t.shot("console-stock-deploy-org.png", await t.pixels(q))}`);
    t.check(q);
    console.log("ok - the stock deploy's console is the app on Organization");
    console.log("stock_deploy: all ok");
  } finally {
    await b?.close();
    srv.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

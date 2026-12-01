// The browser app on a server with accounts, signed in by the session cookie (research/hosted/
// DESIGN.md §17.10, Q1/Q3): the page holds no token. A tab signed in at the server's console has
// the cookie; its served part syncs with no sync_token, and an edit reaches the server. A tab
// that never signed in is refused with "sign in" and stays unsynced. (Cookies go by host, not
// port: the console's localhost cookie reaches the sync socket, as on one origin behind Caddy.)
//   node web/tests/hosted_cookie.cjs OUT   (OUT: web/build.sh's output; forge-server and
//   forgecad built release, or FORGE_SERVER / FORGECAD naming them)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const t = require("./lib.cjs");

const PART = `shared L = 60
shared W = 30
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, 6)
`;
const PW = "a long walk by the harbour";
const server = process.env.FORGE_SERVER ?? path.join(t.repo, "target/release/forge-server");

const sync = (p) => p.evaluate(() => window.forgecad.state().sync);
const apply = (p, op) => p.evaluate((o) => window.forgecad.fc.app_apply(JSON.stringify(o)), op);

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("cookie");
  fs.writeFileSync(path.join(dir, "plate.fg"), PART);
  // the server's copy, and the clone the page edits (the page opens the clone's file)
  const srvDir = t.tmpdir("cookie-srv");
  fs.writeFileSync(path.join(srvDir, "plate.fg"), PART);
  const add = spawnSync(server, [srvDir, "user", "add", "ana", "--accounts"], {
    env: { ...process.env, FORGE_PASSWORD: PW },
    encoding: "utf8",
  });
  assert.equal(add.status, 0, add.stderr);
  const wport = 20000 + Math.floor(Math.random() * 20000);
  const sport = 40000 + Math.floor(Math.random() * 10000);
  const srv = spawn(server, [srvDir, "--accounts", "--port", String(sport), "--origin", `http://localhost:${wport}`], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if (process.env.VERBOSE) srv.stderr.on("data", (d) => process.stderr.write(d));
  let web, b;
  try {
    const raw = await t.readyUrl(srv, srv.stderr, / at (ws:\/\/\S+\/sync)$/);
    const ws = raw.replace("127.0.0.1", "localhost");
    const served = await t.serve(dir, app, ["--port", String(wport), "--sync", ws]);
    web = served.proc;
    b = await t.browser();
    // no sync_token: the cookie is the sign-in
    const q = `?open=plate.fg&offscreen=640x400&sync=${encodeURIComponent(ws)}`;
    const signedIn = async (p) => {
      const r = await p.context().request.post(`http://localhost:${sport}/api/signin`, {
        data: { name: "ana", password: PW },
        headers: { Origin: `http://localhost:${sport}` },
      });
      assert.equal(r.status(), 200, await r.text());
      assert.equal((await r.json()).token, undefined, "a page never sees the token");
    };
    const pa = await t.page(b, served.url + q, signedIn);
    await t.until(pa, (s) => s.built?.checked, "the first build");
    await t.loaded(pa);
    const t0 = Date.now();
    let s;
    while (Date.now() - t0 < 60000) {
      s = await sync(pa);
      if (s?.ready) break;
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.ok(s?.ready, `synced with the cookie: ${JSON.stringify(s)}`);
    console.log(`ok - a signed-in tab syncs with no token in the page (seq ${s.seq})`);
    await apply(pa, { op: "SetParam", param: "L", value: { value: 72, dim: "Length" } });
    const t1 = Date.now();
    while (Date.now() - t1 < 30000) {
      s = await sync(pa);
      if (s?.ready && !s.pending && s.seq >= 1) break;
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.ok(s.seq >= 1 && !s.pending, `the edit acknowledged: ${JSON.stringify(s)}`);
    console.log(`ok - its edit reached the server (seq ${s.seq})`);
    t.check(pa);

    // a tab that never signed in: refused, said, not synced
    const pb = await t.page(b, served.url + q);
    await t.until(pb, (s) => s.built?.checked, "b's first build");
    const t2 = Date.now();
    let note = "";
    while (Date.now() - t2 < 30000) {
      const st = await pb.evaluate(() => window.forgecad.state());
      note = `${st.status} ${st.sync?.note ?? ""}`;
      if (/sign in/.test(note)) break;
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.match(note, /sign in/, "the refusal says to sign in");
    const sb = await sync(pb);
    assert.ok(!sb?.ready, "never synced");
    console.log("ok - a tab with no sign-in is refused and told to sign in");
    console.log("hosted_cookie: all ok");
  } finally {
    await b?.close();
    web?.kill();
    srv.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

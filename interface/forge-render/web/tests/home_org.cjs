// The server's console is the app (research/hosted/HOME.md §5, §9, §10 Q2): forge-server serves
// the app's web build at /console/ (--web OUT), and /console/ opens it on Home › Organization.
// At 1400x860 and 480x800: the owner, signed in at the server's own page, finds the app's Home
// there; makes an invite (its link shown once, with its expiry in local time and the zone);
// the link, opened in a browser with no sign-in, is the invite's page in the app (the code off the
// address bar), which makes cy's account and signs in with the server's cookie; the owner's
// Members list has cy; Permissions explains; the audit log has the invite; Settings › Server shows
// the server. FORGE_WEB_SHOTS=DIR keeps a picture of each state.
//   node web/tests/home_org.cjs OUT   (OUT: web/build.sh's output; forge-server built release, or
//   FORGE_SERVER naming it)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const t = require("./lib.cjs");

const PART = `shared L = 60
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, 30))
}
base = extrude(plan, 6)
`;
const BOSS = "the owner's own long password";
const CY = "cy chose this long password";
const server = process.env.FORGE_SERVER ?? path.join(t.bins.forgecad, "../forge-server");
const SIZES = [
  [1400, 860],
  [480, 800],
];

const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const state = (p) => p.evaluate(() => window.forgecad?.state() ?? null).catch(() => null);
const home = async (p) => (await state(p))?.home ?? null;
const click = (p, name) => p.evaluate((n) => window.forgecad.fc.app_click(n, 0, false), name);
const type = (p, text) => p.evaluate((x) => window.forgecad.fc.app_type(x, false), text);
const placed = async (p, key) => ((await state(p))?.audit?.places ?? []).find(([k]) => k === key)?.[1] ?? null;
const wait = async (p, f, what, ms = 60000) => {
  const t0 = Date.now();
  let h;
  while (Date.now() - t0 < ms) {
    h = await home(p);
    if (h && f(h)) return h;
    await pause(50);
  }
  throw new Error(`timed out: ${what}: ${JSON.stringify(h)} (status: ${(await state(p))?.status})`);
};
const waitPlaced = async (p, key, what) => {
  const t0 = Date.now();
  while (Date.now() - t0 < 60000) {
    const r = await placed(p, key);
    if (r) return r;
    // an idle page draws no frame: one more, so what it draws is noted
    await p.evaluate(() => window.forgecad.fc.app_wake?.()).catch(() => {});
    await pause(50);
  }
  const all = ((await state(p))?.audit?.places ?? []).map(([k]) => k).filter((k) => !k.startsWith("side:"));
  await t.shot(`failed-${key.replace(/:/g, "_")}.png`, await t.pixels(p).catch(() => ({})));
  throw new Error(`timed out: ${what} (${key} never drawn; drawn: ${all.join(", ")})`);
};
/// A click on what is drawn as `key`, once it is drawn.
const press = async (p, key) => {
  await waitPlaced(p, key, key);
  await click(p, key);
  await pause(150);
};
/// A field clicked, then typed into.
const fill = async (p, key, text) => {
  await press(p, key);
  await type(p, text);
  await pause(150);
};
const shoot = async (p, name, w, h) => {
  await pause(400);
  console.log(`  ${t.shot(`home-org-web-${name}-${w}x${h}.png`, await t.pixels(p))}`);
};
const ready = async (p) => {
  await p.waitForFunction(() => window.forgecad?.loaded);
  await p.evaluate(() => window.forgecad.loaded);
  await p.evaluate(() => window.forgecad.fc.app_audit(true));
};

async function size(b, base, [w, h], k) {
  // the owner signs in at the server's own page (its cookie is the app's session)
  const owner = await b.newContext({ viewport: { width: 1280, height: 800 } });
  const r = await owner.request.post(`${base}/api/signin`, {
    data: { name: "boss", password: BOSS },
    headers: { Origin: base },
  });
  assert.equal(r.status(), 200, await r.text());
  // /console/ is the app, opened on Home › Organization: the same code as the desktop's
  const first = await owner.newPage();
  const resp = await first.goto(`${base}/console/`);
  assert.match(first.url(), /\/console\/\?home=org$/, "redirected to Organization");
  assert.match(resp.headers()["content-security-policy"] ?? "", /wasm-unsafe-eval/);
  await ready(first);
  await wait(first, (s) => s.active && s.section === "Org" && s.admin, "the app's Home on Organization");
  await waitPlaced(first, "home:tab", "the app's Home tab");
  await first.close();
  console.log(`ok - ${w}x${h}: /console/ is the app's Home, on Organization`);

  const p = await owner.newPage();
  p.problems = [];
  p.on("pageerror", (e) => p.problems.push(`page error: ${e.message}`));
  p.on("console", (m) => /panicked/.test(m.text()) && p.problems.push(m.text()));
  await p.goto(`${base}/console/?home=org&offscreen=${w}x${h}`);
  await ready(p);
  await wait(p, (s) => s.section === "Org" && s.org.loaded && s.org.members.includes("boss owner"), "the members");
  await shoot(p, "members", w, h);

  // an invite: its link shown once, with its expiry in local time and the zone written
  const who = `cy${k}`;
  await press(p, "org:tab:invites");
  await fill(p, "org:invite:name", who);
  await press(p, "org:invite:folder:pump");
  await press(p, "org:invite:grant_role:viewer");
  await press(p, "org:invite:grant:add");
  await press(p, "org:invite:make");
  const made = await wait(p, (s) => s.org.shown && !s.org.busy, "the invite's link");
  const link = made.org.shown;
  assert.ok(link.startsWith(`${base}/console/?home=invite#code=fgi_`), link);
  await waitPlaced(p, "org:secret:expires", "its expiry");
  await shoot(p, "invite", w, h);
  await press(p, "org:secret:done");
  console.log(`ok - ${w}x${h}: an invite's link, shown once`);

  // the link, opened where no one is signed in: the app's invite page
  const anon = await b.newContext({ viewport: { width: 1280, height: 800 } });
  const q = await anon.newPage();
  q.problems = [];
  q.on("pageerror", (e) => q.problems.push(`page error: ${e.message}`));
  await q.goto(link.replace("#", `&offscreen=${w}x${h}#`));
  await ready(q);
  await wait(q, (s) => s.invite && s.invite.has_code, "the invite's page");
  assert.ok(!q.url().includes("code="), "the code is off the address bar: " + q.url());
  await fill(q, "invite:password", CY);
  await fill(q, "invite:again", CY);
  await shoot(q, "accept", w, h);
  await press(q, "invite:join");
  const ok = await wait(q, (s) => s.invite?.made, "cy's account made");
  assert.equal(ok.invite.made, `${who} member`);
  // signed in by the server's cookie: Account is cy's
  const me = await q.evaluate(() => fetch("/api/me").then((r) => r.json()));
  assert.equal(me.name, who);
  await shoot(q, "accepted", w, h);
  await anon.close();
  console.log(`ok - ${w}x${h}: the invite accepted in the app, signed in`);

  // the owner's members now have cy; Permissions explains cy's viewer at pump
  await press(p, "org:tab:members");
  await press(p, "org:refresh");
  await wait(p, (s) => !s.org.busy && s.org.members.includes(`${who} member`), "cy a member");
  await press(p, "org:tab:why");
  await fill(p, "org:why:path", "pump/frame.fg");
  await press(p, `org:why:who:${who}`);
  await press(p, "org:why:ask");
  const why = await wait(p, (s) => s.org.why && !s.org.busy, "the explanation");
  assert.ok(why.org.why.includes(`${who} viewer`), JSON.stringify(why.org.why));
  await waitPlaced(p, `org:why:person:${who}`, "cy's reasons");
  await shoot(p, "why", w, h);
  // the audit log: the invite made and accepted, the chain holding
  await press(p, "org:tab:audit");
  await press(p, "org:refresh");
  await waitPlaced(p, "org:audit:chain", "the chain's state");
  await fill(p, "org:audit:what", "invite");
  await waitPlaced(p, "org:audit:count", "the count");
  await shoot(p, "audit", w, h);
  // Settings › Server, for the owner
  await press(p, "home:nav:settings");
  await press(p, "settings:scope:server");
  await waitPlaced(p, "settings:server:version", "the server's settings");
  await shoot(p, "settings-server", w, h);
  console.log(`ok - ${w}x${h}: members, permissions, audit and Settings › Server in the page`);
  t.check(p);
  t.check(q);
  await owner.close();
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const dir = t.tmpdir("home-org-srv");
  fs.mkdirSync(path.join(dir, "pump"));
  fs.writeFileSync(path.join(dir, "pump/frame.fg"), PART);
  const add = spawnSync(server, [dir, "user", "add", "boss", "--accounts"], {
    env: { ...process.env, FORGE_PASSWORD: BOSS },
    encoding: "utf8",
  });
  assert.equal(add.status, 0, add.stderr);
  // a free port outside Linux's ephemeral range, never one given before in this run
  const port = await t.port();
  const srv = spawn(server, [dir, "--accounts", "--port", String(port), "--web", app], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if (process.env.VERBOSE) srv.stderr.on("data", (d) => process.stderr.write(d));
  let b;
  try {
    await t.readyUrl(srv, srv.stderr, / at (ws:\/\/\S+\/sync)$/);
    // localhost: a secure context, so the browser keeps the __Host- session cookie over http
    const base = `http://localhost:${port}`;
    b = await t.browser();
    for (const [k, s] of SIZES.entries()) await size(b, base, s, k);
    console.log("home_org: all ok");
  } finally {
    await b?.close();
    srv.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

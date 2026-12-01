// Hosted phase 1, end to end (research/hosted/STATUS.md): two desktop app sessions (the
// examples/hosted_peer driver: fg::Session, the 3D Model tab's code) and one browser tab edit one
// part through one forge-server on loopback. In order:
//   - all three join and agree;
//   - three edits at once, one from each, all land;
//   - an apply-all group lands as one edit on every client;
//   - a rename race (the browser's rename held until the desktop's committed): one wins, the
//     other is told, all agree;
//   - a desktop closes and reopens (its kept client resumed) while the others edit;
//   - the server is killed and restarted at the same address while a desktop has an edit
//     pending: everyone reconnects, the edit lands;
//   - a named version is a git commit and tag in the server's folder, and each client is told;
//   - a hand edit of one desktop's file pauses that desktop (its edit kept, not shared), in the
//     UX-LEAD wording; the others go on.
// With FORGE_WEB_SHOTS=DIR, the browser's frames at the rename refusal and the version note are kept there.
//   node web/tests/hosted_e2e.cjs OUT   (OUT: web/build.sh's output; forge-server and forgecad
//   built release in the workspace, hosted_peer in forge-render's: cargo build --release
//   --example hosted_peer)
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const readline = require("node:readline");
const { spawn, execFileSync } = require("node:child_process");
const t = require("./lib.cjs");

const PART = `shared L = 60
shared W = 30
shared t = 6
param top.r = 8

sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = extrude(plan, t)
sketch top(on: base.end) {
  c = circle((L / 2, W / 2), r)
}
boss = extrude(top.c, t)
`;
const TOK = { ada: "0123456789abcdef-ada", bo: "0123456789abcdef-bo", tab: "0123456789abcdef-tab" };
const server = process.env.FORGE_SERVER ?? path.join(t.repo, "target/release/forge-server");
const peerBin = process.env.HOSTED_PEER ?? path.join(t.repo, "interface/forge-render/target/release/examples/hosted_peer");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function startServer(dir, port, origin) {
  const args = [dir, "--port", String(port), "--origin", origin];
  for (const [u, k] of Object.entries(TOK)) args.push("--user", `${u}:${k}`);
  const proc = spawn(server, args, { stdio: ["ignore", "ignore", "pipe"] });
  if (process.env.VERBOSE) proc.stderr.on("data", (d) => process.stderr.write(`server: ${d}`));
  return t.readyUrl(proc, proc.stderr, / at (ws:\/\/\S+\/sync)$/).then((ws) => ({ ws, proc }));
}

/// A desktop: its own clone of the project and its own remotes file (XDG_CONFIG_HOME).
function clone(base, name, ws, user) {
  const d = path.join(base, name);
  fs.mkdirSync(path.join(d, ".forgecad"), { recursive: true });
  fs.writeFileSync(path.join(d, "plate.fg"), PART);
  fs.writeFileSync(path.join(d, ".forgecad/remote.toml"), 'remote = "lab"\n');
  const cfg = path.join(base, `${name}-config`);
  fs.mkdirSync(path.join(cfg, "forgecad"), { recursive: true });
  fs.writeFileSync(
    path.join(cfg, "forgecad/remotes.toml"),
    `[remote.lab]\nurl = "${ws}"\ntoken = "${TOK[user]}"\nprojects = "${fs.realpathSync(d)}"\n`,
  );
  return { dir: d, cfg };
}

class Peer {
  constructor(name, c) {
    this.name = name;
    this.file = path.join(c.dir, "plate.fg");
    this.proc = spawn(peerBin, [this.file], {
      env: { ...process.env, XDG_CONFIG_HOME: c.cfg },
      stdio: ["pipe", "pipe", process.env.VERBOSE ? "inherit" : "ignore"],
    });
    this.waiting = [];
    readline.createInterface({ input: this.proc.stdout }).on("line", (l) => this.waiting.shift()?.(JSON.parse(l)));
  }
  ask(cmd) {
    return new Promise((resolve) => {
      this.waiting.push(resolve);
      this.proc.stdin.write(cmd + "\n");
    });
  }
  async do(cmd) {
    const r = await this.ask(cmd);
    if (!r.ok) throw new Error(`${this.name}: ${cmd}: ${r.error}`);
    return r;
  }
  state() {
    return this.ask("state");
  }
}

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const base = t.tmpdir("hosted-e2e");
  const srvDir = path.join(base, "server");
  fs.mkdirSync(srvDir);
  fs.writeFileSync(path.join(srvDir, "plate.fg"), PART);
  const wport = 20000 + Math.floor(Math.random() * 20000);
  const sport = 40000 + Math.floor(Math.random() * 10000);
  const origin = `http://localhost:${wport}`;
  let { ws, proc: srv } = await startServer(srvDir, sport, origin);
  const shots = process.env.FORGE_WEB_SHOTS;
  let web, b;
  const peers = [];
  try {
    const [a, c] = [new Peer("ada", clone(base, "ada", ws, "ada")), new Peer("bo", clone(base, "bo", ws, "bo"))];
    peers.push(a, c);
    // the browser: the page's own folder (it reads the part's first text from it)
    const served = await t.serve(srvDir, app, ["--port", String(wport), "--sync", ws]);
    web = served.proc;
    b = await t.browser();
    let held = null;
    const prepare = (p) =>
      p.routeWebSocket(ws, (client) => {
        const upstream = client.connectToServer();
        client.onMessage((m) => {
          const op = typeof m === "string" ? JSON.parse(m) : null;
          if (held && op?.t === "op") held.push(() => upstream.send(m));
          else upstream.send(m);
        });
      });
    const q = `?open=plate.fg&offscreen=1400x860&sync=${encodeURIComponent(ws)}&sync_token=${TOK.tab}`;
    const tab = await t.page(b, served.url + q, prepare);
    await t.until(tab, (s) => s.built?.checked, "the tab's first build");
    await t.loaded(tab);
    // the app's own next frame, drawn after the state now (FORGE_WEB_SHOTS keeps its pixels)
    const frame = async () => {
      const st = await tab.evaluate(() => window.forgecad.state());
      await t.frames(tab, st, 3);
      return t.pixels(tab);
    };
    const tabSync = () => tab.evaluate(() => window.forgecad.state().sync);
    const apply = (op) => tab.evaluate((o) => window.forgecad.fc.app_apply(JSON.stringify(o)), op);
    const setParam = (param, value) => ({ op: "SetParam", param, value: { value, dim: "Length" } });

    /// All three ready, nothing pending, at one seq with one text (at least `min`); that state.
    const agree = async (what, min = 0, who = [a, c]) => {
      const t0 = Date.now();
      let last;
      while (Date.now() - t0 < 60000) {
        const ss = [...(await Promise.all(who.map((p) => p.state()))), await tabSync()];
        last = ss;
        // (the tab's state gives its text as forge_sync::text_hash, the desktops' as `th`)
        const th = (s) => s.th ?? s.text;
        if (ss.every((s) => s && s.ready && !s.pending && s.seq >= min && s.seq === ss[0].seq && th(s) === th(ss[0])))
          return ss[0];
        await sleep(25);
      }
      throw new Error(`never agreed on ${what}: ${JSON.stringify(last.map((s) => s && { seq: s.seq, pending: s.pending, ready: s.ready, paused: s.paused, note: s.note }))}`);
    };

    const s0 = await agree("the first snapshot");
    console.log(`ok - two desktops and a browser joined at seq ${s0.seq}`);

    // three edits at once
    await Promise.all([a.do("set L 70"), c.do("set W 40"), apply(setParam("t", 9))]);
    const s1 = await agree("three edits at once", s0.seq + 3);
    assert.equal(s1.seq, s0.seq + 3);
    for (const want of ["shared L = 70", "shared W = 40", "shared t = 9"]) assert.ok(s1.text.includes(want), want);
    console.log(`ok - three concurrent edits (two desktops, one browser) all landed (seq ${s1.seq})`);

    // an apply-all group: one edit, one seq
    await a.do("group L 72 W 42");
    const s2 = await agree("the group", s1.seq + 1);
    assert.equal(s2.seq, s1.seq + 1, "a group is one edit");
    assert.ok(s2.text.includes("shared L = 72") && s2.text.includes("shared W = 42"));
    console.log(`ok - an apply-all group landed as one edit (seq ${s2.seq})`);

    // a rename race: the browser renames on the same text, its op held until ada's commits
    held = [];
    await apply({ op: "Rename", from: "boss", to: "pin" });
    for (let k = 0; k < 400 && !held.length; k++) await sleep(25);
    if (!held.length) throw new Error("the browser's rename never went out");
    await a.do("rename boss hub");
    for (let k = 0; k < 400 && (await c.state()).seq < s2.seq + 1; k++) await sleep(25);
    const release = held;
    held = null;
    release.forEach((send) => send());
    const s3 = await agree("the rename race", s2.seq + 1);
    await sleep(500);
    assert.equal(s3.seq, s2.seq + 1, "exactly one rename committed");
    assert.ok(s3.text.includes("hub = extrude") && !s3.text.includes("pin"), s3.text);
    const tabNote = (await tabSync()).note ?? "";
    assert.ok(/renamed|RenameConflict|rename/i.test(tabNote), `the browser is told: ${tabNote}`);
    console.log(`ok - a rename race: the desktop's won, the browser was told ("${tabNote}")`);
    if (shots) console.log(`  shot: ${t.shot("e2e-web-rename-refused.png", await frame())}`);

    // a desktop closes, the others edit, it opens again (its kept client resumed)
    await c.do("close");
    await Promise.all([a.do("set t 7"), apply(setParam("L", 75))]);
    await c.do("open");
    const s4 = await agree("bo's reopen", s3.seq + 2);
    assert.ok(s4.text.includes("shared t = 7") && s4.text.includes("shared L = 75"));
    console.log(`ok - a desktop closed and reopened, caught up (seq ${s4.seq})`);

    // the server killed and restarted at the same address, an edit pending meanwhile
    srv.kill("SIGKILL");
    await new Promise((r) => srv.once("exit", r));
    await a.do("set W 44");
    await apply(setParam("t", 8));
    const pend = await a.state();
    assert.ok(pend.pending >= 1, "ada's edit waits for the server");
    ({ ws, proc: srv } = await startServer(srvDir, sport, origin));
    const s5 = await agree("after the server's restart", s4.seq + 2);
    assert.ok(s5.text.includes("shared W = 44") && s5.text.includes("shared t = 8"), s5.text);
    console.log(`ok - the server was killed and restarted: everyone reconnected, the pending edits landed (seq ${s5.seq})`);

    // a named version: a git commit and tag in the server's folder; each client told
    await c.do("version release-a");
    let note = "";
    for (let k = 0; k < 400 && !/release-a/.test(note); k++) {
      await sleep(25);
      note = (await tabSync()).note ?? "";
    }
    assert.ok(/Version release-a written/.test(note), `the browser is told: ${note}`);
    const an = (await a.state()).note ?? "";
    assert.ok(/Version release-a written/.test(an), `ada is told: ${an}`);
    // forge-history's version tag (forgecad/v/DOC/N), annotated with the version's name
    const tags = execFileSync("git", ["-C", srvDir, "for-each-ref", "refs/tags", "--format=%(refname:short) %(contents:subject)"])
      .toString()
      .trim()
      .split("\n");
    const tag = tags.find((x) => x.endsWith(" release-a"))?.split(" ")[0];
    assert.ok(tag, `a tag named release-a: ${tags}`);
    const tagged = execFileSync("git", ["-C", srvDir, "show", `${tag}:plate.fg`]).toString();
    assert.equal(tagged, s5.text, "the version holds the head's text");
    const subject = execFileSync("git", ["-C", srvDir, "log", "-1", "--format=%s", tag]).toString().trim();
    console.log(`ok - a named version is a git commit ("${subject}") and tag (${tag}) in the server's folder, every client told`);
    if (shots) console.log(`  shot: ${t.shot("e2e-web-version-note.png", await frame())}`);

    // a hand edit of ada's file: ada pauses, keeps the edit, shares nothing; the others go on
    fs.writeFileSync(a.file, s5.text + "# a note made in another editor\n");
    let sa;
    for (let k = 0; k < 200; k++) {
      sa = await a.state();
      if (sa.paused) break;
      await sleep(25);
    }
    assert.ok(sa.paused && /plate\.fg changed on disk since it last synced, so your edits stay here and aren't shared/.test(sa.paused), `${sa.paused}`);
    assert.ok(sa.text.includes("# a note made in another editor"), "the hand edit is kept and shown");
    await c.do("set L 80");
    const s6 = await agree("the others after ada paused", s5.seq + 1, [c]);
    assert.ok(!s6.text.includes("another editor"), "the hand edit is not shared");
    assert.ok(fs.readFileSync(a.file, "utf8").includes("another editor"), "ada's file is not written over");
    console.log(`ok - a hand edit paused ada ("${sa.paused.slice(0, 70)}…"); the others went on (seq ${s6.seq})`);
    t.check(tab);
  } finally {
    for (const p of peers) p.proc.kill();
    await b?.close();
    srv?.kill();
    web?.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});

// The server's own page at / (docs/deploy.md, "The console"; research/hosted/HOME.md §5), driven
// in Chromium against the release forge-server: sign in (a refusal word for word, then in), the
// way into the app (here, a server with no web build: the note that the CLI is the admin), sign
// out, and a password set with a reset code. The admin screens are the app's own Organization
// (interface/forge-render/web/tests/home_org.cjs). Run from anywhere:
//
//   cargo build --release -p forge-server
//   node interface/forge-server/console/tests/console.cjs
//
// FORGE_SERVER_BIN or FORGE_SERVER (as CI and web/tests name it) names the binary (default: $CARGO_TARGET_DIR or target/, release/forge-server).
// Screenshots go to research/hosted/shots/console-*.png. Exits non-zero on the first failure.
'use strict';

const { chromium } = require('playwright');
const { spawn, execFileSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const assert = require('assert');

const REPO = path.resolve(__dirname, '../../../..');
const BIN = process.env.FORGE_SERVER_BIN || process.env.FORGE_SERVER ||
  path.join(process.env.CARGO_TARGET_DIR || path.join(REPO, 'target'), 'release', 'forge-server');
const SHOTS = path.join(REPO, 'research/hosted/shots');
const ADMIN_PW = 'violet staircase under rain';
const BO_PW = 'green kettle on the stove';
const PART = 'shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n';

function step(t) { process.stdout.write('- ' + t + '\n'); }

async function main() {
  assert.ok(fs.existsSync(BIN), 'build it first: cargo build --release -p forge-server (' + BIN + ')');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'forge-console-'));
  for (const f of ['acme/frame.fg']) {
    fs.mkdirSync(path.join(dir, path.dirname(f)), { recursive: true });
    fs.writeFileSync(path.join(dir, f), PART);
  }
  // the owner, added as the machine's operator would
  execFileSync(BIN, [dir, 'user', 'add', 'admin', '--accounts'], { env: { ...process.env, FORGE_PASSWORD: ADMIN_PW } });
  const server = spawn(BIN, [dir, '--accounts', '--port', '0'], { stdio: ['ignore', 'ignore', 'pipe'] });
  let log = '';
  const port = await new Promise((ok, no) => {
    const t = setTimeout(() => no(new Error('the server did not start: ' + log)), 15000);
    server.stderr.on('data', (d) => {
      log += d;
      const m = /at ws:\/\/127\.0\.0\.1:(\d+)\/sync/.exec(log);
      if (m) { clearTimeout(t); ok(Number(m[1])); }
    });
    server.on('exit', (c) => no(new Error('the server exited (' + c + '): ' + log)));
  });
  // localhost: a secure context, so the browser keeps the __Host- session cookie over plain HTTP
  const base = 'http://localhost:' + port + '/';
  fs.mkdirSync(SHOTS, { recursive: true });

  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1200, height: 800 }, deviceScaleFactor: 2 });
  // every CSP violation the page meets, recorded before any of its own script runs
  await ctx.addInitScript(() => {
    window.__csp = [];
    document.addEventListener('securitypolicyviolation', (e) => {
      window.__csp.push(e.violatedDirective + ' ' + e.blockedURI);
    });
  });
  const page = await ctx.newPage();
  const errors = [];
  // the deliberate refusals (a wrong password, a short one) log a failed request: those only
  let expectRefusal = false;
  page.on('console', (m) => {
    if (m.type() !== 'error' && m.type() !== 'warning') return;
    const t = m.text();
    if (expectRefusal && /status of 40[01]/.test(t)) return;
    errors.push(m.type() + ': ' + t);
  });
  page.on('pageerror', (e) => errors.push('pageerror: ' + e.message));
  const shot = async (name) => {
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.waitForTimeout(150);
    await page.screenshot({ path: path.join(SHOTS, 'console-' + name + '.png') });
  };
  const heading = (t) => page.getByRole('heading', { level: 1, name: t }).waitFor();
  const nav = page.getByRole('navigation', { name: 'Console' });

  try {
    step('sign in as the owner');
    const resp = await page.goto(base);
    const csp = resp.headers()['content-security-policy'];
    assert.ok(csp && csp.includes("script-src 'self'") && csp.includes("frame-ancestors 'none'"), 'CSP: ' + csp);
    await heading('Sign in');
    await shot('signin');
    await page.getByLabel('Name').fill('admin');
    await page.getByLabel('Password').fill('wrong password here');
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    // a refused sign-in is a 401; the message is the server's, word for word
    expectRefusal = true;
    await page.getByRole('alert').filter({ hasText: 'the name or password is wrong' }).waitFor();
    expectRefusal = false;
    await page.getByLabel('Password').fill(ADMIN_PW);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await heading('Signed in');
    // no web build here: no way into the app, and the note says what is the admin instead
    await page.getByText('The admin screens are not on this copy of the server.').waitFor();
    assert.strictEqual(await page.getByRole('navigation', { name: 'Into the app' }).count(), 0);
    // the old admin screens are gone: their addresses are this page
    for (const r of ['#/accounts', '#/teams', '#/sharing', '#/audit']) {
      await page.goto(base + r);
      await heading('Signed in');
    }
    await shot('signed-in');

    step('a reset code, made through the API, sets cy\'s password here');
    const made = await page.evaluate(() => fetch('/api/accounts', {
      method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name: 'cy' }),
    }).then((r) => r.json()));
    assert.match(made.code, /^fgr_/, 'a reset code: ' + JSON.stringify(made));

    step('sign out');
    await page.getByRole('button', { name: 'Sign out' }).click();
    await heading('Sign in');
    // the session is gone at the server too
    const me = await page.evaluate(() => fetch('/api/info').then((r) => r.json()));
    assert.strictEqual(me.me, null);
    await page.getByRole('link', { name: 'I have a reset code' }).click();
    await heading('Set a password with a reset code');
    await page.getByLabel('Reset code').fill(made.code);
    await page.getByLabel('New password').fill(BO_PW);
    await page.getByRole('button', { name: 'Set the password' }).click();
    await page.getByRole('alert').filter({ hasText: 'The password for cy is set' }).waitFor();
    await shot('reset');
    await page.getByRole('link', { name: 'Back to sign in' }).click();
    await page.getByLabel('Name').fill('cy');
    await page.getByLabel('Password').fill(BO_PW);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await heading('Signed in');
    await page.getByText('signed in to this server as cy').waitFor();

    const csp2 = await page.evaluate(() => window.__csp);
    assert.deepStrictEqual(csp2, [], 'CSP violations: ' + csp2);
    // the probe of /console/index.html (no web build: 404) is the page's own question
    const real = errors.filter((e) => !/console\/index\.html|status of 404/.test(e));
    assert.deepStrictEqual(real, [], 'console errors:\n' + real.join('\n'));
    step('all good');
  } catch (e) {
    await page.screenshot({ path: path.join(os.tmpdir(), 'console-failure.png') }).catch(() => {});
    console.error('console errors so far:\n' + errors.join('\n'));
    throw e;
  } finally {
    await browser.close();
    server.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main().catch((e) => { console.error(e); process.exit(1); });

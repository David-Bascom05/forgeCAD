// The web console, driven in Chromium against the release forge-server (docs/deploy.md, "The
// console"). Run from anywhere:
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
  for (const f of ['acme/frame.fg', 'acme/purchased/bolt.fg', 'other/notes.fg']) {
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
    await heading('My account');
    for (const t of ['My account', 'Accounts', 'Teams', 'Sharing', 'Permissions', 'Audit log', 'Release key']) {
      await nav.getByRole('link', { name: t, exact: true }).waitFor();
    }

    step('change password: the server says why a password is refused');
    expectRefusal = true;
    await page.getByLabel('Current password').fill(ADMIN_PW);
    await page.getByLabel('New password').fill('short');
    await page.getByRole('button', { name: 'Change password' }).click();
    await page.getByRole('alert').filter({ hasText: 'a password has at least' }).waitFor();
    await page.getByLabel('New password').fill('qwertyuiopasdfgh');
    await page.getByRole('button', { name: 'Change password' }).click();
    await page.getByRole('alert').filter({ hasText: 'data breaches' }).waitFor();
    expectRefusal = false;
    await page.getByLabel('Current password').fill('');
    await page.getByLabel('New password').fill('');

    step('mint a device token');
    await page.getByLabel('Device label').fill('ci-runner');
    await page.getByRole('button', { name: 'Mint a device token for me' }).click();
    await page.getByRole('region', { name: 'Device token for ci-runner' }).waitFor();
    await page.getByRole('cell', { name: 'ci-runner', exact: true }).waitFor();
    await shot('me');

    step('accounts: add bo (with a password) and cy (with a reset code)');
    await nav.getByRole('link', { name: 'Accounts' }).click();
    await heading('Accounts');
    await page.getByLabel('Name').fill('bo');
    await page.getByLabel(/^Password/).fill(BO_PW);
    await page.getByRole('button', { name: 'Add the account' }).click();
    await page.getByText('Added bo.').waitFor();
    await page.getByLabel('Name').fill('cy');
    await page.getByRole('button', { name: 'Add the account' }).click();
    await page.getByRole('region', { name: 'Reset code for cy' }).waitFor();
    const code = await page.locator('code.once').textContent();
    assert.match(code, /^fgr_/, 'a reset code: ' + code);
    await page.getByRole('button', { name: 'Disable cy' }).click();
    await page.getByRole('button', { name: 'Enable cy' }).waitFor();
    await shot('accounts');

    step('teams: make buyers, add bo');
    await nav.getByRole('link', { name: 'Teams' }).click();
    await heading('Teams');
    await page.getByLabel('Team name').fill('buyers');
    await page.getByRole('button', { name: 'Make the team' }).click();
    const team = page.getByRole('region', { name: 'Team buyers' });
    await team.waitFor();
    await team.getByLabel('Account').selectOption('bo');
    await team.getByRole('button', { name: 'Add to buyers' }).click();
    await page.getByRole('button', { name: 'Remove bo from buyers' }).waitFor();
    await shot('teams');

    step('sharing: editor for bo on acme, restrict acme/purchased, viewer for buyers there');
    await nav.getByRole('link', { name: 'Sharing' }).click();
    await heading('Sharing');
    const tree = page.getByRole('navigation', { name: 'Folders' });
    await tree.getByRole('link', { name: 'acme/', exact: true }).click();
    await page.getByRole('heading', { level: 2, name: 'acme/' }).waitFor();
    await page.getByLabel('Grant to').selectOption('account');
    await page.getByLabel('Name', { exact: true }).selectOption('bo');
    await page.getByLabel('Role').selectOption('editor');
    await page.getByRole('button', { name: 'Grant the role' }).click();
    await page.getByRole('button', { name: 'Revoke editor for bo' }).waitFor();
    await tree.getByRole('link', { name: 'purchased/' }).click();
    await page.getByRole('heading', { level: 2, name: 'acme/purchased/' }).waitFor();
    await page.getByRole('button', { name: 'Restrict this folder' }).click();
    await page.getByRole('button', { name: 'Lift the restriction' }).waitFor();
    await tree.getByRole('link', { name: /purchased\/\s*restricted/ }).waitFor();
    await page.getByText('no: cut by the restriction at acme/purchased/').waitFor();
    await page.getByLabel('Grant to').selectOption('team');
    await page.getByLabel('Name', { exact: true }).selectOption('buyers');
    await page.getByLabel('Role').selectOption('viewer');
    await page.getByRole('button', { name: 'Grant the role' }).click();
    await page.getByRole('button', { name: 'Revoke viewer for team buyers' }).waitFor();
    await shot('sharing');

    step('permissions: bo on acme/purchased/bolt.fg is a viewer through buyers; the editor grant is cut');
    await nav.getByRole('link', { name: 'Permissions' }).click();
    await heading('Permissions');
    await page.getByLabel(/^Path/).fill('acme/purchased/bolt.fg');
    await page.getByLabel('Account').selectOption('bo');
    await page.getByRole('button', { name: 'Show who can see it' }).click();
    const who = page.getByRole('table', { name: 'Who can see acme/purchased/bolt.fg' });
    await who.waitFor();
    const row = who.getByRole('row').filter({ hasText: 'bo' });
    assert.match(await row.textContent(), /viewer.*granted at acme\/purchased to the team buyers/);
    await page.getByText('Restricted at acme/purchased/').waitFor();
    const cut = page.getByRole('table', { name: 'Grants that do not reach acme/purchased/bolt.fg' });
    assert.match(await cut.textContent(), /bo.*editor.*acme/);
    await shot('permissions');

    step('audit log: the actions are there and the chain holds');
    await nav.getByRole('link', { name: 'Audit log' }).click();
    await heading('Audit log');
    await page.getByText('The hash chain holds').waitFor();
    const audit = await page.getByRole('table').textContent();
    for (const a of ['account-add', 'account-disable', 'token-mint', 'team-add', 'team-join', 'grant', 'restrict', 'signin', 'signin-failed']) {
      assert.ok(audit.includes(a), 'the audit log has ' + a);
    }
    await shot('audit');

    step('release key');
    await nav.getByRole('link', { name: 'Release key' }).click();
    await heading('Release key');
    await page.getByText('namespaces="git"').waitFor();
    await page.getByText('gpg.format=ssh').waitFor();
    await shot('release-key');

    step('sign out; sign in as bo: no admin screens');
    await page.getByRole('button', { name: 'Sign out' }).click();
    await heading('Sign in');
    await page.getByLabel('Name').fill('bo');
    await page.getByLabel('Password').fill(BO_PW);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await heading('My account');
    const links = await nav.getByRole('link').allTextContents();
    assert.deepStrictEqual(links, ['My account', 'Permissions', 'Release key'], 'bo sees ' + links);
    // a member mints their own device tokens (HOME.md §4), never another's
    assert.ok((await page.getByRole('button', { name: /Mint a device token for me/ }).count()) > 0, 'a member mints their own');
    await page.goto(base + '#/accounts');
    await heading('My account'); // not a screen for bo: back to their own
    await page.goto(base + '#/audit');
    await heading('My account');
    await nav.getByRole('link', { name: 'Permissions' }).click();
    await heading('Permissions');
    await page.getByLabel(/^Path/).fill('acme/frame.fg');
    await page.getByRole('button', { name: 'Show who can see it' }).click();
    const mine = page.getByRole('table', { name: 'Who can see acme/frame.fg' });
    assert.match(await mine.getByRole('row').filter({ hasText: 'bo' }).textContent(), /editor.*granted at acme to the account/);
    assert.strictEqual(await page.getByText('Cut by the restriction').count(), 0);
    await shot('member');

    step('sign out');
    await page.getByRole('button', { name: 'Sign out' }).click();
    await heading('Sign in');
    assert.strictEqual(await nav.getByRole('link').count(), 0, 'no screens once signed out');
    // the session is gone at the server too
    const me = await page.evaluate(() => fetch('/api/info').then((r) => r.json()));
    assert.strictEqual(me.me, null);

    const csp2 = await page.evaluate(() => window.__csp);
    assert.deepStrictEqual(csp2, [], 'CSP violations: ' + csp2);
    assert.deepStrictEqual(errors, [], 'console errors:\n' + errors.join('\n'));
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

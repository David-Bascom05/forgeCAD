// The forgeCAD server's own page (research/hosted/HOME.md §5): sign in, set a password with a
// reset code, and a link into the app. The admin screens are the app's (its web build, served at
// /console/ and opened on Home › Organization); without a web build (--no-web) the server's CLI
// (forge-server user|token ...) is the admin. Plain script, no build step; every piece of server
// text goes into the page as text (textContent), never as markup.
'use strict';

(function () {
  // ---- small helpers -------------------------------------------------------------------------

  // An element: h('p', {class: 'x'}, 'text', child, ...). Strings become text nodes.
  function h(tag, attrs) {
    var el = document.createElement(tag);
    var a = attrs || {};
    Object.keys(a).forEach(function (k) {
      var v = a[k];
      if (v === undefined || v === null || v === false) return;
      if (k === 'on') {
        Object.keys(v).forEach(function (ev) { el.addEventListener(ev, v[ev]); });
      } else if (k === 'text') {
        el.textContent = String(v);
      } else if (k === 'value') {
        el.value = v;
      } else {
        el.setAttribute(k, v === true ? '' : String(v));
      }
    });
    for (var i = 2; i < arguments.length; i++) add(el, arguments[i]);
    return el;
  }

  function add(el, c) {
    if (c === undefined || c === null || c === false) return;
    if (Array.isArray(c)) { c.forEach(function (x) { add(el, x); }); return; }
    el.appendChild(typeof c === 'string' || typeof c === 'number' ? document.createTextNode(String(c)) : c);
  }

  function clear(el) { while (el.firstChild) el.removeChild(el.firstChild); }

  var uid = 0;
  // A labelled input: returns [label, input].
  function field(label, attrs) {
    var id = 'f' + (++uid);
    var input = h('input', Object.assign({ id: id }, attrs || {}));
    return { input: input, row: h('div', { class: 'field' }, h('label', { for: id }, label), input) };
  }

  function say(text) {
    var st = document.getElementById('status');
    st.textContent = text;
    // the note goes after a while; a newer one keeps its own time
    setTimeout(function () { if (st.textContent === text) st.textContent = ''; }, 4000);
  }

  // A message box in a form: an error from the server, word for word.
  function msgBox() { return h('p', { class: 'msg', role: 'alert', hidden: true }); }
  function show(box, text, ok) {
    box.hidden = !text;
    box.textContent = text || '';
    box.className = 'msg' + (ok ? ' ok' : ' bad');
  }

  function ApiError(status, text) { this.status = status; this.message = text; }

  // One API call. Changes send JSON from this page's own origin with the session cookie.
  function api(method, path, body) {
    var init = { method: method, credentials: 'same-origin', headers: {} };
    if (method !== 'GET') {
      init.headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(body || {});
    }
    return fetch('/api/' + path, init).then(function (r) {
      return r.text().then(function (t) {
        var j = {};
        try { j = t ? JSON.parse(t) : {}; } catch (e) { j = { error: t }; }
        if (!r.ok) throw new ApiError(r.status, j.error || ('the server answered ' + r.status));
        return j;
      });
    });
  }

  // A form whose submit runs `fn` (a promise); its errors go into the form's message box.
  function form(label, children, submitText, fn) {
    var box = msgBox();
    var btn = h('button', { type: 'submit' }, submitText);
    var f = h('form', { 'aria-label': label, class: 'form' }, children, h('div', { class: 'actions' }, btn), box);
    f.addEventListener('submit', function (ev) {
      ev.preventDefault();
      btn.disabled = true;
      show(box, '');
      Promise.resolve().then(fn).then(function (okText) {
        if (okText) show(box, okText, true);
      }, function (e) {
        show(box, e.message || String(e));
      }).then(function () { btn.disabled = false; });
    });
    return f;
  }

  // A button that runs `fn`, reporting a failure in the status line and in `box` if given.
  function button(text, fn, attrs) {
    var b = h('button', Object.assign({ type: 'button' }, attrs || {}), text);
    b.addEventListener('click', function () {
      b.disabled = true;
      Promise.resolve().then(fn).catch(function (e) {
        say(e.message || String(e));
      }).then(function () { b.disabled = false; });
    });
    return b;
  }

  // ---- the session -------------------------------------------------------------------------

  var S = { info: null, me: null, app: false, noAccounts: null };

  function siteAdmin() { return S.me && (S.me.role === 'admin' || S.me.role === 'owner'); }

  // Who is signed in (no 401 when no one is), and whether the app is served at /console/.
  function boot() {
    var info = api('GET', 'info').then(function (i) {
      S.info = i; S.me = i.me || null; S.noAccounts = null;
    }, function (e) {
      S.info = null; S.me = null;
      S.noAccounts = e.status === 404 ? e.message : null;
      if (!S.noAccounts) say(e.message);
    });
    var app = fetch('/console/index.html', { credentials: 'same-origin' }).then(function (r) {
      S.app = r.ok;
    }, function () { S.app = false; });
    return Promise.all([info, app]);
  }

  function frame() {
    var who = document.getElementById('who');
    clear(document.getElementById('nav'));
    clear(who);
    if (S.me) add(who, [h('span', null, S.me.name + ' (' + S.me.role + ')'), ' ', button('Sign out', signOut, { class: 'quiet' })]);
  }

  function go(hash) {
    if (location.hash === hash) route(); else location.hash = hash;
  }

  function signOut() {
    return api('POST', 'signout').catch(function () {}).then(function () {
      S.me = null;
      say('You are signed out.');
      go('#/signin');
    });
  }

  function page(title, intro) {
    var v = document.getElementById('view');
    clear(v);
    document.title = title + ' - forgeCAD server';
    v.appendChild(h('h1', { tabindex: '-1', id: 'title' }, title));
    if (intro) v.appendChild(h('p', { class: 'intro' }, intro));
    return v;
  }

  // ---- WebAuthn (passkeys) -------------------------------------------------------------------

  function unb64(s) {
    s = s.replace(/-/g, '+').replace(/_/g, '/');
    while (s.length % 4) s += '=';
    var b = atob(s);
    var out = new Uint8Array(b.length);
    for (var i = 0; i < b.length; i++) out[i] = b.charCodeAt(i);
    return out.buffer;
  }

  function b64(buf) {
    var b = new Uint8Array(buf);
    var s = '';
    for (var i = 0; i < b.length; i++) s += String.fromCharCode(b[i]);
    return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }

  function passkeysHere() {
    return !!(S.info && S.info.passkeys && window.PublicKeyCredential && navigator.credentials);
  }

  function passkeySignIn() {
    return api('POST', 'passkeys/signin/begin').then(function (o) {
      return navigator.credentials.get({ publicKey: {
        challenge: unb64(o.challenge), rpId: o.rpId, userVerification: o.userVerification, timeout: o.timeout
      } });
    }).then(function (c) {
      if (!c) throw new Error('No passkey was chosen.');
      return api('POST', 'passkeys/signin/finish', {
        id: b64(c.rawId),
        clientDataJSON: b64(c.response.clientDataJSON),
        authenticatorData: b64(c.response.authenticatorData),
        signature: b64(c.response.signature)
      });
    });
  }

  // ---- screens ---------------------------------------------------------------------------------

  function signInScreen() {
    var v = page('Sign in', 'Sign in with your account on this server.');
    var name = field('Name', { name: 'name', autocomplete: 'username', required: true });
    var pw = field('Password', { name: 'password', type: 'password', autocomplete: 'current-password', required: true });
    v.appendChild(form('Sign in', [name.row, pw.row], 'Sign in', function () {
      return api('POST', 'signin', { name: name.input.value, password: pw.input.value }).then(signedIn);
    }));
    if (passkeysHere()) {
      var box = msgBox();
      v.appendChild(h('div', { class: 'form' },
        h('p', null, 'Or use a passkey saved on this device.'),
        button('Sign in with a passkey', function () {
          show(box, '');
          return passkeySignIn().then(signedIn, function (e) { show(box, e.message || String(e)); });
        }), box));
    }
    v.appendChild(h('p', null, h('a', { href: '#/reset' }, 'I have a reset code')));
    name.input.focus();
  }

  function resetScreen() {
    var v = page('Set a password with a reset code', 'An owner or admin gives you a one-time code. It works for one hour.');
    var code = field('Reset code', { name: 'code', autocomplete: 'one-time-code', required: true });
    var pw = field('New password', { name: 'password', type: 'password', autocomplete: 'new-password', required: true });
    v.appendChild(form('Reset password', [code.row, pw.row], 'Set the password', function () {
      return api('POST', 'reset', { code: code.input.value.trim(), password: pw.input.value }).then(function (r) {
        return 'The password for ' + r.name + ' is set. Sign in with it now.';
      });
    }));
    v.appendChild(h('p', null, h('a', { href: '#/signin' }, 'Back to sign in')));
  }

  function signedIn() {
    return boot().then(function () {
      say('You are signed in as ' + S.me.name + '.');
      go('#/app');
    });
  }

  // Signed in: the way into the app, where documents, the account and the organization are.
  function appScreen() {
    var v = page('Signed in', 'You are signed in to this server as ' + S.me.name + '.');
    if (!S.app) {
      // in words; the flags and paths only in the small print
      v.appendChild(h('div', { class: 'note', role: 'note', 'aria-label': 'The admin screens' },
        h('p', null, h('strong', null, 'The admin screens are not on this copy of the server.')),
        h('p', null, 'It was installed without its web build, so it cannot show the app in a browser here. ' +
          'To manage people, teams and sharing from a browser, install the server with its web build: ' +
          'the release package, or the install script in the source. ' +
          'Until then, use the ForgeCAD desktop app (Home › Organization) or the forgecad command line.'),
        h('p', { class: 'small muted', title: 'forge-server serves <exe dir>/../share/forgecad/web at /console/; --web DIR names another folder; --no-web turns it off' },
          'For the server\'s operator: deploy/install.sh puts the web build in share/forgecad/web beside the binary.')));
      return;
    }
    var links = [['documents', 'Open ForgeCAD'], ['account', 'Your account']];
    if (S.info && (S.info.shares || siteAdmin())) links.push(['org', 'Organization']);
    v.appendChild(h('nav', { 'aria-label': 'Into the app', class: 'into' }, h('ul', null, links.map(function (l) {
      return h('li', null, h('a', { href: '/console/?home=' + l[0], class: 'button' }, l[1]));
    }))));
  }

  function noAccountsScreen(text) {
    var v = page('No accounts', text);
    v.appendChild(h('p', null, 'Start the server with --accounts (or --db URL) and add the owner with: forge-server DIR user add NAME --accounts'));
  }

  function route() {
    var r = location.hash.replace(/^#\/?/, '');
    frame();
    if (!S.me) {
      if (S.noAccounts) return noAccountsScreen(S.noAccounts);
      return r === 'reset' ? resetScreen() : signInScreen();
    }
    appScreen();
    var t = document.getElementById('title');
    if (t && document.activeElement === document.body) t.focus();
  }

  window.addEventListener('hashchange', function () { boot().then(route); });
  boot().then(route);
})();

// The forgeCAD server console: one page over the JSON API (/api/). Plain script, no build step.
// Every piece of server text goes into the page as text (textContent), never as markup. The page
// hides controls an account cannot use; the server checks every change regardless.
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

  function select(label, options, attrs) {
    var id = 'f' + (++uid);
    var s = h('select', Object.assign({ id: id }, attrs || {}));
    options.forEach(function (o) {
      var v = Array.isArray(o) ? o[0] : o;
      var t = Array.isArray(o) ? o[1] : o;
      s.appendChild(h('option', { value: v }, t));
    });
    return { input: s, row: h('div', { class: 'field' }, h('label', { for: id }, label), s) };
  }

  function when(s) {
    if (!s) return '';
    var d = new Date(s * 1000);
    return d.toISOString().slice(0, 16).replace('T', ' ') + ' UTC';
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

  function table(head, rows, caption) {
    return h('table', null,
      caption ? h('caption', null, caption) : null,
      h('thead', null, h('tr', null, head.map(function (c) { return h('th', { scope: 'col' }, c); }))),
      h('tbody', null, rows.map(function (r) {
        return h('tr', null, r.map(function (c) { return h('td', null, c); }));
      })));
  }

  // The once-shown secret (a token or a reset code), with what to do with it.
  function secret(title, value, note) {
    return h('div', { class: 'secret', role: 'region', 'aria-label': title },
      h('p', null, h('strong', null, title)),
      h('code', { class: 'once', tabindex: '0' }, value),
      h('p', { class: 'muted' }, note));
  }

  // ---- the session and what this account may do ----------------------------------------------

  var S = { info: null, me: null, share: null, myId: null };

  var RANK = { viewer: 1, commenter: 2, editor: 3, admin: 4 };

  function siteAdmin() { return S.me && (S.me.role === 'admin' || S.me.role === 'owner'); }

  function contains(scope, path) {
    return scope === '' || path === scope || path.indexOf(scope + '/') === 0;
  }

  // The innermost restricted scope containing `path` (as the server's Model::fence).
  function fence(m, path) {
    var best = null;
    m.restricted.forEach(function (r) {
      if (contains(r, path) && (best === null || r.length > best.length)) best = r;
    });
    return best;
  }

  // This account's role on `path` from the sharing model (as the server's Model::role), for
  // showing or hiding controls only.
  function myRole(path) {
    if (siteAdmin()) return 'admin';
    var m = S.share;
    if (!m || S.myId === null) return null;
    var f = fence(m, path);
    var best = null;
    m.grants.forEach(function (g) {
      if (!contains(g.scope, path)) return;
      if (f !== null && !contains(f, g.scope)) return;
      var mine = g.kind === 'account' ? g.who === S.myId : m.teams.some(function (t) {
        return t.id === g.who && t.members.indexOf(S.myId) >= 0;
      });
      if (mine && (best === null || RANK[g.role] > RANK[best])) best = g.role;
    });
    return best;
  }

  function orgAdmin() { return myRole('') === 'admin'; }

  function loadSharing() {
    if (!S.info || !S.info.shares) { S.share = null; S.myId = null; return Promise.resolve(); }
    return api('GET', 'sharing').then(function (m) {
      S.share = m;
      var me = m.accounts.filter(function (a) { return a.name === S.me.name; })[0];
      S.myId = me ? me.id : null;
    }, function () { S.share = null; S.myId = null; });
  }

  function accountName(id) {
    var a = S.share && S.share.accounts.filter(function (x) { return x.id === id; })[0];
    return a ? a.name : 'account ' + id;
  }

  function teamName(id) {
    var t = S.share && S.share.teams.filter(function (x) { return x.id === id; })[0];
    return t ? t.name : 'team ' + id;
  }

  // ---- the frame: navigation and who is signed in ------------------------------------------

  var SCREENS = [
    { route: 'me', title: 'My account', show: function () { return true; } },
    { route: 'accounts', title: 'Accounts', show: siteAdmin },
    { route: 'teams', title: 'Teams', show: function () { return !!S.share && orgAdmin(); } },
    { route: 'sharing', title: 'Sharing', show: function () { return !!S.share; } },
    { route: 'permissions', title: 'Permissions', show: function () { return !!(S.info && S.info.sharing); } },
    { route: 'audit', title: 'Audit log', show: function () { return !!S.share && orgAdmin(); } },
    { route: 'release-key', title: 'Release key', show: function () { return true; } }
  ];

  function frame(route) {
    var nav = document.getElementById('nav');
    var who = document.getElementById('who');
    clear(nav);
    clear(who);
    if (!S.me) return;
    var ul = h('ul');
    SCREENS.forEach(function (s) {
      if (!s.show()) return;
      ul.appendChild(h('li', null, h('a', { href: '#/' + s.route, 'aria-current': s.route === route ? 'page' : null }, s.title)));
    });
    nav.appendChild(ul);
    add(who, [h('span', null, S.me.name + ' (' + S.me.role + ')'), ' ', button('Sign out', signOut, { class: 'quiet' })]);
  }

  // Go to a screen (the hashchange renders it; the same hash renders again here).
  function go(hash) {
    if (location.hash === hash) route(); else location.hash = hash;
  }

  function signOut() {
    return api('POST', 'signout').catch(function () {}).then(function () {
      S.me = null; S.share = null; S.myId = null;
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

  function section(v, title) {
    var s = h('section', { 'aria-label': title }, h('h2', null, title));
    v.appendChild(s);
    return s;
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

  function passkeyAdd(label) {
    return api('POST', 'passkeys/register/begin').then(function (o) {
      var pk = Object.assign({}, o, {
        challenge: unb64(o.challenge),
        user: Object.assign({}, o.user, { id: unb64(o.user.id) }),
        excludeCredentials: (o.excludeCredentials || []).map(function (c) { return { type: c.type, id: unb64(c.id) }; })
      });
      return navigator.credentials.create({ publicKey: pk });
    }).then(function (c) {
      if (!c) throw new Error('No passkey was made.');
      return api('POST', 'passkeys/register/finish', {
        clientDataJSON: b64(c.response.clientDataJSON),
        attestationObject: b64(c.response.attestationObject),
        label: label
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
      go('#/me');
    });
  }

  function meScreen() {
    var v = page('My account');
    var acc = section(v, 'Account');
    acc.appendChild(h('dl', { class: 'facts' },
      h('dt', null, 'Name'), h('dd', null, S.me.name),
      h('dt', null, 'Site role'), h('dd', null, S.me.role),
      h('dt', null, 'Signed in with'), h('dd', null, S.me.via === 'session' ? 'a browser session (12 h)' : 'a device token')));

    var pwS = section(v, 'Change password');
    pwS.appendChild(h('p', { class: 'muted' }, 'Use a long passphrase. The server refuses short ones and ones from data breaches.'));
    var old = field('Current password', { type: 'password', autocomplete: 'current-password', required: true });
    var nw = field('New password', { type: 'password', autocomplete: 'new-password', required: true });
    pwS.appendChild(form('Change password', [old.row, nw.row], 'Change password', function () {
      return api('POST', 'password', { old: old.input.value, new: nw.input.value }).then(function () {
        old.input.value = ''; nw.input.value = '';
        return 'Your password is changed.';
      });
    }));

    var tS = section(v, 'Sessions and device tokens');
    var tHold = h('div');
    tS.appendChild(tHold);
    function loadTokens() {
      return api('GET', 'accounts/' + encodeURIComponent(S.me.name) + '/tokens').then(function (r) {
        clear(tHold);
        if (!r.tokens.length) { tHold.appendChild(h('p', null, 'None.')); return; }
        tHold.appendChild(table(['Kind', 'Label', 'From', 'Made', 'Ends', 'Last used', ''], r.tokens.map(function (t) {
          return [t.kind + (t.this ? ' (this one)' : ''), t.label, t.address || '', when(t.created), t.expires ? when(t.expires) : 'never',
            when(t.last_used || t.last_seen),
            button('Revoke', function () {
              return api('POST', 'accounts/' + encodeURIComponent(S.me.name) + '/tokens/' + t.id + '/revoke').then(function () {
                if (t.this) return signOut();
                say('The ' + t.kind + ' ' + t.label + ' is revoked.');
                return loadTokens();
              });
            }, { 'aria-label': 'Revoke ' + t.kind + ' ' + t.label })];
        }), 'Your sessions and device tokens'));
      }, function (e) { clear(tHold); tHold.appendChild(h('p', { class: 'msg bad' }, e.message)); });
    }
    loadTokens();
    // every account mints its own device tokens (an owner or admin also mints others')
    {
      var out = h('div');
      var label = field('Device label', { required: true, placeholder: 'laptop' });
      var days = field('Days it works (empty: until revoked)', { type: 'number', min: '1' });
      tS.appendChild(form('Mint a device token', [label.row, days.row], 'Mint a device token for me', function () {
        var b = { label: label.input.value };
        if (days.input.value) b.days = Number(days.input.value);
        return api('POST', 'accounts/' + encodeURIComponent(S.me.name) + '/tokens', b).then(function (r) {
          clear(out);
          out.appendChild(secret('Device token for ' + b.label, r.token, 'It is shown once. Put it in the device now; it signs in as you.'));
          return loadTokens();
        });
      }));
      tS.appendChild(out);
    }

    var pS = section(v, 'Passkeys');
    var pHold = h('div');
    pS.appendChild(pHold);
    function loadKeys() {
      return api('GET', 'passkeys').then(function (r) {
        clear(pHold);
        if (!r.passkeys.length) { pHold.appendChild(h('p', null, 'No passkeys.')); return; }
        pHold.appendChild(table(['Label', 'Added', ''], r.passkeys.map(function (k) {
          return [k.label, when(k.created), button('Remove', function () {
            return api('POST', 'passkeys/' + k.id + '/remove').then(function () {
              say('The passkey ' + k.label + ' is removed.');
              return loadKeys();
            });
          }, { 'aria-label': 'Remove passkey ' + k.label })];
        }), 'Your passkeys'));
      });
    }
    loadKeys();
    if (passkeysHere()) {
      var pl = field('Passkey label', { required: true, placeholder: 'this laptop' });
      pS.appendChild(form('Add a passkey', [pl.row], 'Add a passkey', function () {
        return passkeyAdd(pl.input.value).then(function () { loadKeys(); return 'The passkey is added.'; });
      }));
    } else {
      pS.appendChild(h('p', { class: 'muted' }, S.info && !S.info.passkeys
        ? 'This server is not set up for passkeys (it needs its --origin).'
        : 'This browser cannot make passkeys.'));
    }
  }

  function accountsScreen() {
    var v = page('Accounts', 'Everyone with an account on this server. Only owners and admins see this page.');
    var hold = h('div');
    var out = h('div');
    function load() {
      return api('GET', 'accounts').then(function (r) {
        clear(hold);
        hold.appendChild(table(['Name', 'Site role', 'State', 'Password', ''], r.accounts.map(function (a) {
          var mine = a.name === S.me.name;
          return [a.name, a.role, a.disabled ? 'disabled' : 'active', a.has_password ? 'set' : 'not set',
            h('span', { class: 'row-actions' },
              mine ? null : button(a.disabled ? 'Enable' : 'Disable', function () {
                return api('POST', 'accounts/' + encodeURIComponent(a.name) + '/disabled', { disabled: !a.disabled }).then(function () {
                  say(a.name + ' is ' + (a.disabled ? 'enabled' : 'disabled') + '.');
                  return load();
                });
              }, { 'aria-label': (a.disabled ? 'Enable ' : 'Disable ') + a.name }),
              mine ? null : button('Make a reset code', function () {
                return api('POST', 'accounts/' + encodeURIComponent(a.name) + '/reset').then(function (x) {
                  clear(out);
                  out.appendChild(secret('Reset code for ' + a.name, x.code,
                    'It works once, for one hour. Give it to ' + a.name + ' in person or by your own channel; they set a password with it at "I have a reset code".'));
                  out.querySelector('code').focus();
                });
              }, { 'aria-label': 'Make a reset code for ' + a.name }))];
        }), 'Accounts'));
      }, function (e) { clear(hold); hold.appendChild(h('p', { class: 'msg bad' }, e.message)); });
    }
    v.appendChild(hold);
    v.appendChild(out);
    load();
    var s = section(v, 'Add an account');
    var name = field('Name', { required: true, autocomplete: 'off' });
    var roles = S.me.role === 'owner' ? ['member', 'admin', 'owner'] : ['member'];
    var role = select('Site role', roles);
    var pw = field('Password (empty: make a reset code instead)', { type: 'password', autocomplete: 'new-password' });
    s.appendChild(form('Add an account', [name.row, role.row, pw.row], 'Add the account', function () {
      var b = { name: name.input.value, role: role.input.value };
      if (pw.input.value) b.password = pw.input.value;
      return api('POST', 'accounts', b).then(function (r) {
        clear(out);
        if (r.code) out.appendChild(secret('Reset code for ' + r.name, r.code,
          'The account has no password yet. Give ' + r.name + ' this code; it works once, for one hour.'));
        name.input.value = ''; pw.input.value = '';
        return load().then(function () { return 'Added ' + r.name + '.'; });
      });
    }));
  }

  function teamsScreen() {
    var v = page('Teams', 'Grant a role to a team and it reaches every member. Membership is set here only.');
    var hold = h('div');
    v.appendChild(hold);
    function render() {
      clear(hold);
      var m = S.share;
      if (!m.teams.length) hold.appendChild(h('p', null, 'No teams yet.'));
      m.teams.forEach(function (t) {
        var s = h('section', { class: 'card', 'aria-label': 'Team ' + t.name }, h('h2', null, t.name));
        var members = t.members.map(accountName);
        s.appendChild(members.length ? h('ul', { class: 'members' }, t.members.map(function (id) {
          var n = accountName(id);
          return h('li', null, n, ' ', button('Remove', function () {
            return api('POST', 'teams/' + t.id + '/members', { name: n, member: false }).then(reload);
          }, { class: 'quiet', 'aria-label': 'Remove ' + n + ' from ' + t.name }));
        })) : h('p', { class: 'muted' }, 'No members.'));
        var others = m.accounts.filter(function (a) { return t.members.indexOf(a.id) < 0; });
        if (others.length) {
          var who = select('Account', others.map(function (a) { return a.name; }));
          s.appendChild(form('Add a member to ' + t.name, [who.row], 'Add to ' + t.name, function () {
            return api('POST', 'teams/' + t.id + '/members', { name: who.input.value, member: true }).then(reload);
          }));
        }
        s.appendChild(h('div', { class: 'actions' }, button('Delete team ' + t.name, function () {
          return api('POST', 'teams/' + t.id + '/remove').then(reload);
        }, { class: 'danger' })));
        hold.appendChild(s);
      });
    }
    function reload() { return loadSharing().then(render); }
    render();
    var s = section(v, 'Make a team');
    var name = field('Team name', { required: true, autocomplete: 'off' });
    s.appendChild(form('Make a team', [name.row], 'Make the team', function () {
      var n = name.input.value;
      return api('POST', 'teams', { name: n }).then(function () {
        name.input.value = '';
        return reload().then(function () { return 'Made the team ' + n + '.'; });
      });
    }));
  }

  // The folders (and documents) of the file list as a tree.
  function tree(paths) {
    var root = { name: '', path: '', dirs: {}, docs: [] };
    paths.forEach(function (p) {
      var parts = p.split('/');
      var n = root;
      for (var i = 0; i < parts.length - 1; i++) {
        var path = parts.slice(0, i + 1).join('/');
        n = n.dirs[parts[i]] || (n.dirs[parts[i]] = { name: parts[i], path: path, dirs: {}, docs: [] });
      }
      n.docs.push(p);
    });
    return root;
  }

  function folders(t, out) {
    out = out || [];
    out.push(t.path);
    Object.keys(t.dirs).sort().forEach(function (k) { folders(t.dirs[k], out); });
    return out;
  }

  function sharingScreen(args) {
    var v = page('Sharing', 'Pick a folder to see its grants. A grant reaches every document below it, unless a restricted folder stops it.');
    var wrap = h('div', { class: 'split' });
    var left = h('nav', { 'aria-label': 'Folders', class: 'tree' });
    var right = h('div', { class: 'detail' });
    wrap.appendChild(left); wrap.appendChild(right);
    v.appendChild(wrap);
    var files = [];
    var current = args.path || '';

    function treeView(n) {
      var m = S.share;
      var restricted = m.restricted.indexOf(n.path) >= 0;
      var label = n.path === '' ? 'Whole server' : n.name + '/';
      var li = h('li', null,
        h('a', { href: '#/sharing?path=' + encodeURIComponent(n.path), class: 'folder', 'aria-current': n.path === current ? 'true' : null },
          label, restricted ? h('span', { class: 'badge', title: 'Restricted: grants made above it do not reach in' }, 'restricted') : null));
      var kids = Object.keys(n.dirs).sort();
      if (kids.length || n.docs.length) {
        li.appendChild(h('ul', null,
          kids.map(function (k) { return treeView(n.dirs[k]); }),
          n.docs.map(function (d) {
            return h('li', null, h('a', { href: '#/permissions?path=' + encodeURIComponent(d), class: 'doc', title: 'Who can see ' + d }, d.split('/').pop()));
          })));
      }
      return li;
    }

    function detail() {
      var m = S.share;
      clear(right);
      var restricted = m.restricted.indexOf(current) >= 0;
      var admin = myRole(current) === 'admin';
      right.appendChild(h('h2', null, current === '' ? 'Whole server' : current + '/'));
      var f = fence(m, current);
      if (restricted) {
        right.appendChild(h('p', { class: 'note restricted' }, 'This folder is restricted. Grants made above it do not reach in; only grants here or below count.'));
      } else if (f !== null) {
        right.appendChild(h('p', { class: 'note' }, 'Inside the restricted folder ' + f + '/.'));
      }
      var parent = current.indexOf('/') >= 0 ? current.slice(0, current.lastIndexOf('/')) : '';
      if (current !== '' && myRole(parent) === 'admin') {
        right.appendChild(h('div', { class: 'actions' }, button(restricted ? 'Lift the restriction' : 'Restrict this folder', function () {
          return api('POST', 'sharing/restrict', { scope: current, restricted: !restricted }).then(function () {
            say(current + (restricted ? ' is no longer restricted.' : ' is restricted.'));
            return reload();
          });
        })));
      }
      var here = m.grants.filter(function (g) { return g.scope === current; });
      right.appendChild(h('h3', null, 'Grants here'));
      right.appendChild(here.length ? table(['Who', 'Role', ''], here.map(function (g) {
        var who = g.kind === 'team' ? 'team ' + teamName(g.who) : accountName(g.who);
        return [who, g.role, admin ? button('Revoke', function () {
          return api('POST', 'sharing/grants/' + g.id + '/revoke').then(function () {
            say('Revoked ' + g.role + ' for ' + who + '.');
            return reload();
          });
        }, { 'aria-label': 'Revoke ' + g.role + ' for ' + who }) : ''];
      }), 'Grants at ' + (current || 'the whole server')) : h('p', { class: 'muted' }, 'No grants here.'));
      var above = m.grants.filter(function (g) { return g.scope !== current && contains(g.scope, current); });
      if (above.length) {
        right.appendChild(h('h3', null, 'Grants from above'));
        right.appendChild(table(['Who', 'Role', 'Made at', 'Reaches here'], above.map(function (g) {
          var cut = f !== null && !contains(f, g.scope);
          return [g.kind === 'team' ? 'team ' + teamName(g.who) : accountName(g.who), g.role, g.scope || 'whole server',
            cut ? h('span', { class: 'cutnote' }, 'no: cut by the restriction at ' + f + '/') : 'yes'];
        }), 'Grants made above ' + (current || 'the whole server')));
      }
      if (admin) {
        var kind = select('Grant to', [['account', 'an account'], ['team', 'a team']]);
        var whoSel = select('Name', []);
        function fill() {
          clear(whoSel.input);
          var names = kind.input.value === 'team' ? m.teams.map(function (t) { return t.name; }) : m.accounts.map(function (a) { return a.name; });
          names.forEach(function (n) { whoSel.input.appendChild(h('option', { value: n }, n)); });
        }
        kind.input.addEventListener('change', fill);
        fill();
        var role = select('Role', ['viewer', 'commenter', 'editor', 'admin']);
        right.appendChild(h('h3', null, 'Add a grant'));
        right.appendChild(form('Add a grant', [kind.row, whoSel.row, role.row], 'Grant the role', function () {
          var b = { scope: current, kind: kind.input.value, name: whoSel.input.value, role: role.input.value };
          return api('POST', 'sharing/grants', b).then(function () {
            say('Granted ' + b.role + ' on ' + (current || 'the whole server') + ' to ' + b.name + '.');
            return reload();
          });
        }));
      }
      right.appendChild(h('p', null, h('a', { href: '#/permissions?path=' + encodeURIComponent(current) }, 'See who can see ' + (current || 'the whole server') + ' and why')));
    }

    function render() {
      clear(left);
      left.appendChild(h('ul', { class: 'root' }, treeView(tree(files))));
      detail();
    }
    function reload() { return loadSharing().then(render); }
    api('GET', 'files').then(function (r) {
      files = r.files.map(function (f) { return f.path; });
      render();
    }, function (e) { right.appendChild(h('p', { class: 'msg bad' }, e.message)); });
  }

  function permissionsScreen(args) {
    var v = page('Permissions', 'Who can see a path, with what role, and why.');
    var path = field('Path (a folder or a document; empty: the whole server)', { list: 'paths', autocomplete: 'off', value: args.path || '' });
    var dl = h('datalist', { id: 'paths' });
    var people = S.share ? [['', 'everyone']].concat(S.share.accounts.map(function (a) { return [a.name, a.name]; })) : null;
    var acct = people ? select('Account', people) : field('Account (empty: everyone)', { autocomplete: 'off' });
    if (args.who) acct.input.value = args.who;
    var out = h('div', { class: 'why', 'aria-live': 'polite' });
    v.appendChild(form('Show permissions', [path.row, acct.row, dl], 'Show who can see it', function () {
      var p = path.input.value.trim().replace(/^\/+|\/+$/g, '');
      return api('GET', 'why?path=' + encodeURIComponent(p)).then(function (r) { result(r, acct.input.value.trim()); });
    }));
    v.appendChild(out);
    api('GET', 'files').then(function (r) {
      var all = folders(tree(r.files.map(function (f) { return f.path; }))).filter(Boolean)
        .concat(r.files.map(function (f) { return f.path; }));
      all.forEach(function (p) { dl.appendChild(h('option', { value: p })); });
    }, function () {});

    function reason(b) {
      if (b.site) return b.role + ': a site owner or admin, everywhere';
      var at = b.scope === '' ? 'the whole server' : b.scope;
      return b.role + ': granted at ' + at + (b.team ? ' to the team ' + b.team : ' to the account');
    }

    function result(r, only) {
      clear(out);
      var place = r.path === '' ? 'the whole server' : r.path;
      out.appendChild(h('h2', null, place));
      if (r.restricted_at !== null && r.restricted_at !== undefined) {
        out.appendChild(h('p', { class: 'note restricted' }, 'Restricted at ' + r.restricted_at + '/: grants made above it do not reach here.'));
      }
      var rows = r.people.filter(function (p) { return !only || p.name.toLowerCase() === only.toLowerCase(); });
      if (only && !rows.length) {
        out.appendChild(h('p', { class: 'verdict' }, only + ' cannot see ' + place + '.'));
      } else if (!rows.length) {
        out.appendChild(h('p', null, 'No one can see it.'));
      } else {
        out.appendChild(table(['Account', 'Effective role', 'Because'], rows.map(function (p) {
          return [p.name, h('strong', null, p.role), h('ul', { class: 'reasons' }, p.because.map(function (b) { return h('li', null, reason(b)); }))];
        }), 'Who can see ' + place));
      }
      if (r.cut && r.cut.length) {
        var cut = r.cut.filter(function (c) {
          if (!only) return true;
          if (c.kind === 'account') return c.name.toLowerCase() === only.toLowerCase();
          var t = S.share && S.share.teams.filter(function (x) { return x.name === c.name; })[0];
          return !t || t.members.some(function (id) { return accountName(id).toLowerCase() === only.toLowerCase(); });
        });
        if (cut.length) {
          out.appendChild(h('h3', null, 'Cut by the restriction at ' + r.restricted_at + '/'));
          out.appendChild(table(['Who', 'Role', 'Made at'], cut.map(function (c) {
            return [(c.kind === 'team' ? 'team ' : '') + c.name, h('span', { class: 'cut' }, c.role), c.scope || 'whole server'];
          }), 'Grants that do not reach ' + place));
        }
      }
    }
    if (args.path !== undefined) {
      api('GET', 'why?path=' + encodeURIComponent(args.path)).then(function (r) { result(r, acct.input.value.trim()); },
        function (e) { out.appendChild(h('p', { class: 'msg bad' }, e.message)); });
    }
  }

  function auditScreen() {
    var v = page('Audit log', 'Every sign-in, account change and sharing change, newest first. Each record carries the hash of the one before it.');
    var chain = h('p', { class: 'chain' });
    var hold = h('div');
    var nav = h('div', { class: 'actions pager' });
    v.appendChild(chain); v.appendChild(hold); v.appendChild(nav);
    var all = [];
    var PAGE = 50;
    var at = 0;
    function load(after) {
      return api('GET', 'audit?after=' + after).then(function (r) {
        all = all.concat(r.records);
        chain.className = 'chain ' + (r.chain_ok ? 'good' : 'bad');
        chain.textContent = r.chain_ok
          ? 'The hash chain holds: no record has been changed or removed.'
          : 'The hash chain is broken: a record was changed or removed. Check the server\'s audit file.';
        if (r.records.length === 500) return load(r.records[r.records.length - 1].seq);
      });
    }
    function render() {
      clear(hold); clear(nav);
      var rows = all.slice().reverse().slice(at, at + PAGE);
      hold.appendChild(table(['#', 'When', 'Who', 'Did', 'To', 'Detail'], rows.map(function (a) {
        return [String(a.seq), when(a.at), a.actor, a.action, a.target || '(whole server)', a.detail];
      }), 'Audit records ' + (all.length ? (at + 1) + '-' + Math.min(at + PAGE, all.length) + ' of ' + all.length : '')));
      if (at > 0) nav.appendChild(button('Newer records', function () { at = Math.max(0, at - PAGE); render(); }));
      if (at + PAGE < all.length) nav.appendChild(button('Older records', function () { at += PAGE; render(); }));
    }
    load(0).then(render, function (e) { hold.appendChild(h('p', { class: 'msg bad' }, e.message)); });
  }

  function releaseKeyScreen() {
    var v = page('Release key', 'This server signs its release tags with this key.');
    var hold = h('div');
    v.appendChild(hold);
    api('GET', 'release-key').then(function (r) {
      hold.appendChild(h('p', null, 'The line for git\'s allowed-signers file:'));
      hold.appendChild(h('pre', { class: 'line', tabindex: '0' }, h('code', null, r.allowed_signers)));
      if (navigator.clipboard) {
        hold.appendChild(h('div', { class: 'actions' }, button('Copy the line', function () {
          return navigator.clipboard.writeText(r.allowed_signers).then(function () { say('Copied.'); });
        })));
      }
      hold.appendChild(h('p', { class: 'muted' },
        'Save it to a file, then check a tag with: git -c gpg.format=ssh -c gpg.ssh.allowedSignersFile=FILE verify-tag TAG'));
    }, function (e) { hold.appendChild(h('p', { class: 'msg bad' }, e.message)); });
  }

  function noAccountsScreen(text) {
    var v = page('No accounts', text);
    v.appendChild(h('p', null, 'Start the server with --accounts (or --db URL) and add the owner with: forge-server DIR user add NAME --accounts'));
  }

  // ---- the router ------------------------------------------------------------------------------

  var ROUTES = {
    me: meScreen, accounts: accountsScreen, teams: teamsScreen, sharing: sharingScreen,
    permissions: permissionsScreen, audit: auditScreen, 'release-key': releaseKeyScreen
  };

  function parseHash() {
    var hsh = location.hash.replace(/^#\/?/, '');
    var q = hsh.indexOf('?');
    var name = q >= 0 ? hsh.slice(0, q) : hsh;
    var args = {};
    if (q >= 0) {
      hsh.slice(q + 1).split('&').forEach(function (kv) {
        var i = kv.indexOf('=');
        if (i > 0) args[decodeURIComponent(kv.slice(0, i))] = decodeURIComponent(kv.slice(i + 1));
      });
    }
    return { name: name, args: args };
  }

  function route() {
    var r = parseHash();
    if (!S.me) {
      frame(null);
      if (S.noAccounts) return noAccountsScreen(S.noAccounts);
      return r.name === 'reset' ? resetScreen() : signInScreen();
    }
    var screen = SCREENS.filter(function (s) { return s.route === r.name && s.show(); })[0];
    if (!screen) { r = { name: 'me', args: {} }; screen = SCREENS[0]; }
    frame(screen.route);
    ROUTES[screen.route](r.args);
    var t = document.getElementById('title');
    if (t && document.activeElement === document.body) t.focus();
  }

  // What the server offers and who is signed in (no 401 when no one is), then the sharing model
  // if this account may read it.
  function boot() {
    return api('GET', 'info').then(function (i) {
      S.info = i; S.me = i.me || null; S.noAccounts = null;
    }, function (e) {
      S.info = null; S.me = null;
      S.noAccounts = e.status === 404 ? e.message : null;
      if (!S.noAccounts) say(e.message);
    }).then(function () { return S.me ? loadSharing() : null; });
  }

  window.addEventListener('hashchange', function () {
    // a change on one screen may change what this account sees: ask again first
    boot().then(route);
  });
  boot().then(route);
})();

// Where a browser project's files are kept. One interface, three places:
//   server: `forgecad web DIR` (the files on that machine; every file has an ETag, and a write
//           made against an old one is refused as StaleBase, as `forgecad edit --base` is)
//   opfs:   the browser's Origin Private File System
//   idb:    IndexedDB, where there is no OPFS
// Each backend: list() -> [{path, version}], read(path) -> {bytes, version},
// write(path, bytes, base) -> version (base: the version the write was made from; null for a new
// file, undefined to not check), remove(path, base), rename(from, to).
// Paths are relative to the project, `/`-separated, never with `..`.

export class StaleBase extends Error {
  constructor(path, current) {
    super(`${path} changed since it was read (now ${current ?? "gone"}): reload it`);
    this.name = "StaleBase";
    this.path = path;
    this.current = current;
  }
}

/// A path the project may hold: relative, no `..`, no empty parts.
export function cleanPath(p) {
  const parts = String(p).replaceAll("\\", "/").split("/").filter((s) => s && s !== ".");
  if (parts.length === 0 || parts.some((s) => s === "..")) throw new Error(`not a project path: ${p}`);
  return parts.join("/");
}

/// A version for bytes held locally: their SHA-256, hex.
async function digest(bytes) {
  const h = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(h.slice(0, 16), (b) => b.toString(16).padStart(2, "0")).join("");
}

export class ServerBackend {
  constructor(base = "", token = null) {
    this.kind = "server";
    this.base = base.replace(/\/$/, "");
    this.token = token;
  }
  headers(extra = {}) {
    return this.token ? { Authorization: `Bearer ${this.token}`, ...extra } : extra;
  }
  url(p) {
    return `${this.base}/api/files/${cleanPath(p).split("/").map(encodeURIComponent).join("/")}`;
  }
  async check(r, what) {
    if (r.ok) return r;
    let body = {};
    try {
      body = await r.json();
    } catch {}
    if (r.status === 412) throw new StaleBase(what, body.etag ?? null);
    const error = new Error(`${what}: ${r.status} ${body.error ?? r.statusText}`);
    if (r.status === 404) error.name = "NotFoundError";
    throw error;
  }
  async info() {
    const r = await fetch(`${this.base}/api/info`, { headers: this.headers() });
    return (await this.check(r, "info")).json();
  }
  async list() {
    const r = await fetch(`${this.base}/api/files`, { headers: this.headers() });
    const j = await (await this.check(r, "list")).json();
    return j.files.map((f) => ({ path: f.path, version: f.etag, size: f.size }));
  }
  /// Every file in one answer (`forgecad web`'s /api/bundle): [{path, bytes, version}]; null
  /// where the server has none or the project is too big for one (then read one by one).
  async bundle() {
    const r = await fetch(`${this.base}/api/bundle`, { headers: this.headers() });
    if (!r.ok) return null;
    const b = new Uint8Array(await r.arrayBuffer());
    const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
    const dec = new TextDecoder();
    if (dec.decode(b.subarray(0, 4)) !== "FGB1") return null;
    const n = v.getUint32(4, true);
    let k = 8;
    const part = () => {
      const len = v.getUint32(k, true);
      const got = b.subarray(k + 4, k + 4 + len);
      k += 4 + len;
      return got;
    };
    const out = [];
    for (let i = 0; i < n; i++) {
      const path = dec.decode(part());
      const version = dec.decode(part());
      out.push({ path, version, bytes: part() });
    }
    return out;
  }
  async read(p) {
    const r = await this.check(await fetch(this.url(p), { headers: this.headers() }), p);
    return { bytes: new Uint8Array(await r.arrayBuffer()), version: r.headers.get("ETag") };
  }
  async write(p, bytes, base) {
    const h = {};
    if (base === null) h["If-None-Match"] = "*";
    else if (base !== undefined) h["If-Match"] = base;
    const r = await fetch(this.url(p), { method: "PUT", headers: this.headers(h), body: bytes });
    return (await (await this.check(r, p)).json()).etag;
  }
  async remove(p, base) {
    const h = base ? { "If-Match": base } : {};
    await this.check(await fetch(this.url(p), { method: "DELETE", headers: this.headers(h) }), p);
  }
  async rename(from, to) {
    const r = await fetch(`${this.base}/api/rename`, {
      method: "POST",
      headers: this.headers({ "Content-Type": "application/json" }),
      body: JSON.stringify({ from: cleanPath(from), to: cleanPath(to) }),
    });
    return (await (await this.check(r, from)).json()).etag;
  }
}

/// The Origin Private File System, under one folder per project.
export class OpfsBackend {
  constructor(root) {
    this.kind = "opfs";
    this.root = root;
  }
  static async open(project = "default") {
    const top = await navigator.storage.getDirectory();
    const projects = await top.getDirectoryHandle("projects", { create: true });
    return new OpfsBackend(await projects.getDirectoryHandle(project, { create: true }));
  }
  async dirOf(p, create) {
    const parts = cleanPath(p).split("/");
    let d = this.root;
    for (const s of parts.slice(0, -1)) d = await d.getDirectoryHandle(s, { create });
    return [d, parts.at(-1)];
  }
  async list() {
    const out = [];
    const walk = async (d, pre) => {
      for await (const [name, h] of d.entries()) {
        if (h.kind === "directory") await walk(h, `${pre}${name}/`);
        else {
          const f = await h.getFile();
          out.push({ path: `${pre}${name}`, version: `${f.size}-${f.lastModified}`, size: f.size });
        }
      }
    };
    await walk(this.root, "");
    return out;
  }
  async read(p) {
    const [d, name] = await this.dirOf(p, false);
    const f = await (await d.getFileHandle(name)).getFile();
    const bytes = new Uint8Array(await f.arrayBuffer());
    return { bytes, version: await digest(bytes) };
  }
  async write(p, bytes, base) {
    const [d, name] = await this.dirOf(p, true);
    if (base !== undefined) {
      let now = null;
      try {
        now = (await this.read(p)).version;
      } catch {}
      if (now !== base) throw new StaleBase(p, now);
    }
    const w = await (await d.getFileHandle(name, { create: true })).createWritable();
    await w.write(bytes);
    await w.close();
    return digest(bytes);
  }
  async remove(p) {
    const [d, name] = await this.dirOf(p, false);
    await d.removeEntry(name, { recursive: true });
  }
  async rename(from, to) {
    const { bytes } = await this.read(from);
    const v = await this.write(to, bytes);
    await this.remove(from);
    return v;
  }
}

/// IndexedDB: one object store of path -> bytes per project.
export class IdbBackend {
  constructor(db, store) {
    this.kind = "idb";
    this.db = db;
    this.store = store;
  }
  static open(project = "default") {
    return new Promise((ok, fail) => {
      const r = indexedDB.open("forgecad", 1);
      r.onupgradeneeded = () => r.result.createObjectStore("files");
      r.onsuccess = () => ok(new IdbBackend(r.result, project));
      r.onerror = () => fail(r.error);
    });
  }
  key(p) {
    return `${this.store}/${cleanPath(p)}`;
  }
  tx(mode, f) {
    return new Promise((ok, fail) => {
      const t = this.db.transaction("files", mode);
      const got = f(t.objectStore("files"));
      t.oncomplete = () => ok(got?.result);
      t.onerror = () => fail(t.error);
    });
  }
  async list() {
    const keys = await this.tx("readonly", (s) => s.getAllKeys());
    const pre = `${this.store}/`;
    return keys.filter((k) => k.startsWith(pre)).map((k) => ({ path: k.slice(pre.length), version: null }));
  }
  async read(p) {
    const bytes = await this.tx("readonly", (s) => s.get(this.key(p)));
    if (!bytes) throw new DOMException(`${p}: no such file`, "NotFoundError");
    return { bytes: new Uint8Array(bytes), version: await digest(bytes) };
  }
  async write(p, bytes, base) {
    if (base !== undefined) {
      let now = null;
      try {
        now = (await this.read(p)).version;
      } catch {}
      if (now !== base) throw new StaleBase(p, now);
    }
    await this.tx("readwrite", (s) => s.put(bytes.slice(), this.key(p)));
    return digest(bytes);
  }
  async remove(p) {
    await this.tx("readwrite", (s) => s.delete(this.key(p)));
  }
  async rename(from, to) {
    const { bytes } = await this.read(from);
    const v = await this.write(to, bytes);
    await this.remove(from);
    return v;
  }
}

/// The browser's own storage: OPFS where it works, else IndexedDB.
export async function localBackend(project = "default") {
  try {
    if (navigator.storage?.getDirectory) return await OpfsBackend.open(project);
  } catch {}
  return IdbBackend.open(project);
}

/// Keeps a backend in step with the app's filesystem: what the app writes under `mount` goes to
/// the backend in order, each write made against the version last read or written, so a file
/// changed meanwhile elsewhere is refused (StaleBase) rather than overwritten.
export class Mirror {
  constructor(backend, mount, fc, onError) {
    this.backend = backend;
    this.mount = mount.replace(/\/$/, "");
    this.fc = fc;
    this.onError = onError;
    this.versions = new Map();
    // what the app has written: a load still under way leaves it be
    this.touched = new Set();
    this.latestWrite = new Map();
    this.queue = Promise.resolve();
    this.pending = 0;
  }
  take(rel, bytes, version) {
    // a file the app has written since (or one loaded already) is the app's: not replaced
    if (this.versions.has(rel) || this.touched.has(rel)) return;
    this.versions.set(rel, version);
    this.fc.fs_load(`${this.mount}/${rel}`, bytes);
  }
  /// Every file of the backend into the app's filesystem: in one answer where the backend gives
  /// one (`forgecad web`), else read side by side, a few at a time.
  async load() {
    const all = await this.backend.bundle?.();
    if (all) {
      for (const f of all) this.take(f.path, f.bytes, f.version);
      return all.map((f) => f.path);
    }
    const files = await this.backend.list();
    let next = 0;
    const reader = async () => {
      while (next < files.length) {
        const f = files[next++];
        if (this.versions.has(f.path) || this.touched.has(f.path)) continue;
        const { bytes, version } = await this.backend.read(f.path);
        this.take(f.path, bytes, version);
      }
    };
    await Promise.all(Array.from({ length: 16 }, reader));
    return files.map((f) => f.path);
  }
  owns(path) {
    return path.startsWith(`${this.mount}/`);
  }
  /// The app wrote (bytes) or removed (null) a file.
  changed(path, bytes, studyTicket = 0) {
    const rel = path.slice(this.mount.length + 1);
    // a file operation's moment aside (forge_lang::files: `.x.fg.writing`, `.x.fg.removing`),
    // renamed or removed straight after: never the project's, so never sent
    if (/(^|\/)\.([^/]+\.)?(writing|removing\d*)$/.test(rel)) return;
    this.touched.add(rel);
    const copy = bytes ? bytes.slice() : null;
    const write = {};
    this.latestWrite.set(rel, write);
    this.pending += 1;
    this.queue = this.queue
      .then(async () => {
        const base = this.versions.has(rel) ? this.versions.get(rel) : null;
        if (copy) {
          this.versions.set(rel, await this.backend.write(rel, copy, base ?? null));
          if (studyTicket) {
            if (this.latestWrite.get(rel) === write) this.fc.fs_load(path, copy);
            this.fc.app_study_store_result(studyTicket);
          }
        } else if (this.versions.has(rel)) {
          await this.backend.remove(rel, base);
          this.versions.delete(rel);
        } else {
          // a directory: everything under it
          for (const k of [...this.versions.keys()].filter((k) => k.startsWith(`${rel}/`))) {
            await this.backend.remove(k, this.versions.get(k));
            this.versions.delete(k);
          }
        }
      })
      .catch(async (e) => {
        if (!studyTicket) {
          this.onError(e, `${this.mount}/${rel}`);
          return;
        }
        let reason = e.message ?? String(e);
        if (e.name === "StaleBase" && this.latestWrite.get(rel) === write) {
          try {
            await this.restoreStudy(rel, path, write);
          } catch (refresh) {
            reason += `; could not refresh stored file: ${refresh.message ?? String(refresh)}`;
          }
        }
        this.fc.app_study_store_result(studyTicket, reason);
      })
      .finally(() => {
        if (this.latestWrite.get(rel) === write) this.latestWrite.delete(rel);
        this.pending -= 1;
      });
  }
  /// A rejected structural draft remains in its session. Only confirmed backend
  /// bytes belong in the filesystem, and a more recent queued write owns its path.
  async restoreStudy(rel, path, write) {
    let stored;
    try {
      stored = await this.backend.read(rel);
    } catch (e) {
      if (e.name !== "NotFoundError") throw e;
    }
    if (this.latestWrite.get(rel) !== write) return;
    if (stored) {
      this.versions.set(rel, stored.version);
      this.fc.fs_load(path, stored.bytes);
    } else {
      this.versions.delete(rel);
      this.fc.fs_forget_file(path);
    }
  }
  /// Resolves when every change so far is kept.
  settled() {
    return this.queue;
  }
  /// A file read again from the backend (after a StaleBase), into the app.
  async reload(rel) {
    const { bytes, version } = await this.backend.read(rel);
    this.versions.set(rel, version);
    this.fc.fs_load(`${this.mount}/${rel}`, bytes);
  }
}

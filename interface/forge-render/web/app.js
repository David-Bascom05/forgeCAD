// The ForgeCAD app in the page: the desktop's editor (webapp.rs) on a canvas, its files kept by
// storage.js. Served by `forgecad web DIR`, the project is DIR on that machine; served as static
// files, it is kept in this browser (OPFS, else IndexedDB), with import and export.
//   ?open=PATH       the project file to open first
//   ?env=NAME        the environment to open it in (thermoform, bendsim, render, ...: shell/env)
//   ?project=NAME    the browser-kept project (default "default")
//   ?token=T         `forgecad web`'s token, when it was started with one (kept for the tab)
//   #agent=T         `forgecad web --agent`'s agent token: held in memory only, taken off the
//                    address bar; a reload pairs again from the link forgecad web printed
//   ?storage=memory  nothing kept (tests)
//   ?offscreen=WxH  frames drawn to a texture, not the canvas (a headless browser's software
//                    WebGPU can't show a canvas); forgecad.pixels() reads them
//   ?threads=0       the single-threaded build even where the page is cross-origin isolated
//   ?noapp           no canvas: the kernel and files only (the parity test)
//   ?sync=ws://127.0.0.1:7878/sync&sync_token=T
//                    the project is SERVED by forge-server (research/hosted/DESIGN.md): a part
//                    opened is edited live with everyone on it. ws:// to this machine only;
//                    wss:// to a server behind its TLS proxy. Kept for the tab. forge-server must
//                    accept this page's origin (--origin). Without it the page is LOCAL, as before.
//   ?home=SECTION    Home on documents, account, org or settings (nothing opened over it);
//                    ?home=invite#code=fgi_.. an invite's page (forge-server's /console/ links)
//   ?sync=here       the server that serves this page, signed in at its console: its session
//                    cookie goes with the connection, no token in the page

import { Mirror, ServerBackend, localBackend, cleanPath } from "./storage.js";
import { zip, unzip } from "./zip.js";

const q = new URLSearchParams(location.search);
const MOUNT = "/project";
const say = (s) => console.log(`forge-app: ${s}`);

function token() {
  const t = q.get("token");
  if (t) sessionStorage.setItem("forgecad-token", t);
  return t ?? sessionStorage.getItem("forgecad-token");
}

/// The server's files when `forgecad web` serves the page, else the browser's own.
async function backend() {
  if (q.get("storage") === "memory") return null;
  const server = new ServerBackend("", token());
  try {
    const info = await server.info();
    if (info.server === "forgecad web") {
      say(`files from ${info.root} on the machine serving this page`);
      return server;
    }
  } catch {}
  const local = await localBackend(q.get("project") ?? "default");
  say(`files kept in this browser (${local.kind})`);
  return local;
}

/// The bundled examples, for an empty project.
async function examples() {
  try {
    return (await (await fetch("examples/list.txt")).text()).trim().split("\n").filter(Boolean);
  } catch {
    return [];
  }
}

function download(name, blob) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

const files = () => fc.fs_list(MOUNT).map((p) => p.slice(MOUNT.length + 1));

async function importFiles(list) {
  for (const f of list) {
    const path = cleanPath(f.path);
    // through the app's filesystem, so the mirror keeps it
    fc.fs_write(`${MOUNT}/${path}`, f.bytes);
  }
}

/// File > Open: the project's files, the examples, the computer's files, a zip.
function openDialog() {
  const old = document.getElementById("forge-open");
  if (old) old.remove();
  const d = document.createElement("dialog");
  d.id = "forge-open";
  d.style.cssText = "font: 13px system-ui, sans-serif; min-width: 380px; max-height: 70vh; overflow: auto";
  const list = files().filter((p) => /\.(fg|dwg)$/i.test(p)).sort();
  d.innerHTML = `<form method="dialog"><h3 style="margin:0 0 8px">Open</h3>
    <div id="forge-open-list"></div>
    <p><label>From this computer: <input type="file" id="forge-open-file" multiple accept=".fg,.dwg,.ttf,.otf,.step,.stp,.stl,.3mf,.obj,.zip,.FCStd,.fcstd"></label></p>
    <p><label>A folder: <input type="file" id="forge-open-dir" webkitdirectory></label></p>
    <p><button value="export" id="forge-export">Export the project (.zip)</button> <button value="cancel">Cancel</button></p></form>`;
  const ul = d.querySelector("#forge-open-list");
  for (const p of list) {
    const b = document.createElement("button");
    b.textContent = p;
    b.style.cssText = "display:block; width:100%; text-align:left; margin:2px 0";
    b.dataset.path = p;
    b.onclick = (e) => {
      e.preventDefault();
      d.close();
      fc.app_open(`${MOUNT}/${p}`);
    };
    ul.append(b);
  }
  const take = async (input, folder) => {
    const got = [];
    for (const f of input.files) {
      const bytes = new Uint8Array(await f.arrayBuffer());
      // a FreeCAD document is imported (File > Import's dialog), not kept as it is
      if (!folder && /\.fcstd$/i.test(f.name)) {
        d.close();
        fc.app_import(f.name, bytes);
        return;
      }
      if (/\.zip$/i.test(f.name)) got.push(...(await unzip(bytes)));
      else got.push({ path: folder ? f.webkitRelativePath : f.name, bytes });
    }
    await importFiles(got);
    d.close();
    const paths = got.map((f) => cleanPath(f.path));
    const first = paths.find((p) => /\.(fg|dwg)$/i.test(p));
    if (first) fc.app_open(`${MOUNT}/${first}`);
    // nothing to open (a STEP model, a font: read by a part): said, not silently added
    else if (paths.length) fc.app_say(`Added ${paths.length > 3 ? `${paths.length} files` : paths.join(", ")} to the project`);
  };
  d.querySelector("#forge-open-file").onchange = (e) => take(e.target, false);
  d.querySelector("#forge-open-dir").onchange = (e) => take(e.target, true);
  d.querySelector("#forge-export").onclick = (e) => {
    e.preventDefault();
    const all = fc.fs_list(MOUNT).map((p) => ({ path: p.slice(MOUNT.length + 1), bytes: fc.fs_read(p) }));
    download("project.zip", zip(all));
  };
  document.body.append(d);
  d.showModal();
}

/// File > Import…: a FreeCAD document or a model file from the computer, handed to the app
/// (`app_import`), whose Import dialog takes it from there; its part files go to the project.
function importDialog() {
  const old = document.getElementById("forge-import");
  if (old) old.remove();
  const d = document.createElement("dialog");
  d.id = "forge-import";
  d.style.cssText = "font: 13px system-ui, sans-serif; min-width: 380px";
  d.innerHTML = `<form method="dialog"><h3 style="margin:0 0 8px">Import</h3>
    <p>A FreeCAD document (.FCStd), or a STEP, IGES, OpenCascade or Parasolid model.</p>
    <p><label>From this computer: <input type="file" id="forge-import-file"
      accept=".FCStd,.fcstd,.step,.stp,.iges,.igs,.brep,.x_t,.x_b,.xmt_txt,.xmt_bin"></label></p>
    <p><button value="cancel">Cancel</button></p></form>`;
  d.querySelector("#forge-import-file").onchange = async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    const bytes = new Uint8Array(await f.arrayBuffer());
    d.close();
    fc.app_import(f.name, bytes);
  };
  document.body.append(d);
  d.showModal();
}

// the threaded build (threads/, the build on a Web Worker) where the page may share memory
// (cross-origin isolated: `forgecad web` sends the headers) and it was built; else the
// single-threaded one. Both build the same bits.
async function threadedBuild() {
  if (!self.crossOriginIsolated || q.get("threads") === "0") return false;
  try {
    return (await fetch("threads/forge_render.js", { method: "HEAD" })).ok;
  } catch {
    return false;
  }
}
const threaded = await threadedBuild();
const fc = await import(threaded ? "./threads/forge_render.js" : "./forge_render.js");
await fc.default();
if (threaded) (await import("./threads/threads.js")).threadsOn(() => fc.app_wake());
say(threaded ? "the threaded build: builds on a Web Worker" : "the single-threaded build");
fc.app_init();
// a served project: the server's address and token, for this tab only (as ?token=)
{
  const kept = sessionStorage.getItem("forgecad-sync");
  // ?sync=here: the server that serves this page (signed in at its console: its session cookie
  // goes with the connection, no token in the page)
  const here = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/sync`;
  const url = q.get("sync") === "here" ? here : (q.get("sync") ?? kept);
  // the tab's token belongs to the address it came with: a ?sync= naming another address never
  // gets it sent there
  const tok = q.get("sync_token") ?? (url === kept ? sessionStorage.getItem("forgecad-sync-token") : null) ?? "";
  if (url) {
    try {
      fc.app_sync_config(url, tok);
      sessionStorage.setItem("forgecad-sync", url);
      sessionStorage.setItem("forgecad-sync-token", tok);
      say(`served: ${url}`);
    } catch (e) {
      say(`not served: ${e}`);
    }
  }
}
const store = await backend();
let mirror = null;
const problems = [];
// the app's own settings and state (`/home`): kept in this browser, whatever serves the files
const home = store ? new Mirror(await localBackend("_app"), "/home", fc, (e) => console.error(`forge-app: ${e}`)) : null;
// a file the app made (a photo, a recording, File > Export STL / 3MF / OBJ), to the downloads
window.forge_download = (name, bytes) => download(name, new Blob([bytes.slice()]));
// a drawing's PDF printed: shown in a hidden frame, its print dialog opened; the frame and URL
// kept until the next print (the dialog reads them after this returns)
window.forge_print = (name, bytes) => {
  const url = URL.createObjectURL(new Blob([bytes.slice()], { type: "application/pdf" }));
  const old = document.getElementById("forge-print");
  if (old) {
    URL.revokeObjectURL(old.src);
    old.remove();
  }
  const f = document.createElement("iframe");
  f.id = "forge-print";
  f.title = name;
  f.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0";
  f.onload = () => {
    try {
      f.contentWindow.focus();
      f.contentWindow.print();
    } catch {
      window.open(url, "_blank");
    }
  };
  f.src = url;
  document.body.appendChild(f);
};

// MP4 recording (gui_record.rs, record/web.rs): WebCodecs' H.264 encoder, its frames handed back
// to the app, which writes the MP4 itself (record/mp4.rs). No B-frames, AVCC NAL units, the avcC
// record from decoderConfig.description. window.forge_avc1: whether this browser has one at all.
const avcCodec = (w, h, fps) => {
  // H.264 constrained baseline at the least level the size and rate fit (Table A-1: MaxFS, MaxMBPS)
  const mbs = Math.ceil(w / 16) * Math.ceil(h / 16);
  const levels = [[0x1f, 3600, 108000], [0x20, 5120, 216000], [0x28, 8192, 245760], [0x2a, 8704, 522240],
    [0x32, 22080, 589824], [0x33, 36864, 983040], [0x34, 36864, 2073600]];
  const l = levels.find(([, fs, mbps]) => mbs <= fs && mbs * fps <= mbps) ?? levels[levels.length - 1];
  return `avc1.42E0${l[0].toString(16).padStart(2, "0")}`;
};
window.forge_avc1 = false;
if (typeof VideoEncoder === "function") {
  VideoEncoder.isConfigSupported({ codec: avcCodec(1280, 720, 30), width: 1280, height: 720, avc: { format: "avc" } })
    .then((s) => (window.forge_avc1 = !!s.supported), () => {});
}
const videos = new Map();
let videoNext = 1;
window.forge_video_open = (w, h, fps) => {
  if (!window.forge_avc1) return 0;
  const v = { chunks: [], avcc: null, state: 0, error: "", fps };
  try {
    v.enc = new VideoEncoder({
      output: (chunk, meta) => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        v.chunks.push([chunk.type === "key", data]);
        const d = meta?.decoderConfig?.description;
        if (d) v.avcc = d instanceof ArrayBuffer ? new Uint8Array(d.slice(0))
          : new Uint8Array(d.buffer.slice(d.byteOffset, d.byteOffset + d.byteLength));
      },
      error: (e) => { v.state = -1; v.error = String(e); },
    });
    v.enc.configure({ codec: avcCodec(w, h, fps), width: w, height: h, framerate: fps,
      bitrate: Math.round(w * h * fps * 0.15), latencyMode: "quality", avc: { format: "avc" } });
  } catch (e) {
    return 0;
  }
  videos.set(videoNext, v);
  return videoNext++;
};
window.forge_video_frame = (id, rgba, w, h, k) => {
  const v = videos.get(id);
  if (!v || v.state < 0) return;
  try {
    const f = new VideoFrame(rgba.slice(), { format: "RGBA", codedWidth: w, codedHeight: h,
      timestamp: Math.round((k * 1e6) / v.fps), duration: Math.round(1e6 / v.fps) });
    v.enc.encode(f, { keyFrame: k % v.fps === 0 });
    f.close();
  } catch (e) { v.state = -1; v.error = String(e); }
};
// frames still being encoded: the app waits rather than queue the whole video in memory
window.forge_video_backlog = (id) => videos.get(id)?.enc.encodeQueueSize ?? 0;
window.forge_video_finish = (id) => {
  const v = videos.get(id);
  if (v && v.state === 0) v.enc.flush().then(() => { if (v.state === 0) v.state = 1; }, (e) => { v.state = -1; v.error = String(e); });
};
// 0 encoding, 1 done, -1 failed
window.forge_video_state = (id) => videos.get(id)?.state ?? -1;
window.forge_video_error = (id) => videos.get(id)?.error ?? "no such video";
// what was made: [u32 avcC length][avcC][u32 frames]([u8 key][u32 length][AVCC bytes])..., little-endian
window.forge_video_take = (id) => {
  const v = videos.get(id);
  videos.delete(id);
  if (!v) return new Uint8Array();
  try { v.enc.close(); } catch {}
  const avcc = v.avcc ?? new Uint8Array();
  const n = 8 + avcc.length + v.chunks.reduce((a, [, d]) => a + 5 + d.length, 0);
  const out = new Uint8Array(n), dv = new DataView(out.buffer);
  let at = 0;
  dv.setUint32(at, avcc.length, true); out.set(avcc, at + 4); at += 4 + avcc.length;
  dv.setUint32(at, v.chunks.length, true); at += 4;
  for (const [key, d] of v.chunks) { out[at] = key ? 1 : 0; dv.setUint32(at + 1, d.length, true); out.set(d, at + 5); at += 5 + d.length; }
  return out;
};
window.forge_video_cancel = (id) => { const v = videos.get(id); videos.delete(id); try { v?.enc.close(); } catch {} };

window.forge_fs_changed = (path, bytes) => {
  if (mirror?.owns(path)) mirror.changed(path, bytes);
  else if (home?.owns(path)) home.changed(path, bytes);
};
window.forge_study_write = (path, bytes, studyTicket) => {
  if (mirror?.owns(path)) mirror.changed(path, bytes, studyTicket);
  else if (home?.owns(path)) home.changed(path, bytes, studyTicket);
  else fc.app_study_store_result(studyTicket, "No writable project storage for this path");
};
if (store) {
  mirror = new Mirror(store, MOUNT, fc, (e, path) => {
    problems.push(String(e));
    console.error(`forge-app: ${e}`);
    // the app says so too: never a "saved" or "History is on" over a write that was lost
    if (path) fc.app_store_failed(path, e.message ?? String(e));
    if (e.name === "StaleBase") alert(`${e.message}\nYour edit is kept in this tab; reload to see the other.`);
  });
}
window.forge_pick = openDialog;
window.forge_import = importDialog;
// Files the app exports (NC programs, a setup sheet): the browser's save picker where it has one
// (and the page may use it: a save needs the user's click, so it falls back when refused), else a
// download; several go in one zip. window.forge_exported says what was saved last.
window.forge_export = async (json) => {
  const { name, files } = JSON.parse(json);
  const enc = new TextEncoder();
  const one = files.length === 1;
  const fname = one ? files[0].path : name;
  const blob = one
    ? new Blob([enc.encode(files[0].text)], { type: "text/plain" })
    : zip(files.map((f) => ({ path: f.path, bytes: enc.encode(f.text) })));
  // the app says what was done, when it is done (it said "choose where…" at the click)
  const tell = (words) => fc.app_exported(words);
  if (window.showSaveFilePicker && !window.FORGE_DOWNLOAD_ONLY) {
    try {
      const h = await window.showSaveFilePicker({ suggestedName: fname });
      const w = await h.createWritable();
      await w.write(blob);
      await w.close();
      window.forge_exported = h.name;
      tell(`Exported ${h.name}`);
      return;
    } catch (e) {
      if (e.name === "AbortError") {
        tell("Export cancelled");
        return;
      }
      // refused (no user activation left, a policy): the download below
    }
  }
  download(fname, blob);
  window.forge_exported = fname;
  tell(`Downloaded ${fname}`);
};
window.forge_pick_datasheet = (path, id) => {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = "application/pdf,.pdf";
  input.onchange = async () => {
    const file = input.files[0];
    if (!file) return;
    if (file.size > 32 * 1024 * 1024) return fc.app_say("Choose a PDF of at most 32 MiB");
    try { fc.app_attach_pdf(path, id, new Uint8Array(await file.arrayBuffer())); }
    catch (error) { fc.app_say(String(error)); }
  };
  input.click();
};
window.forge_save_as = (name) => {
  const n = prompt("Save as (a path in the project)", name || "part.fg");
  if (!n) return;
  // a name outside the project is refused, and the app says so (it threw, and nothing said)
  try {
    fc.app_save_as(`${MOUNT}/${cleanPath(n)}`);
  } catch {
    // (cleanPath refuses only a path that climbs out with `..`)
    fc.app_say(`Couldn't save as ${n}: it isn't in this project.`);
  }
};
// the link's file, when it is a path the project may hold; else the app starts with none and
// says why (`?open=../x` threw here, before the app started: a dead page)
let asked = null;
let refused = null;
if (q.get("open")) {
  try {
    asked = cleanPath(q.get("open"));
  } catch {
    refused = `Couldn't open ${q.get("open")}: it isn't in this project.`;
  }
}
// the app first: the project's files follow behind its first frame (hundreds of them took a
// round trip each before it showed). A linked file opens once they have all come: opened before,
// what it reads (a machining document's part, a drawing's) was missing from its first build
// ("0/5 ops certified" on a good part, its export refused, until a rebuild)
await home?.load();
// ?noapp: the files and the kernel only, no canvas (the parity test)
if (!q.has("noapp")) {
  fc.start_app(undefined, q.get("offscreen") ?? undefined);
  if (asked) fc.app_waiting(asked);
  else if (q.get("env")) fc.app_env(q.get("env"));
  if (refused) fc.app_say(refused);
}
say("started");
const loaded = (async () => {
  await mirror?.load();
  // a new browser project starts with the examples (a machine's folder is never written to unasked)
  if (files().length === 0 && store?.kind !== "server") {
    const list = await examples();
    const got = await Promise.all(
      list.map(async (p) => [p, new Uint8Array(await (await fetch(`examples/${p}`)).arrayBuffer())]),
    );
    for (const [p, bytes] of got) fc.fs_write(`${MOUNT}/examples/${p}`, bytes);
  }
  if (q.has("noapp")) return;
  if (asked) {
    // (what the person opened or made meanwhile is kept: the app says the link's file wasn't)
    fc.app_open_linked(`${MOUNT}/${asked}`, asked, q.get("env") ?? undefined);
  } else if (!refused && !q.get("home")) {
    // (a link refused: nothing else opened in its place, the status saying why; ?home= asks
    // for Home, so nothing is opened over it)
    const first = files().filter((p) => p.endsWith(".fg")).sort()[0];
    if (first) fc.app_open(`${MOUNT}/${first}`);
  }
  say("every file in");
})();
// The agent: the person's own Claude Code on the machine serving this page (`forgecad web DIR
// --agent`, interface/forge-cli/src/agent_bridge.rs). Its token is held here only, never stored;
// the page's id (which page owns the session) lasts the tab, so a reload keeps it.
const agentToken = (() => {
  const m = /(?:^#|&)agent=([0-9a-f]{32})(?:&|$)/.exec(location.hash);
  if (m) history.replaceState(null, "", location.pathname + location.search);
  return m ? m[1] : null;
})();
let agentClient = sessionStorage.getItem("forgecad-agent-client");
if (!agentClient) {
  agentClient = crypto.randomUUID();
  sessionStorage.setItem("forgecad-agent-client", agentClient);
}
let agentStream = null;
const agentHeaders = () => ({ Authorization: `Bearer ${agentToken}`, "X-Forge-Client": agentClient });
window.forge_agent_ready = () => agentToken !== null;
/// A call: its status and body, as JSON text (status 0: it didn't reach the server).
window.forge_agent_call = async (name, body) => {
  try {
    const r = await fetch(`/api/agent/${name}`, {
      method: "POST",
      headers: { ...agentHeaders(), "Content-Type": "application/json" },
      body,
    });
    return JSON.stringify({ status: r.status, body: await r.text() });
  } catch (e) {
    return JSON.stringify({ status: 0, body: JSON.stringify({ error: String(e) }) });
  }
};
/// The session's lines from the `from`th, each to onLine as it comes; a new call ends the last.
window.forge_agent_events = (from, onLine) => {
  agentStream?.abort();
  const ctl = new AbortController();
  agentStream = ctl;
  const said = (e) => onLine(JSON.stringify({ type: "forge_bridge", error: e }));
  (async () => {
    try {
      const r = await fetch(`/api/agent/events?from=${from}`, { headers: agentHeaders(), signal: ctl.signal });
      if (!r.ok) return said(`The agent's stream was refused (HTTP ${r.status})`);
      const rd = r.body.getReader();
      const dec = new TextDecoder();
      let buf = "";
      for (;;) {
        const { value, done } = await rd.read();
        if (done) break;
        buf += dec.decode(value, { stream: true });
        let k;
        while ((k = buf.indexOf("\n")) >= 0) {
          const line = buf.slice(0, k).trim();
          buf = buf.slice(k + 1);
          if (line) onLine(line);
        }
      }
      if (!ctl.signal.aborted) said("The connection to forgecad web closed");
    } catch (e) {
      if (!ctl.signal.aborted) said(`The connection to forgecad web failed: ${e}`);
    }
  })();
};
/// A file the agent wrote, already in the app's filesystem: its version, so the next save is
/// made against it and isn't refused as stale.
window.forge_agent_adopt = (rel, etag) => mirror?.versions.set(rel, etag);
// a picture pasted or dropped on the page: the agent's, for its next message (the app says
// where it went, or why not)
const pictures = (files) => {
  const all = [...(files ?? [])].filter((f) => f.type.startsWith("image/"));
  for (const f of all) f.arrayBuffer().then((b) => fc.app_agent_picture(new Uint8Array(b)));
  return all.length > 0;
};
addEventListener("paste", (e) => pictures(e.clipboardData?.files) && e.preventDefault());

// Home (research/hosted/HOME.md §3): files dragged over Home go to Documents' Import, read into
// the app's filesystem under /.import/ (the app shows where they would go, as the pointer moves);
// elsewhere a picture still goes to the agent. The server ?sync= names is Home's server place:
// its listings and an import's uploads go with the session cookie.
const onHome = () => {
  try {
    return JSON.parse(fc.app_state()).home?.active === true;
  } catch {
    return false;
  }
};
let staged = 0;
/// Files' bytes into the app's filesystem (not the project's): their paths there.
async function stage(list) {
  const out = [];
  const n = ++staged;
  for (const f of list) {
    const p = `/.import/${n}/${f.name.replace(/[\\/]/g, "_")}`;
    fc.fs_load(p, new Uint8Array(await f.arrayBuffer()));
    out.push(p);
  }
  return out;
}
addEventListener("dragover", (e) => {
  const items = [...(e.dataTransfer?.items ?? [])];
  if (onHome() && items.some((i) => i.kind === "file")) {
    e.preventDefault();
    fc.app_home_hover(e.clientX, e.clientY);
  } else if (items.some((i) => i.type.startsWith("image/"))) e.preventDefault();
});
addEventListener("dragleave", (e) => {
  if (!e.relatedTarget) fc.app_home_hover(-1, -1);
});
addEventListener("drop", async (e) => {
  const list = [...(e.dataTransfer?.files ?? [])];
  if (onHome() && list.length) {
    e.preventDefault();
    const at = [e.clientX, e.clientY];
    fc.app_home_drop(JSON.stringify(await stage(list)), at[0], at[1]);
  } else if (pictures(e.dataTransfer?.files)) e.preventDefault();
});
// Import's picker
window.forge_pick_import = () => {
  const i = document.createElement("input");
  i.type = "file";
  i.multiple = true;
  i.id = "forge-home-pick";
  i.style.display = "none";
  i.onchange = async () => {
    const paths = await stage([...i.files]);
    i.remove();
    if (paths.length) fc.app_home_import(JSON.stringify(paths));
  };
  document.body.append(i);
  i.click();
};
// the server ?sync= named: Home's server place, signed in if its cookie is. Served by
// forge-server at /console/ (the server's console is this app, research/hosted/HOME.md §5), it is
// the server that serves the page.
const console_ = location.pathname.startsWith("/console") && !q.get("sync");
const syncUrl = q.get("sync") === "here" || console_
  ? `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/sync`
  : (q.get("sync") ?? sessionStorage.getItem("forgecad-sync"));
const httpBase = syncUrl ? syncUrl.replace(/^ws/, "http").replace(/\/sync$/, "") : null;
const api = (path, init = {}) => fetch(`${httpBase}${path}`, { credentials: "include", ...init });
if (httpBase) {
  const name = new URL(httpBase).hostname;
  api("/api/me")
    .then((r) => fc.app_home_server(name, httpBase, r.ok))
    .catch(() => fc.app_home_server(name, httpBase, false));
}
// Home's requests (shell/home/api.rs): one API call with the session cookie, answered by id;
// status 0: the server could not be reached
window.forge_api = async (id, url, method, body) => {
  try {
    const init = { method, credentials: "include", headers: {} };
    if (body !== undefined && body !== null) {
      init.headers["Content-Type"] = "application/json";
      init.body = body;
    }
    const r = await fetch(url, init);
    fc.app_api_reply(id, r.status, await r.text());
  } catch (e) {
    fc.app_api_reply(id, 0, `${e}`);
  }
};
// the time zone's short name at a time, as this browser has it ("CET")
window.forge_zone = (ms) => {
  try {
    const p = new Intl.DateTimeFormat("en-GB", { timeZoneName: "short" }).formatToParts(new Date(ms));
    return p.find((x) => x.type === "timeZoneName")?.value ?? "";
  } catch {
    return "";
  }
};
// a passkey made on this device for the account signed in at `base` (WebAuthn's create between
// the server's register begin and finish)
const unb64 = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/").padEnd(Math.ceil(s.length / 4) * 4, "=")), (c) => c.charCodeAt(0)).buffer;
const b64 = (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
window.forge_passkey_add = async (base, label) => {
  const post = (path, body) => fetch(`${base}${path}`, { method: "POST", credentials: "include", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body ?? {}) });
  try {
    if (!window.PublicKeyCredential || !navigator.credentials) throw new Error("This browser has no passkeys.");
    const r = await post("/api/passkeys/register/begin");
    const o = await r.json();
    if (!r.ok) throw new Error(o.error ?? `the server answered ${r.status}`);
    const c = await navigator.credentials.create({
      publicKey: {
        ...o,
        challenge: unb64(o.challenge),
        user: { ...o.user, id: unb64(o.user.id) },
        excludeCredentials: (o.excludeCredentials ?? []).map((x) => ({ type: x.type, id: unb64(x.id) })),
      },
    });
    if (!c) throw new Error("No passkey was made.");
    const f = await post("/api/passkeys/register/finish", {
      clientDataJSON: b64(c.response.clientDataJSON),
      attestationObject: b64(c.response.attestationObject),
      label,
    });
    if (!f.ok) throw new Error((await f.json().catch(() => ({}))).error ?? `the server answered ${f.status}`);
    fc.app_passkey_done(true, label);
  } catch (e) {
    fc.app_passkey_done(false, `The passkey was not added: ${e.message ?? e}. Try again.`);
  }
};
// ?home=SECTION opens Home there; an invite's link (?home=invite#code=fgi_..) opens its page, the
// code taken off the address bar
{
  const want = q.get("home");
  const code = new URLSearchParams(location.hash.slice(1)).get("code");
  if (want === "invite" && code) {
    history.replaceState(null, "", location.pathname + location.search);
    fc.app_invite(httpBase ?? location.origin, code);
  } else if (want) {
    fc.app_home_go(want);
  }
}
window.forge_home_list = async (server, base, dir) => {
  try {
    const r = await api(`/api/files?dir=${encodeURIComponent(dir)}`);
    const t = await r.text();
    if (r.ok) fc.app_home_listing(server, dir, true, t);
    else fc.app_home_listing(server, dir, false, r.status === 401
      ? `Your sign-in to ${server} has ended. Sign in again to see its documents.`
      : `${server} did not list ${dir || "its projects"}: it answered ${r.status}.`);
  } catch {
    fc.app_home_listing(server, dir, false, `${server} could not be reached. Its documents show again when it is back.`);
  }
};
// an import's upload: the server's pre-check before any byte, 1 MiB chunks (Cancel between
// them drops what was staged there), then one write planned and applied; asks before the page
// is left while one runs
let uploads = 0;
addEventListener("beforeunload", (e) => {
  if (uploads > 0) {
    e.preventDefault();
    e.returnValue = "";
  }
});
const json = (path, body) => api(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
const errorOf = async (r) => {
  try {
    return (await r.json()).error ?? `the server answered ${r.status}`;
  } catch {
    return `the server answered ${r.status}`;
  }
};
window.forge_upload = async (text) => {
  const job = JSON.parse(text);
  const at = (p) => (job.dir ? `${job.dir}/${p}` : p);
  const files = job.files.map((f) => ({ path: at(f.path), bytes: fc.fs_read(f.staged) ?? new Uint8Array() }));
  const end = (r) => {
    for (const f of job.files) fc.fs_unload(f.staged);
    fc.app_import_done(job.id, JSON.stringify(r));
  };
  uploads++;
  try {
    const check = async (list) => {
      const r = await json("/api/files/plan", { op: "check", files: list.map((f) => ({ path: f.path, size: f.size ?? 0 })) });
      if (!r.ok) throw new Error(await errorOf(r));
      return (await r.json()).files.map((f) => f.refused);
    };
    const refused = (await check(files.map((f) => ({ path: f.path, size: f.bytes.length })))).find((x) => x);
    if (refused) {
      let keep = null;
      if (/already here/.test(refused)) {
        for (const names of job.keep_both) {
          if ((await check(names.map((n) => ({ path: at(n) })))).every((x) => !x)) {
            keep = names[0];
            break;
          }
        }
      }
      return end({ refused, keep_both: keep });
    }
    const total = Math.max(1, files.reduce((a, f) => a + f.bytes.length, 0));
    let sent = 0;
    // Cancel waits for the chunk being sent, then drops everything staged: nothing is left
    const cancelled = async () => {
      if (!fc.app_import_cancelled(job.id)) return false;
      for (const g of files) await api(`/api/files/upload?path=${encodeURIComponent(g.path)}`, { method: "DELETE" });
      end({ cancelled: true });
      return true;
    };
    for (const f of files) {
      for (let off = 0; off < f.bytes.length || off === 0; ) {
        if (await cancelled()) return;
        const chunk = f.bytes.subarray(off, Math.min(off + (1 << 20), f.bytes.length));
        const r = await api(`/api/files/upload?path=${encodeURIComponent(f.path)}&offset=${off}`, {
          method: "POST",
          headers: { "Content-Type": "application/octet-stream" },
          body: chunk,
        });
        if (!r.ok) {
          const why = await errorOf(r);
          for (const g of files) await api(`/api/files/upload?path=${encodeURIComponent(g.path)}`, { method: "DELETE" });
          return end({ refused: why });
        }
        off += chunk.length;
        sent += chunk.length;
        fc.app_import_progress(job.id, Math.floor(((job.size * 2) / 3) + (job.size / 3) * (sent / total)));
        if (chunk.length === 0) break;
      }
    }
    if (await cancelled()) return;
    const plan = await json("/api/files/plan", { op: "write", files: files.map((f) => ({ path: f.path })) });
    if (!plan.ok) return end({ refused: await errorOf(plan) });
    const done = await json("/api/files/apply", { plan: await plan.json() });
    if (!done.ok) return end({ refused: await errorOf(done) });
    end(job.result);
  } catch (e) {
    end({ refused: `${job.server} could not be reached mid-upload (${e.message ?? e}). Import ${job.name} again when it is back.` });
  } finally {
    uploads--;
  }
};
window.forgecad = {
  fc,
  threaded,
  mirror,
  problems,
  loaded,
  state: () => JSON.parse(fc.app_state()),
  meshSignature: () => new Promise((resolve) => fc.app_mesh_signature(resolve)),
  settled: () => Promise.all([mirror?.settled(), home?.settled()]),
  files,
};
// the app's next frame as {width, height, rgba} (a headless browser can't capture the canvas)
window.forgecad.pixels = () => new Promise((ok) => fc.app_pixels(ok));

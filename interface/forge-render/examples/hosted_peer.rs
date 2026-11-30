//! A desktop app's part session (`fg::Session`, the code behind the 3D Model tab) as a peer in
//! the hosted end-to-end check (web/tests/hosted_e2e.cjs): it opens one part of a SERVED project
//! and takes commands, one per line on stdin, answering each with one JSON line on stdout. The
//! session is polled all the while, as the app's frame loop does. Its remotes file is the
//! user's (`XDG_CONFIG_HOME`), as the app's is.
//!
//!   hosted_peer FILE.fg
//!   state                      {"ready","seq","pending","paused","note","th","text"} (th: the
//!                              text's forge_sync::text_hash, as the browser reports it)
//!   set NAME VALUE             a length param, as its field sets it (Session::apply)
//!   group NAME VALUE NAME VALUE  two params in one apply-all (Session::apply_all: one edit)
//!   rename FROM TO
//!   undo
//!   version NAME               a named version (a git commit and tag on the server)
//!   close / open               the app closed (its unacked edits kept in .forgecad/sync) and
//!                              opened again on the same file
//!   quit

use forge_lang::error::{Literal, Op, ParamKey};
use forge_render::fg::Session;
use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn set(name: &str, v: &str) -> Result<Op, String> {
    Ok(Op::SetParam {
        param: ParamKey::parse(name).ok_or_else(|| format!("not a param: {name}"))?,
        value: Literal {
            value: v.parse().map_err(|_| format!("not a number: {v}"))?,
            dim: forge_lang::values::Dim::Length,
        },
    })
}

fn open(file: &str) -> Session {
    let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    Session::open(file, None, waker).expect("the part opens")
}

fn main() {
    let file = std::env::args().nth(1).expect("hosted_peer FILE.fg");
    let mut s = Some(open(&file));
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut out = std::io::stdout().lock();
    loop {
        if let Some(s) = &mut s {
            s.poll();
        }
        // freed between "frames", as the app does (gui.rs)
        forge_sync::release_sketches();
        let line = match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(l) => l,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let w: Vec<&str> = line.split_whitespace().collect();
        let reply = match (w.as_slice(), &mut s) {
            (["quit"], _) => return,
            (["open"], None) => {
                s = Some(open(&file));
                Ok("opened".to_string())
            }
            (["open"], Some(_)) => Err("already open".into()),
            (_, None) => Err("closed".into()),
            (["close"], Some(_)) => {
                s = None;
                Ok("closed".into())
            }
            (["state"], Some(s)) => {
                let (ready, seq, pending) = s
                    .sync
                    .as_ref()
                    .map_or((false, 0, 0), |l| (l.ready(), l.seq(), l.pending()));
                let opt = |x: &Option<String>| x.as_deref().map_or_else(|| "null".into(), esc);
                let _ = writeln!(
                    out,
                    "{{\"ok\":true,\"ready\":{ready},\"seq\":{seq},\"pending\":{pending},\"paused\":{},\"note\":{},\"th\":\"{:016x}\",\"text\":{}}}",
                    opt(&s.sync_paused),
                    opt(&s.sync_said),
                    forge_sync::text_hash(&s.src),
                    esc(&s.src)
                );
                let _ = out.flush();
                continue;
            }
            (["set", name, v], Some(s)) => set(name, v)
                .and_then(|op| s.apply(op).map_err(|e| e.text()))
                .map(|_| "set".into()),
            (["group", a, va, b, vb], Some(s)) => set(a, va)
                .and_then(|x| Ok(vec![x, set(b, vb)?]))
                .and_then(|ops| s.apply_all(ops).map_err(|e| e.text()))
                .map(|_| "group".into()),
            (["rename", from, to], Some(s)) => s
                .apply(Op::Rename {
                    from: from.to_string(),
                    to: to.to_string(),
                })
                .map(|_| "renamed".into())
                .map_err(|e| e.text()),
            (["undo"], Some(s)) => Ok(format!("undo {}", s.undo())),
            (["version", name], Some(s)) => match &s.sync {
                Some(l) => {
                    l.version(name);
                    Ok("asked".into())
                }
                None => Err("not syncing".into()),
            },
            _ => Err(format!("unknown command: {line}")),
        };
        let _ = match reply {
            Ok(r) => writeln!(out, "{{\"ok\":true,\"did\":{}}}", esc(&r)),
            Err(e) => writeln!(out, "{{\"ok\":false,\"error\":{}}}", esc(&e)),
        };
        let _ = out.flush();
    }
}

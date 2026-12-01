//! In-context design: a part file's plane taken from the assembly it is placed in.
//! `ctx = in_context("frame.fg", "base.plate.end", at: (..), normal: (..), x: (..))` is a plane
//! (`sketch s(on: ctx)`) whose frame is cached in the call, in the part's own space, so the part
//! builds on its own and never runs its assembly. `frame_of` works the frame out from the
//! assembly (the reference's frame where the solve put its occurrence, brought into this part's
//! occurrence), and `update_ops` writes it back when the assembly has moved: Update in Context.

use crate::builtins::Args;
use crate::error::{Error, Op};
use crate::eval::{Eval, Plane, R, Value};
use crate::syntax::{self, Arg, ExprKind, Span, StmtKind};
use forge_math::{Frame, Point3, Vec3};
use std::path::Path;
use std::rc::Rc;

/// The plane, from its cached frame.
pub fn in_context(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    let a = Args::bind(
        ev,
        "in_context",
        &["assembly", "reference", "at", "normal", "x"],
        args,
        span,
    )?;
    for k in ["assembly", "reference"] {
        if !matches!(a.req(k)?, Value::Str(_)) {
            return Err(Error::BadValue {
                span: a.span(k),
                what: "an in-context source: the assembly's file and the reference, as text",
                value: 0.0,
            });
        }
    }
    let triple = |k: &'static str| -> R<Option<Vec3>> {
        match a.opt(k) {
            None => Ok(None),
            Some(Value::Tuple(t)) if t.len() == 3 => {
                let mut xyz = [0.0; 3];
                for (i, x) in t.iter().enumerate() {
                    xyz[i] = match x {
                        Value::Num(n) => n.v,
                        _ => {
                            return Err(Error::BadValue {
                                span: a.span(k),
                                what: "an in-context frame's numbers",
                                value: 0.0,
                            });
                        }
                    };
                }
                Ok(Some(Vec3::new(xyz[0], xyz[1], xyz[2])))
            }
            Some(_) => Err(Error::BadValue {
                span: a.span(k),
                what: "an in-context frame: (x, y, z)",
                value: 0.0,
            }),
        }
    };
    let (Some(o), Some(z), Some(x)) = (triple("at")?, triple("normal")?, triple("x")?) else {
        return Err(Error::BadValue {
            span,
            what: "an in-context plane with no frame yet: Update in Context writes at, normal and x",
            value: 0.0,
        });
    };
    let frame = z
        .normalize()
        .and_then(|z| Frame::from_zx(Point3::ORIGIN + o, z, x))
        .ok_or(Error::BadValue {
            span,
            what: "an in-context frame whose x runs along its normal",
            value: 0.0,
        })?;
    Ok(Value::Plane(Rc::new(Plane { frame, world: None })))
}

/// The frame `reference` (`OCC.rest`, OCC an occurrence's path) has in the assembly `asm`, in
/// the own space of `part`'s first occurrence there.
pub fn frame_of(part: &Path, asm: &Path, reference: &str) -> Result<Frame, String> {
    let dir = asm.parent().map(Path::to_path_buf);
    let text = forge_dirs::fs::read_to_string(asm).map_err(|e| format!("{}: {e}", asm.display()))?;
    let opts = crate::Options {
        dir: dir.clone(),
        ..crate::Options::default()
    };
    let run = crate::run(&text, opts, Default::default()).0;
    let out = run
        .asm
        .as_ref()
        .ok_or_else(|| format!("{} is not an assembly", asm.display()))?;
    let same = |file: &str| {
        let p = dir
            .as_deref()
            .map_or_else(|| Path::new(file).to_path_buf(), |d| d.join(file));
        forge_dirs::fs::canonicalize(&p).ok() == forge_dirs::fs::canonicalize(part).ok()
    };
    let me = out
        .occurrences
        .iter()
        .find(|o| same(&o.1))
        .ok_or_else(|| format!("{} places no {}", asm.display(), part.display()))?;
    // the longest occurrence path the reference starts with
    let them = out
        .occurrences
        .iter()
        .filter(|o| {
            reference
                .strip_prefix(o.0.as_str())
                .is_some_and(|r| r.starts_with('.'))
        })
        .max_by_key(|o| o.0.len())
        .ok_or_else(|| format!("no occurrence of {} starts {reference}", asm.display()))?;
    let rest = &reference[them.0.len() + 1..];
    let file = dir
        .as_deref()
        .map_or_else(|| Path::new(&them.1).to_path_buf(), |d| d.join(&them.1));
    let their = forge_dirs::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let local = crate::asm::part_ref_frame(&their, file.parent().map(Path::to_path_buf), rest)?;
    Ok(me.2.inverse().compose(&them.2.compose(&local)))
}

fn triple(v: Vec3) -> String {
    let t = |x: f64| forge_units::trim((x * 1e9).round() / 1e9);
    format!("({}, {}, {})", t(v.x), t(v.y), t(v.z))
}

/// The ops that bring every `NAME = in_context(..)` of the part at `part` up to its assembly's
/// geometry: its at, normal and x set; with each one's name and why where it can't be.
pub fn update_ops(src: &str, part: &Path) -> (Vec<Op>, Vec<(String, String)>) {
    let Ok(prog) = syntax::parse(src) else {
        return (vec![], vec![]);
    };
    let dir = part.parent().unwrap_or(Path::new("."));
    let mut ops = vec![];
    let mut failed = vec![];
    for s in &prog {
        let StmtKind::Assign { name, value } = &s.kind else {
            continue;
        };
        let ExprKind::Call(f, args) = &value.kind else {
            continue;
        };
        if !matches!(&f.kind, ExprKind::Name(n) if n == "in_context") {
            continue;
        }
        let text = |k: &str, pos: usize| {
            args.iter()
                .find(|a| a.name.as_ref().is_some_and(|n| n.0 == k))
                .or_else(|| args.iter().filter(|a| a.name.is_none()).nth(pos))
                .and_then(|a| match &a.value.kind {
                    ExprKind::Str(s) => Some(s.clone()),
                    _ => None,
                })
        };
        let (Some(asm), Some(reference)) = (text("assembly", 0), text("reference", 1)) else {
            failed.push((
                name.clone(),
                "its assembly and reference are not written as text".into(),
            ));
            continue;
        };
        match frame_of(part, &dir.join(&asm), &reference) {
            Ok(fr) => {
                for (arg, v) in [
                    ("at", fr.origin.to_vec()),
                    ("normal", fr.z().get()),
                    ("x", fr.x().get()),
                ] {
                    ops.push(Op::SetArg {
                        id: name.clone(),
                        arg: arg.into(),
                        text: triple(v),
                    });
                }
            }
            Err(why) => failed.push((name.clone(), why)),
        }
    }
    (ops, failed)
}

/// The statement that starts one, its frame worked out now: what the app's In Context adds.
pub fn statement(name: &str, part: &Path, asm: &str, reference: &str) -> Result<String, String> {
    let dir = part.parent().unwrap_or(Path::new("."));
    let fr = frame_of(part, &dir.join(asm), reference)?;
    Ok(format!(
        "{name} = in_context({asm:?}, {reference:?}, at: {}, normal: {}, x: {})",
        triple(fr.origin.to_vec()),
        triple(fr.z().get()),
        triple(fr.x().get())
    ))
}

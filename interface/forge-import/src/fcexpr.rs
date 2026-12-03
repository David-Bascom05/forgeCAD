//! FreeCAD's expressions (the ExpressionEngine's `Pad.Length = Sketch.Constraints.height`, a
//! spreadsheet cell's `=B4 - 2 * B5`) read as data: parsed, evaluated with FreeCAD's units, and
//! written as Forge expressions of params where Forge has every operation they use. Nothing in a
//! file runs; an expression this cannot write keeps its value, and says why.

use forge_math::dmath;

/// A FreeCAD quantity: its value in mm and degrees, and the powers of length and angle it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Q {
    pub v: f64,
    pub len: i32,
    pub ang: i32,
}

impl Q {
    pub fn plain(v: f64) -> Q {
        Q { v, len: 0, ang: 0 }
    }
    pub fn length(v: f64) -> Q {
        Q { v, len: 1, ang: 0 }
    }
    pub fn angle(v: f64) -> Q {
        Q { v, len: 0, ang: 1 }
    }
    fn same(&self, o: &Q) -> bool {
        self.len == o.len && self.ang == o.ang
    }
    pub fn unitless(&self) -> bool {
        self.len == 0 && self.ang == 0
    }
}

/// A reference in an expression: `Pad.Length` is (Some("Pad"), false, ["Length"]),
/// `<<Base Flange>>.Length` (Some("Base Flange"), true, ..), a bare `Length` (None, false, ..).
#[derive(Clone, Debug, PartialEq)]
pub struct Ref {
    pub obj: Option<String>,
    pub by_label: bool,
    pub path: Vec<String>,
}

impl Ref {
    pub fn text(&self) -> String {
        let mut s = match (&self.obj, self.by_label) {
            (Some(o), true) => format!("<<{o}>>."),
            (Some(o), false) => format!("{o}."),
            (None, _) => String::new(),
        };
        s += &self.path.join(".");
        s
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ex {
    Num(Q),
    Ref(Ref),
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
    Call(String, Vec<Ex>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Word(String),
    Label(String),
    Op(char),
}

/// A unit word's factor to mm or degrees, and whether it is an angle.
fn unit(w: &str) -> Option<Q> {
    Some(match w {
        "nm" => Q::length(1e-6),
        "um" | "µm" => Q::length(1e-3),
        "mm" => Q::length(1.0),
        "cm" => Q::length(10.0),
        "dm" => Q::length(100.0),
        "m" => Q::length(1000.0),
        "km" => Q::length(1e6),
        "in" | "\"" => Q::length(25.4),
        "ft" | "'" => Q::length(304.8),
        "thou" | "mil" => Q::length(0.0254),
        "yd" => Q::length(914.4),
        "deg" | "°" => Q::angle(1.0),
        "rad" => Q::angle(180.0 / std::f64::consts::PI),
        "gon" => Q::angle(0.9),
        _ => return None,
    })
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let cs: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            if i < cs.len() && (cs[i] == 'e' || cs[i] == 'E') {
                let mut j = i + 1;
                if j < cs.len() && (cs[j] == '+' || cs[j] == '-') {
                    j += 1;
                }
                if j < cs.len() && cs[j].is_ascii_digit() {
                    i = j;
                    while i < cs.len() && cs[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let t: String = cs[st..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| format!("the number {t}"))?));
        } else if c == '<' && cs.get(i + 1) == Some(&'<') {
            let st = i + 2;
            let mut j = st;
            while j + 1 < cs.len() && !(cs[j] == '>' && cs[j + 1] == '>') {
                j += 1;
            }
            if j + 1 >= cs.len() {
                return Err("a label left open".into());
            }
            out.push(Tok::Label(cs[st..j].iter().collect()));
            i = j + 2;
        } else if c.is_alphabetic() || c == '_' || c == '°' || c == 'µ' {
            let st = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '°') {
                i += 1;
            }
            out.push(Tok::Word(cs[st..i].iter().collect()));
        } else if "+-*/^(),.[]\"'%".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else {
            return Err(format!("the character {c:?}"));
        }
    }
    Ok(out)
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn op(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Op(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn sum(&mut self) -> Result<Ex, String> {
        let mut a = self.product()?;
        loop {
            if self.op('+') {
                a = Ex::Bin('+', a.into(), self.product()?.into());
            } else if self.op('-') {
                a = Ex::Bin('-', a.into(), self.product()?.into());
            } else {
                return Ok(a);
            }
        }
    }
    fn product(&mut self) -> Result<Ex, String> {
        let mut a = self.unary()?;
        loop {
            if self.op('*') {
                a = Ex::Bin('*', a.into(), self.unary()?.into());
            } else if self.op('/') {
                a = Ex::Bin('/', a.into(), self.unary()?.into());
            } else if self.peek() == Some(&Tok::Op('%')) {
                return Err("the operator %".into());
            } else {
                return Ok(a);
            }
        }
    }
    fn unary(&mut self) -> Result<Ex, String> {
        if self.op('-') {
            return Ok(Ex::Neg(self.unary()?.into()));
        }
        if self.op('+') {
            return self.unary();
        }
        self.power()
    }
    fn power(&mut self) -> Result<Ex, String> {
        let a = self.atom()?;
        if self.op('^') {
            // right-associative, binds tighter than a sign on its left
            let b = self.unary()?;
            return Ok(Ex::Bin('^', a.into(), b.into()));
        }
        Ok(a)
    }
    fn atom(&mut self) -> Result<Ex, String> {
        match self.t.get(self.i).cloned() {
            Some(Tok::Num(v)) => {
                self.i += 1;
                let mut q = Q::plain(v);
                // a unit after the number (`10 mm`, `2in`, `30°`), or a quote mark (`2"`)
                match self.peek().cloned() {
                    Some(Tok::Word(w))
                        if unit(&w).is_some()
                            && !self
                                .t
                                .get(self.i + 1)
                                .is_some_and(|t| *t == Tok::Op('.') || *t == Tok::Op('(')) =>
                    {
                        let u = unit(&w).unwrap_or(Q::plain(1.0));
                        self.i += 1;
                        q = Q { v: v * u.v, ..u };
                    }
                    Some(Tok::Op(c @ ('"' | '\''))) => {
                        let u = unit(&c.to_string()).unwrap_or(Q::plain(1.0));
                        self.i += 1;
                        q = Q { v: v * u.v, ..u };
                    }
                    _ => {}
                }
                Ok(Ex::Num(q))
            }
            Some(Tok::Op('(')) => {
                self.i += 1;
                let e = self.sum()?;
                if !self.op(')') {
                    return Err("a bracket left open".into());
                }
                Ok(e)
            }
            Some(Tok::Op('.')) => {
                // `.Length`: the object's own
                self.i += 1;
                let path = self.path()?;
                Ok(Ex::Ref(Ref {
                    obj: None,
                    by_label: false,
                    path,
                }))
            }
            Some(Tok::Label(l)) => {
                self.i += 1;
                if !self.op('.') {
                    return Err(format!("<<{l}>> with nothing of it named"));
                }
                let path = self.path()?;
                Ok(Ex::Ref(Ref {
                    obj: Some(l),
                    by_label: true,
                    path,
                }))
            }
            Some(Tok::Word(w)) => {
                self.i += 1;
                if self.op('(') {
                    let mut args = vec![];
                    if !self.op(')') {
                        loop {
                            args.push(self.sum()?);
                            if self.op(')') {
                                break;
                            }
                            if !self.op(',') && !self.op(';') {
                                return Err(format!("{w}'s arguments"));
                            }
                        }
                    }
                    return Ok(Ex::Call(w, args));
                }
                if self.peek() == Some(&Tok::Op('#')) {
                    return Err("a reference to another document".into());
                }
                if self.op('.') {
                    let path = self.path()?;
                    return Ok(Ex::Ref(Ref {
                        obj: Some(w),
                        by_label: false,
                        path,
                    }));
                }
                if let Some(u) = unit(&w)
                    && w != "m"
                    && w != "in"
                {
                    // a unit alone: one of it (`mm`, `deg`)
                    return Ok(Ex::Num(u));
                }
                Ok(Ex::Ref(Ref {
                    obj: None,
                    by_label: false,
                    path: vec![w],
                }))
            }
            t => Err(format!("{t:?} where a value belongs")),
        }
    }
    /// `Constraints.height`, `Constraints[3]`, `Placement.Base.z`.
    fn path(&mut self) -> Result<Vec<String>, String> {
        let mut out = vec![];
        loop {
            match self.t.get(self.i).cloned() {
                Some(Tok::Word(w)) => {
                    self.i += 1;
                    out.push(w);
                }
                _ => return Err("a name after a dot".into()),
            }
            while self.op('[') {
                let Some(Tok::Num(k)) = self.t.get(self.i).cloned() else {
                    return Err("an index that is not a number".into());
                };
                self.i += 1;
                if !self.op(']') {
                    return Err("an index left open".into());
                }
                out.push(format!("[{}]", k as i64));
            }
            if !self.op('.') {
                return Ok(out);
            }
        }
    }
}

pub fn parse(s: &str) -> Result<Ex, String> {
    let t = lex(s)?;
    let mut p = P { t, i: 0 };
    let e = p.sum()?;
    if p.i != p.t.len() {
        return Err(format!("{:?} after the expression", p.t[p.i]));
    }
    Ok(e)
}

/// Every reference an expression makes.
pub fn refs(e: &Ex, out: &mut Vec<Ref>) {
    match e {
        Ex::Num(_) => {}
        Ex::Ref(r) => out.push(r.clone()),
        Ex::Neg(a) => refs(a, out),
        Ex::Bin(_, a, b) => {
            refs(a, out);
            refs(b, out);
        }
        Ex::Call(_, xs) => xs.iter().for_each(|x| refs(x, out)),
    }
}

/// Forge's dimensions as the importer writes them; `Any` is a bare number, which takes the other
/// side's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum D {
    Len,
    Ang,
    Count,
    Ratio,
    Area,
    Any,
}

/// What Forge makes of `a OP b` (interface/forge-lang's rules, as the importer uses them), or
/// None where it would refuse or this does not know.
pub fn dim(op: char, a: D, b: D) -> Option<D> {
    use D::*;
    match op {
        '+' | '-' => match (a, b) {
            (Any, x) | (x, Any) => Some(x),
            (x, y) if x == y && x != Area => Some(x),
            _ => None,
        },
        '*' => match (a, b) {
            (Any, x) | (x, Any) => Some(x),
            (Len, Ratio) | (Ratio, Len) | (Len, Count) | (Count, Len) => Some(Len),
            (Len, Len) => Some(Area),
            (Ratio, Ratio) => Some(Ratio),
            (Ang, Ratio) | (Ratio, Ang) | (Ang, Count) | (Count, Ang) => Some(Ang),
            (Count, Count) => Some(Count),
            _ => None,
        },
        '/' => match (a, b) {
            (Any, Count) => Some(Ratio),
            (x, Any) => Some(x),
            (Len, Len) | (Ang, Ang) | (Ratio, Ratio) => Some(Ratio),
            (Len, Ratio) | (Len, Count) => Some(Len),
            (Ang, Ratio) | (Ang, Count) => Some(Ang),
            (Area, Len) => Some(Len),
            _ => None,
        },
        '^' => match (a, b) {
            (Any, Any) | (Ratio, Any) => Some(a),
            _ => None,
        },
        _ => None,
    }
}

/// A number as Forge reads it (as `num` writes it), bracketed where it is negative.
pub fn lit(x: f64) -> String {
    let t = crate::py::num(x);
    if t.starts_with('-') { format!("({t})") } else { t }
}

/// An expression written for Forge: its text, its Forge dimension, its value (FreeCAD's), and how
/// tightly it binds (0 a sum, 1 a product, 2 a power or sign, 3 an atom).
#[derive(Clone, Debug)]
pub struct W {
    pub text: String,
    pub d: D,
    pub q: Q,
    prec: u8,
}

impl W {
    pub fn atom(text: String, d: D, q: Q) -> W {
        W { text, d, q, prec: 3 }
    }
    fn at(&self, p: u8) -> String {
        if self.prec < p {
            format!("({})", self.text)
        } else {
            self.text.clone()
        }
    }
    /// This as `want` where Forge can say it: a bare number is any; a ratio becomes a length or an
    /// angle by one of it (FreeCAD reads a plain number as mm or degrees where one is wanted).
    pub fn as_dim(self, want: D) -> Option<W> {
        if self.d == want || (self.d == D::Any && matches!(want, D::Len | D::Ratio | D::Any)) {
            return Some(self);
        }
        let unit = match (self.d, want) {
            (D::Ratio | D::Any, D::Len) => "1mm",
            (D::Ratio | D::Any, D::Ang) => "1deg",
            (D::Len, D::Ratio) => return Some(self.op('/', W::atom("1mm".into(), D::Len, Q::length(1.0)))),
            (D::Ang, D::Ratio) => return Some(self.op('/', W::atom("1deg".into(), D::Ang, Q::angle(1.0)))),
            _ => return None,
        };
        let d = if want == D::Len {
            Q::length(1.0)
        } else {
            Q::angle(1.0)
        };
        Some(W {
            text: format!("{} * {unit}", self.at(1)),
            d: want,
            q: Q { v: self.q.v, ..d },
            prec: 1,
        })
    }
    fn op(self, c: char, b: W) -> W {
        let (p, l, r) = match c {
            '+' | '-' => (0, self.at(0), b.at(1)),
            '*' => (1, self.at(1), b.at(2)),
            '/' => (1, self.at(1), b.at(2)),
            _ => (2, self.at(3), b.at(2)),
        };
        W {
            text: format!("{l} {c} {r}"),
            d: dim(c, self.d, b.d).unwrap_or(D::Any),
            q: self.q,
            prec: p,
        }
    }
}

/// What a reference stands for: its Forge name, dimension and value.
pub trait Resolve {
    fn resolve(&mut self, r: &Ref) -> Result<W, String>;
}

fn fmul(a: Q, b: Q) -> Q {
    Q {
        v: a.v * b.v,
        len: a.len + b.len,
        ang: a.ang + b.ang,
    }
}

/// `e` written for Forge (every reference through `res`) and its value as FreeCAD has it.
pub fn write(e: &Ex, res: &mut dyn Resolve) -> Result<W, String> {
    match e {
        Ex::Num(q) => {
            let (text, d) = if q.ang == 1 && q.len == 0 {
                (format!("{}deg", crate::py::num(q.v)), D::Ang)
            } else if q.unitless() || (q.len == 1 && q.ang == 0) {
                (lit(q.v), if q.unitless() { D::Any } else { D::Len })
            } else {
                return Err("a number of a unit Forge has no word for".into());
            };
            Ok(W::atom(text, d, *q))
        }
        Ex::Ref(r) => res.resolve(r),
        Ex::Neg(a) => {
            let a = write(a, res)?;
            Ok(W {
                text: format!("-{}", a.at(3)),
                d: a.d,
                q: Q { v: -a.q.v, ..a.q },
                prec: 2,
            })
        }
        Ex::Bin(c, a, b) => {
            let (a, b) = (write(a, res)?, write(b, res)?);
            let q = match c {
                '+' | '-' => {
                    // a plain number beside a length or angle is one of it, as FreeCAD reads it
                    let ok = a.q.same(&b.q) || a.q.unitless() || b.q.unitless();
                    if !ok {
                        return Err(format!("{} {c} {} adds unlike units", a.text, b.text));
                    }
                    let u = if a.q.unitless() { b.q } else { a.q };
                    let v = if *c == '+' { a.q.v + b.q.v } else { a.q.v - b.q.v };
                    Q { v, ..u }
                }
                '*' => fmul(a.q, b.q),
                '/' => {
                    if b.q.v == 0.0 {
                        return Err("a division by zero".into());
                    }
                    Q {
                        v: a.q.v / b.q.v,
                        len: a.q.len - b.q.len,
                        ang: a.q.ang - b.q.ang,
                    }
                }
                _ => {
                    if !b.q.unitless() || !a.q.unitless() {
                        return Err("a power of a quantity with units".into());
                    }
                    Q::plain(dmath::powf(a.q.v, b.q.v))
                }
            };
            // a unitless reference Forge holds as a length (a spreadsheet's plain number) beside
            // another: as FreeCAD multiplies them, a ratio
            let (mut a, mut b) = (a, b);
            if matches!(c, '*' | '/') && a.d == D::Len && b.d == D::Len {
                if a.q.unitless() {
                    a = a.as_dim(D::Ratio).ok_or("a ratio of a length")?;
                } else if b.q.unitless() {
                    b = b.as_dim(D::Ratio).ok_or("a ratio of a length")?;
                }
            }
            if matches!(c, '+' | '-') && a.d != b.d && a.d != D::Any && b.d != D::Any {
                // FreeCAD's plain number beside a length or angle
                if a.q.unitless() {
                    a = a.as_dim(b.d).ok_or("unlike units")?;
                } else if b.q.unitless() {
                    b = b.as_dim(a.d).ok_or("unlike units")?;
                }
            }
            if dim(*c, a.d, b.d).is_none() {
                return Err(format!(
                    "{} {c} {}: Forge's dimensions do not allow it",
                    a.text, b.text
                ));
            }
            let mut w = a.op(*c, b);
            w.q = q;
            Ok(w)
        }
        Ex::Call(f, xs) => {
            let mut ws = vec![];
            for x in xs {
                ws.push(write(x, res)?);
            }
            let one = |ws: &[W]| -> Result<W, String> {
                match ws {
                    [w] => Ok(w.clone()),
                    _ => Err(format!("{f} with {} arguments", ws.len())),
                }
            };
            let call = |name: &str, args: &[W], d: D, q: Q| -> W {
                let a: Vec<String> = args.iter().map(|w| w.text.clone()).collect();
                W::atom(format!("{name}({})", a.join(", ")), d, q)
            };
            match f.as_str() {
                "sin" | "cos" | "tan" => {
                    let a = one(&ws)?;
                    // FreeCAD's trig reads a plain number as degrees
                    if !(a.q.unitless() || (a.q.ang == 1 && a.q.len == 0)) {
                        return Err(format!("{f} of a length"));
                    }
                    let r = a.q.v * (std::f64::consts::PI / 180.0);
                    let (s, c) = dmath::sin_cos(r);
                    let v = match f.as_str() {
                        "sin" => s,
                        "cos" => c,
                        _ => s / c,
                    };
                    let a = if a.d == D::Ang {
                        a
                    } else if let Ex::Num(q) = &xs[0] {
                        W::atom(format!("{}deg", crate::py::num(q.v)), D::Ang, Q::angle(q.v))
                    } else {
                        a.as_dim(D::Ang).ok_or("an angle")?
                    };
                    Ok(call(f, &[a], D::Ratio, Q::plain(v)))
                }
                "asin" | "acos" | "atan" => {
                    let a = one(&ws)?;
                    if !a.q.unitless() {
                        return Err(format!("{f} of a quantity with units"));
                    }
                    let a = a.as_dim(D::Ratio).ok_or("a ratio")?;
                    let v = match f.as_str() {
                        "asin" => dmath::asin(a.q.v),
                        "acos" => dmath::acos(a.q.v),
                        _ => dmath::atan(a.q.v),
                    };
                    Ok(call(
                        f,
                        &[a],
                        D::Ang,
                        Q::angle(v * (180.0 / std::f64::consts::PI)),
                    ))
                }
                "atan2" => {
                    let [y, x] = &ws[..] else {
                        return Err("atan2 with other than two arguments".into());
                    };
                    if !y.q.same(&x.q) || dim('-', y.d, x.d).is_none() {
                        return Err("atan2 of unlike units".into());
                    }
                    let v = dmath::atan2(y.q.v, x.q.v) * (180.0 / std::f64::consts::PI);
                    Ok(call(f, &ws, D::Ang, Q::angle(v)))
                }
                "sqrt" => {
                    let a = one(&ws)?;
                    if a.q.len % 2 != 0 || a.q.ang != 0 || a.q.v < 0.0 {
                        return Err("sqrt of this".into());
                    }
                    let d = match a.d {
                        D::Area => D::Len,
                        D::Ratio | D::Any => a.d,
                        _ => return Err("sqrt of this".into()),
                    };
                    let q = Q {
                        v: a.q.v.sqrt(),
                        len: a.q.len / 2,
                        ang: 0,
                    };
                    Ok(call(f, &[a], d, q))
                }
                "abs" => {
                    let a = one(&ws)?;
                    let q = Q {
                        v: a.q.v.abs(),
                        ..a.q
                    };
                    Ok(call(f, std::slice::from_ref(&a), a.d, q))
                }
                "min" | "max" if ws.len() >= 2 => {
                    let mut d = ws[0].d;
                    for w in &ws[1..] {
                        if !w.q.same(&ws[0].q) {
                            return Err(format!("{f} of unlike units"));
                        }
                        d = dim('+', d, w.d).ok_or(format!("{f} of unlike units"))?;
                    }
                    let mut v = ws[0].q.v;
                    for w in &ws[1..] {
                        v = if f == "min" { v.min(w.q.v) } else { v.max(w.q.v) };
                    }
                    let q = Q { v, ..ws[0].q };
                    // Forge's min and max take two: nest them
                    let mut acc = ws[0].clone();
                    for w in &ws[1..] {
                        acc = call(f, &[acc, w.clone()], d, q);
                    }
                    Ok(acc)
                }
                "pi" if ws.is_empty() => Ok(W::atom("pi".into(), D::Ratio, Q::plain(std::f64::consts::PI))),
                _ => Err(format!("the function {f}, which Forge has no word for")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Names;
    impl Resolve for Names {
        fn resolve(&mut self, r: &Ref) -> Result<W, String> {
            match r.text().as_str() {
                "Spreadsheet.di" => Ok(W::atom("di".into(), D::Len, Q::plain(65.0))),
                "Sketch.Constraints.height" => Ok(W::atom("height".into(), D::Len, Q::length(7.9))),
                "Spreadsheet.n" => Ok(W::atom("n".into(), D::Count, Q::plain(6.0))),
                "<<Pad OuterFrame>>.Length" => Ok(W::atom("frame.d".into(), D::Len, Q::length(20.0))),
                t => Err(format!("unknown {t}")),
            }
        }
    }

    fn w(s: &str) -> Result<(String, D, f64), String> {
        let e = parse(s)?;
        let w = write(&e, &mut Names)?;
        Ok((w.text, w.d, w.q.v))
    }

    #[test]
    fn expressions_become_forge_text() {
        assert_eq!(
            w("Sketch.Constraints.height").unwrap(),
            ("height".into(), D::Len, 7.9)
        );
        assert_eq!(
            w("Spreadsheet.di / 2 * 1.5").unwrap(),
            ("di / 2 * 1.5".into(), D::Len, 48.75)
        );
        assert_eq!(
            w("<<Pad OuterFrame>>.Length - 1 mm").unwrap(),
            ("frame.d - 1".into(), D::Len, 19.0)
        );
        assert_eq!(
            w("-(Spreadsheet.di - 5) / 2").unwrap(),
            ("-(di - 5) / 2".into(), D::Len, -30.0)
        );
        let (t, d, v) = w("-7.75 * cos(60)").unwrap();
        assert_eq!((t.as_str(), d), ("-7.75 * cos(60deg)", D::Ratio));
        assert!((v + 3.875).abs() < 1e-12);
        assert_eq!(w("2 in").unwrap(), ("50.8".into(), D::Len, 50.8));
        assert_eq!(w("30 °").unwrap(), ("30deg".into(), D::Ang, 30.0));
        assert!(w("floor(Spreadsheet.di)").unwrap_err().contains("floor"));
        assert!(w("Spreadsheet.di * Spreadsheet.di").is_ok());
        assert_eq!(w("Spreadsheet.di * Spreadsheet.di").unwrap().0, "di / 1mm * di");
    }

    #[test]
    fn a_ratio_becomes_the_wanted_dimension() {
        let e = parse("(-7.75) * cos(60)").unwrap();
        let w = write(&e, &mut Names).unwrap().as_dim(D::Len).unwrap();
        assert_eq!(w.text, "-7.75 * cos(60deg) * 1mm");
        assert_eq!(w.d, D::Len);
    }

    #[test]
    fn labels_and_indices_parse() {
        let e = parse("Sketch.Constraints[3] + <<My Sheet>>.width").unwrap();
        let mut rs = vec![];
        refs(&e, &mut rs);
        assert_eq!(rs[0].path, vec!["Constraints", "[3]"]);
        assert_eq!(rs[1].obj.as_deref(), Some("My Sheet"));
        assert!(rs[1].by_label);
    }
}

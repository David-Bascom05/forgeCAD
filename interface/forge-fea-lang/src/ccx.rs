//! Common card formatting for the shell include and standalone CalculiX writers.
use forge_math::Point3;
use std::fmt::Write;

// CalculiX reads only the first 20 characters of each real data field.
pub fn write_real(out: &mut String, value: f64) -> Result<(), String> {
    if !value.is_finite() {
        return Err("nonfinite solver deck field".into());
    }
    let start = out.len();
    write!(out, "{value}").unwrap();
    if out.len() - start <= 20 {
        return Ok(());
    }
    out.truncate(start);
    write!(out, "{value:e}").unwrap();
    if out.len() - start <= 20 {
        return Ok(());
    }
    for precision in (12..=16).rev() {
        out.truncate(start);
        write!(out, "{value:.precision$e}").unwrap();
        if out.len() - start <= 20 && out[start..].parse::<f64>().is_ok_and(|n| n.is_finite()) {
            return Ok(());
        }
    }
    Err("real value exceeds solver field precision or range".into())
}

/// Return the coordinates CalculiX reads from our finite-width *NODE fields.
pub fn solver_point(scratch: &mut String, point: Point3) -> Result<Point3, String> {
    let mut number = |value| -> Result<f64, String> {
        scratch.clear();
        write_real(scratch, value)?;
        scratch.parse().map_err(|_| "invalid solver coordinate".into())
    };
    Ok(Point3::new(number(point.x)?, number(point.y)?, number(point.z)?))
}

pub fn node(out: &mut String, id: usize, p: Point3) -> Result<(), String> {
    write!(out, "{id}").unwrap();
    for v in [p.x, p.y, p.z] {
        out.push_str(", ");
        write_real(out, v)?;
    }
    out.push('\n');
    Ok(())
}

pub fn element(out: &mut String, id: usize, tri: [u32; 3]) {
    let [a, b, c] = tri.map(|v| v + 1);
    writeln!(out, "{id}, {a}, {b}, {c}").unwrap();
}

pub fn node_set(out: &mut String, name: &str, ids: &[u32]) {
    writeln!(out, "*NSET, NSET={name}").unwrap();
    for chunk in ids.chunks(16) {
        for (i, v) in chunk.iter().enumerate() {
            if i != 0 {
                out.push_str(", ");
            }
            write!(out, "{}", v + 1).unwrap();
        }
        out.push('\n');
    }
}

pub fn elastic(out: &mut String, name: &str, e: f64, nu: f64) -> Result<(), String> {
    writeln!(out, "*MATERIAL, NAME={name}\n*ELASTIC").unwrap();
    write_real(out, e)?;
    out.push_str(", ");
    write_real(out, nu)?;
    out.push('\n');
    Ok(())
}

pub fn section(out: &mut String, region: &str, material: &str, gauge: f64) -> Result<(), String> {
    writeln!(out, "*SHELL SECTION, ELSET={region}, MATERIAL={material}").unwrap();
    write_real(out, gauge)?;
    out.push('\n');
    Ok(())
}

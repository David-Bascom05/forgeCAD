//! Times in local time with the zone written (research/hosted/HOME.md §5: "Expires 7 Dec, 17:00
//! CET"; the audit log's times). On the desktop the zone is the system's: `TZ`, else
//! `/etc/localtime`, read as the TZif file it is (no crate); where there is none (Windows), UTC,
//! said as such. In a page it is the browser's.

/// The offset from UTC (seconds) and the zone's short name at `t` (seconds since 1970).
pub fn zone_at(t: u64) -> (i64, String) {
    #[cfg(target_arch = "wasm32")]
    {
        let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(t as f64 * 1000.0));
        // getTimezoneOffset is minutes *behind* UTC
        let off = -(d.get_timezone_offset() as i64) * 60;
        let name = super::web::zone_name(t).unwrap_or_else(|| offset_name(off));
        (off, name)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        tzif_file()
            .and_then(|b| tzif_at(&b, t as i64))
            .unwrap_or((0, "UTC".into()))
    }
}

/// "UTC+1", "UTC-5:30", "UTC" for an offset with no name of its own.
pub fn offset_name(off: i64) -> String {
    if off == 0 {
        return "UTC".into();
    }
    let (sign, a) = if off < 0 { ('-', -off) } else { ('+', off) };
    if a % 3600 == 0 {
        format!("UTC{sign}{}", a / 3600)
    } else {
        format!("UTC{sign}{}:{:02}", a / 3600, a % 3600 / 60)
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// (year, month 1-12, day, hour, minute) of a local second count.
fn civil(local: i64) -> (i64, usize, i64, i64, i64) {
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m as usize, d, secs / 3600, secs % 3600 / 60)
}

/// `t` in the zone at offset `off` named `zone`: "7 Dec, 17:00 CET" (the year too when it is not
/// `now`'s: "7 Dec 2027, 17:00 CET").
pub fn words_in(t: u64, now: u64, off: i64, zone: &str) -> String {
    let (y, m, d, h, min) = civil(t as i64 + off);
    let (ny, ..) = civil(now as i64 + off);
    let year = if y == ny { String::new() } else { format!(" {y}") };
    format!("{d} {}{year}, {h:02}:{min:02} {zone}", MONTHS[m - 1])
}

/// `t` in local time with the zone written: "7 Dec, 17:00 CET".
pub fn local(t: u64) -> String {
    let (off, zone) = zone_at(t);
    words_in(t, super::now_s(), off, &zone)
}

/// An invite's expiry: "Expires 7 Dec, 17:00 CET".
pub fn expires(t: u64) -> String {
    format!("Expires {}", local(t))
}

/// The zone's TZif file, as `TZ` or `/etc/localtime` name it.
#[cfg(not(target_arch = "wasm32"))]
fn tzif_file() -> Option<Vec<u8>> {
    let tz = std::env::var("TZ").ok();
    let path = match tz.as_deref().map(|z| z.trim_start_matches(':')) {
        None | Some("") => std::path::PathBuf::from("/etc/localtime"),
        Some("UTC" | "UTC0" | "GMT" | "GMT0" | "Etc/UTC") => return None,
        Some(z) if z.starts_with('/') => std::path::PathBuf::from(z),
        Some(z) if z.split('/').all(|p| !p.is_empty() && p != "..") => {
            std::path::Path::new("/usr/share/zoneinfo").join(z)
        }
        Some(_) => return None,
    };
    std::fs::read(path).ok()
}

/// The offset and short name a TZif file gives at `t` (RFC 8536: the 64-bit block of version 2
/// and later, else the 32-bit one).
pub fn tzif_at(b: &[u8], t: i64) -> Option<(i64, String)> {
    let be32 = |at: usize| -> Option<u32> { Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
    if b.get(0..4)? != b"TZif" {
        return None;
    }
    let counts = |at: usize| -> Option<[usize; 6]> {
        let mut c = [0usize; 6];
        for (k, v) in c.iter_mut().enumerate() {
            *v = be32(at + 20 + 4 * k)? as usize;
        }
        Some(c)
    };
    let c1 = counts(0)?;
    let (at, size, c) = if *b.get(4)? >= b'2' {
        // past the 32-bit block: its times, their types, the types, names, leap seconds, flags
        let v1 = c1[3] * 5 + c1[4] * 6 + c1[5] + c1[2] * 8 + c1[1] + c1[0];
        (44 + v1, 8, counts(44 + v1)?)
    } else {
        (0, 4, c1)
    };
    let [_, _, _, timecnt, typecnt, charcnt] = c;
    let data = at + 44;
    let times = data;
    let idx = times + timecnt * size;
    let types = idx + timecnt;
    let chars = types + typecnt * 6;
    if typecnt == 0 || b.len() < chars + charcnt {
        return None;
    }
    let time = |k: usize| -> i64 {
        let p = times + k * size;
        if size == 8 {
            i64::from_be_bytes(b[p..p + 8].try_into().unwrap_or([0; 8]))
        } else {
            i64::from(i32::from_be_bytes(b[p..p + 4].try_into().unwrap_or([0; 4])))
        }
    };
    // the last transition at or before t; before any, the first standard type
    let ty = (0..timecnt)
        .rev()
        .find(|&k| time(k) <= t)
        .map(|k| b[idx + k] as usize)
        .unwrap_or_else(|| (0..typecnt).find(|&k| b[types + k * 6 + 4] == 0).unwrap_or(0));
    if ty >= typecnt {
        return None;
    }
    let p = types + ty * 6;
    let off = i64::from(i32::from_be_bytes(b[p..p + 4].try_into().ok()?));
    let ai = b[p + 5] as usize;
    let name: String = b
        .get(chars + ai..chars + charcnt)?
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as char)
        .collect();
    // a numeric name ("+0530") says less than UTC+5:30
    let name = if name.is_empty() || name.starts_with(['+', '-']) {
        offset_name(off)
    } else {
        name
    };
    Some((off, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_words_carry_the_zone() {
        // 2026-12-07 16:00 UTC is 17:00 in CET
        let t = 1_796_659_200;
        assert_eq!(words_in(t, t, 3600, "CET"), "7 Dec, 17:00 CET");
        assert_eq!(words_in(t, t - 400 * 86_400, 0, "UTC"), "7 Dec 2026, 16:00 UTC");
        assert_eq!(offset_name(19_800), "UTC+5:30");
        assert_eq!(offset_name(-18_000), "UTC-5");
    }

    #[test]
    fn a_tzif_file_gives_the_offset_and_name() {
        // one transition at 0 to type 1 (CET, +3600); type 0 is LMT
        let mut v1 = vec![];
        v1.extend_from_slice(b"TZif2");
        v1.extend_from_slice(&[0; 15]);
        for c in [0u32, 0, 0, 1, 2, 8] {
            v1.extend_from_slice(&c.to_be_bytes());
        }
        let body32: Vec<u8> = [
            &0i32.to_be_bytes()[..],
            &[1],
            &800i32.to_be_bytes(),
            &[0, 0],
            &3600i32.to_be_bytes(),
            &[0, 4],
            b"LMT\0CET\0",
        ]
        .concat();
        let mut f = v1.clone();
        f.extend_from_slice(&body32);
        f.extend_from_slice(&v1);
        f.extend_from_slice(&0i64.to_be_bytes());
        f.extend_from_slice(&body32[4..]);
        assert_eq!(tzif_at(&f, 100), Some((3600, "CET".into())));
        assert_eq!(tzif_at(&f, -100), Some((800, "LMT".into())));
        // the system's own file reads, if there is one
        #[cfg(unix)]
        if let Ok(b) = std::fs::read("/etc/localtime") {
            assert!(tzif_at(&b, 1_796_659_200).is_some());
        }
    }
}

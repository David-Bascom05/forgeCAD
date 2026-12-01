//! A file the app made for the person to keep (a BOM's CSV or workbook, a drawing's PDF): the
//! host asks where, natively with the system's save dialog, and in the browser as a download.
//! Until the host takes it, it waits on `Shell::offer` (a headless test reads it there).

/// The bytes, what to call them, and where the save dialog starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// The file name suggested (`bracket-bom.xlsx`).
    pub name: String,
    /// The save dialog's filter label (`Excel workbook`).
    pub kind: &'static str,
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    /// The document's folder, where the dialog opens.
    pub dir: Option<std::path::PathBuf>,
    /// Printed (a PDF, by the system's print service) rather than saved.
    pub print: bool,
}

/// Natively: asks where, writes it there, and says what was done (empty when cancelled).
#[cfg(not(target_arch = "wasm32"))]
pub fn save_dialog(o: Offer) -> String {
    let mut d = rfd::FileDialog::new()
        .add_filter(o.kind, &[o.ext])
        .set_file_name(&o.name);
    if let Some(dir) = &o.dir {
        d = d.set_directory(dir);
    }
    match d.save_file() {
        Some(out) => {
            let out = out.with_extension(o.ext);
            match std::fs::write(&out, &o.bytes) {
                Ok(()) => format!("Exported {}", out.display()),
                Err(e) => format!("Not exported: {e}"),
            }
        }
        None => String::new(),
    }
}

/// Natively: the PDF handed to the system's print service (`lp` on Linux and macOS, the shell's
/// print verb on Windows), and what was done.
#[cfg(not(target_arch = "wasm32"))]
pub fn print(o: &Offer) -> String {
    let file = std::env::temp_dir().join(&o.name);
    if let Err(e) = std::fs::write(&file, &o.bytes) {
        return format!("Not printed: {e}");
    }
    let run = if cfg!(windows) {
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "Start-Process",
                "-Verb",
                "Print",
                "-FilePath",
            ])
            .arg(&file)
            .spawn()
    } else {
        std::process::Command::new("lp").arg(&file).spawn()
    };
    match run {
        Ok(_) => format!("Sent {} to the printer", o.name),
        Err(e) => format!("Not printed ({e}): {} is saved at {}", o.name, file.display()),
    }
}

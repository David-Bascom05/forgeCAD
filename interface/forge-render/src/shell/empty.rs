//! What shows with no document open is Home (`home/`); its Documents page took the old empty
//! view's New, New sheet metal part and Open. What stays here: the words for a link's file still
//! on its way.

/// What the page says while a link's file waits for the project: the status line's words, and
/// Documents' beside its spinner.
pub fn waiting_words(file: &str) -> String {
    format!("Loading project \u{b7} opening {file} when it's in")
}

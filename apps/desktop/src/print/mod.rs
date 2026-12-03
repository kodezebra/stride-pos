//! Printing: one A4 page at a time, with the document's content kept apart
//! from the geometry that places it and from the operating system's handoff.
//!
//! `receipt.rs` lays one sale out; `report.rs` lays out the lists a shop reads
//! from the other screens. Both share the page furniture in `layout.rs`, and
//! neither knows how a PDF reaches a printer — that is `dispatch.rs`.

use std::io;
use std::path::PathBuf;

pub mod dispatch;
pub mod layout;
pub mod receipt;
pub mod report;

/// Write PDF bytes to the temporary directory under a name the shop gave the
/// document. Both the receipt and the reports use this before they preview or
/// print, so a handoff never has to carry raw bytes across a dialog.
pub fn write_pdf(name: &str, pdf: &[u8]) -> io::Result<PathBuf> {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, pdf)?;
    Ok(path)
}

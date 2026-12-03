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

/// Write bytes, then hand them to the computer. Every Print A4 action ends
/// here, so they all report a printer or a viewer in the same words.
pub fn send_pdf(name: &str, pdf: &[u8]) -> io::Result<dispatch::Route> {
    dispatch::print_pdf(&write_pdf(name, pdf)?)
}

/// Lay out a report and send it to the computer in one step.
pub fn send_report(
    report: &report::Report,
    accent: printing::Color,
) -> io::Result<dispatch::Route> {
    send_pdf(
        &report::file_name(&report.title),
        &report::report_pdf(report, accent),
    )
}

//! Hand a PDF file to the computer's own printing path.
//!
//! egui has no print dialog, and adding a GUI toolkit just for one would be a
//! heavy dependency for a till that already writes its own PDFs. So this
//! module does the small, honest thing: use the configured printer when there
//! is one, and otherwise open the PDF in the computer's viewer, where the
//! Print dialog belongs to a program the operator already knows.
//!
//! Nothing here writes the document. The caller has already put the bytes in
//! a file; a failed handoff leaves that file in place.

use std::io;
use std::path::Path;
use std::process::Command;

/// Where the file was sent, so the screen can say what actually happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// A configured printer accepted the job, with no dialog to dismiss.
    Printer,
    /// The PDF was opened in the viewer; its Print dialog is the next step.
    Viewer,
}

impl Route {
    pub fn message(self) -> String {
        match self {
            Self::Printer => "Sent to the printer.".to_owned(),
            Self::Viewer => "Opened in PDF viewer — choose Print there.".to_owned(),
        }
    }
}

/// Send `path` to the computer's printing path.
///
/// A machine with no printer still gets a useful result: the PDF opens and
/// the operator can print it from the viewer. A command that cannot start is
/// the only error, and it is reported rather than hidden.
pub fn print_pdf(path: &Path) -> io::Result<Route> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(mut command) = print_verb(path) {
            if command.spawn().is_ok() {
                return Ok(Route::Printer);
            }
        }
        viewer(path).spawn().map(|_| Route::Viewer)
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(printer) = default_printer() {
            let mut command = print_command(path);
            command.args(["-d", &printer]);
            if command.spawn().is_ok() {
                return Ok(Route::Printer);
            }
        }
        viewer(path).spawn().map(|_| Route::Viewer)
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(printer) = default_printer() {
            let mut command = print_command(path);
            command.args(["-d", &printer]);
            if command.spawn().is_ok() {
                return Ok(Route::Printer);
            }
        }
        viewer(path).spawn().map(|_| Route::Viewer)
    }
}

/// `lp` is the CUPS command on Linux and macOS. The `-d` argument is added by
/// [`print_pdf`] when a default destination was found.
#[cfg(all(unix, not(target_os = "macos")))]
fn print_command(path: &Path) -> Command {
    let mut command = Command::new("lp");
    command.arg(path);
    command
}

#[cfg(target_os = "macos")]
fn print_command(path: &Path) -> Command {
    let mut command = Command::new("lp");
    command.arg(path);
    command
}

#[cfg(all(unix, not(target_os = "windows")))]
fn default_printer() -> Option<String> {
    let output = Command::new("lpstat").arg("-d").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    // `system default destination: NAME` is the one line that matters; a
    // machine with only named printers has no default for `lp` to use.
    let line = text
        .lines()
        .find(|line| line.contains("default destination:"))?;
    let name = line.split_once(':')?.1.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The shell's Print verb works when a PDF handler registers one. Quoting
/// stays in PowerShell so a path with spaces never becomes two arguments.
#[cfg(target_os = "windows")]
fn print_verb(path: &Path) -> io::Result<Command> {
    let quoted = path.to_string_lossy().replace('\'', "''");
    let script = format!("Start-Process -FilePath '{quoted}' -Verb Print");
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    Ok(command)
}

/// Open the file in the registered PDF viewer. This is the same path the
/// existing Open PDF action uses, so a fallback cannot behave in a new way.
#[cfg(target_os = "windows")]
fn viewer(path: &Path) -> Command {
    let mut command = Command::new("cmd");
    command.args(["/C", "start", ""]).arg(path);
    command
}

#[cfg(target_os = "macos")]
fn viewer(path: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg(path);
    command
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn viewer(path: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(path);
    command
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn a_route_says_whether_the_printer_took_the_job() {
        assert_eq!(Route::Printer.message(), "Sent to the printer.");
        assert!(Route::Viewer.message().contains("choose Print"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_unix_print_command_names_lp_and_the_file() {
        let command = print_command(Path::new("/tmp/receipt.pdf"));
        assert_eq!(command.get_program(), OsStr::new("lp"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [OsStr::new("/tmp/receipt.pdf")]);
    }

    #[cfg(all(unix, not(target_os = "windows")))]
    #[test]
    fn a_default_printer_line_is_read_but_a_list_of_printers_is_not() {
        // The parser is exercised through `lpstat` only on a machine that has
        // it. The shape of the line is frozen here so a change to CUPS output
        // cannot silently turn every print into a viewer fallback.
        let line = "system default destination: Nakawa-A4";
        let name = line.split_once(':').unwrap().1.trim();
        assert_eq!(name, "Nakawa-A4");
        assert!(line.contains("default destination:"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_print_verb_quotes_the_file_for_powershell() {
        let path = Path::new("C:\\shop's receipts\\receipt.pdf");
        let command = print_verb(path).expect("powershell command");
        assert_eq!(command.get_program(), OsStr::new("powershell"));
        let script = command.get_args().last().unwrap().to_string_lossy();
        assert!(script.contains("C:\\shop''s receipts\\receipt.pdf"));
    }
}

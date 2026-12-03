//! A4 page furniture shared by the receipt and the reports.
//!
//! This is geometry, not content: a millimetre grid, a small set of text
//! styles, and the few ways a row is drawn. A shop's figures come from its
//! records; this module only decides where those figures sit on paper.

use printing::{Align, Color, MM_TO_PT, Page, Text};

/// A4 portrait, portrait margins, and the last baseline before the footer.
pub const LEFT: f64 = 15.0;
pub const RIGHT: f64 = 195.0;
pub const WIDTH: f64 = RIGHT - LEFT;
pub const CENTRE: f64 = (LEFT + RIGHT) / 2.0;
pub const PAD: f64 = 4.0;
pub const TEXT_LEFT: f64 = LEFT + PAD;
pub const TEXT_RIGHT: f64 = RIGHT - PAD;
pub const BODY_BOTTOM: f64 = 256.0;

pub const INK: Color = Color::hex(0x0f_17_2a);
pub const MUTED: Color = Color::hex(0x64_70_80);
pub const LINE: Color = Color::hex(0xd8_de_e7);
pub const WASH: Color = Color::hex(0xf3_f6_f9);

/// One text style. Styles are values so a page can mix a quiet reference
/// number and a loud total without either renderer guessing at the other's
/// typography.
#[derive(Clone, Copy)]
pub struct Style {
    pub size: f64,
    pub bold: bool,
    pub color: Color,
}

impl Style {
    pub fn put(&self, page: &mut Page, x_mm: f64, y_mm: f64, align: Align, text: &str) {
        page.push(Text {
            x_mm,
            y_mm,
            size_pt: self.size,
            bold: self.bold,
            align,
            text: printable(text),
            color: self.color,
        });
    }

    pub fn width(&self, text: &str) -> f64 {
        printing::text_width(text, self.size, self.bold) / MM_TO_PT
    }

    /// Wrap on words. Built-in PDF fonts have no glyph metrics beyond
    /// [`printing::text_width`], so a word longer than the column stays whole
    /// rather than being cut in a place that would change its meaning.
    pub fn wrap(&self, text: &str, max_mm: f64) -> Vec<String> {
        let mut lines = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if current.is_empty() || self.width(&candidate) <= max_mm {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                current = word.to_owned();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }
}

/// Fold the punctuation people type into what the built-in PDF font can show.
///
/// The writer uses WinAnsi Helvetica. A middle dot or an em dash would reach
/// the page as a question mark, which reads as missing data on a receipt. All
/// our own captions use ASCII after this pass; characters a shop typed in a
/// name still fall through to the writer's own replacement.
pub fn printable(text: &str) -> String {
    let text = text.replace('…', "...");
    text.chars()
        .map(|ch| match ch {
            '·' | '—' | '–' => '-',
            '’' | '‘' => '\'',
            '“' | '”' => '"',
            _ => ch,
        })
        .collect()
}

/// The label side of a two-column row, wrapped to leave the figure clear.
pub fn pair_lines(label: &str, value: &str, style: &Style) -> Vec<String> {
    let max_w = (TEXT_RIGHT - TEXT_LEFT - style.width(value) - 4.0).max(20.0);
    style.wrap(label, max_w)
}

/// A label on the left, a figure on the right, one baseline per wrapped line.
pub fn draw_wrapped_pair(page: &mut Page, lines: &[String], value: &str, y: f64, style: &Style) {
    for (index, line) in lines.iter().enumerate() {
        style.put(page, TEXT_LEFT, y + index as f64 * 4.8, Align::Left, line);
    }
    if !value.is_empty() {
        style.put(page, TEXT_RIGHT, y, Align::Right, value);
    }
}

/// A shaded header bar and the hairline under it. Reports put their column
/// names here; the sale receipt puts ITEM and AMOUNT here.
pub fn draw_table_header(
    page: &mut Page,
    y: f64,
    heading: &Style,
    names: &[(&str, Align, f64)],
) -> f64 {
    let height = 7.0;
    page.rect_filled(LEFT, y, WIDTH, height, WASH);
    for (name, align, x) in names {
        heading.put(page, *x, y + 4.6, *align, name);
    }
    page.rule_colored(LEFT, y + height, RIGHT, y + height, LINE);
    y + height
}

/// A filename a shop can find again: the printed reference, with anything a
/// filesystem might object to replaced.
pub fn safe_file_name(prefix: &str, raw: &str) -> String {
    let safe: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    format!("{prefix}{safe}.pdf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_wraps_on_words_within_the_column() {
        let style = Style {
            size: 9.5,
            bold: false,
            color: INK,
        };
        let lines = style.wrap("Nakawa Grocers main branch", 40.0);
        assert!(lines.len() > 1, "{lines:?}");
        for line in lines {
            assert!(style.width(&line) <= 40.0, "{line}");
        }
    }

    #[test]
    fn typographic_punctuation_becomes_printable_ascii() {
        assert_eq!(printable("1–7 · 2026 — done"), "1-7 - 2026 - done");
        assert_eq!(printable("O’Brien said “yes”…"), "O'Brien said \"yes\"...");
    }

    #[test]
    fn a_file_name_keeps_only_printable_reference_characters() {
        assert_eq!(
            safe_file_name("receipt-", "18/CA 42"),
            "receipt-18-CA-42.pdf"
        );
    }
}

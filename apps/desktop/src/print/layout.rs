//! A4 page furniture shared by the receipt and the reports.
//!
//! This is geometry, not content: a millimetre grid, a small set of text
//! styles, and the few ways a row is drawn. A shop's figures come from its
//! records; this module only decides where those figures sit on paper.
//!
//! The house style is "Executive": a dark masthead across the top of the first
//! page, a compact continuation band on later pages, bordered statistic cards,
//! a dark table header, and a dark footer band. It is printed in ink only —
//! black, white and greys — so a mono or budget colour printer produces the
//! same document as the screen preview.

use printing::{Align, Color, MM_TO_PT, Page, Rect, Text};

use crate::receipt::Paper;
use crate::settings::Settings;

/// A4 portrait, portrait margins, and the bands that frame the content.
pub const PAGE_W: f64 = 210.0;
pub const PAGE_H: f64 = 297.0;
pub const LEFT: f64 = 15.0;
pub const RIGHT: f64 = 195.0;
pub const WIDTH: f64 = RIGHT - LEFT;
pub const CENTRE: f64 = (LEFT + RIGHT) / 2.0;
pub const PAD: f64 = 4.0;
pub const TEXT_LEFT: f64 = LEFT + PAD;
pub const TEXT_RIGHT: f64 = RIGHT - PAD;

/// Where content starts under the first-page masthead and where it must stop.
pub const BODY_TOP: f64 = 38.0;
pub const BODY_BOTTOM: f64 = 272.0;

/// The dark bands. A full-bleed band is the one place the page uses ink over
/// the whole margin, so the same document reads as a finished letterhead.
pub const BAND_TOP: f64 = 30.0;
pub const FOOTER_TOP: f64 = 282.0;
pub const FOOTER_Y: f64 = 289.5;

/// Ink-only palette. Every value is a neutral grey so the document does not
/// depend on a colour printer or on the till's on-screen accent.
pub const INK: Color = Color::hex(0x14_14_14);
pub const INK_SOFT: Color = Color::hex(0x3d_3d_3d);
pub const MUTED: Color = Color::hex(0x6b_6b_6b);
pub const LINE: Color = Color::hex(0xd6_d6_d6);
pub const WASH: Color = Color::hex(0xf1_f1_f1);
pub const ZEBRA: Color = Color::hex(0xf7_f7_f7);
pub const BAND: Color = Color::hex(0x1b_1b_1b);
pub const ON_BAND: Color = Color::hex(0xff_ff_ff);
pub const ON_BAND_MUTED: Color = Color::hex(0xc8_c8_c8);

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

/// The shop as it prints. The receipt already has a [`Paper`]; a report has no
/// paper of its own, so it borrows the same identity from the settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brand {
    pub shop: String,
    pub address: String,
    pub phone: String,
    pub tax: String,
}

impl Brand {
    pub fn new(
        shop: impl Into<String>,
        address: impl Into<String>,
        phone: impl Into<String>,
        tax: impl Into<String>,
    ) -> Self {
        Self {
            shop: shop.into(),
            address: address.into(),
            phone: phone.into(),
            tax: tax.into(),
        }
    }

    pub fn from_settings(settings: &Settings) -> Self {
        Self::new(
            settings.shop_name(),
            settings.receipt.address.trim(),
            settings.receipt.phone.trim(),
            settings.receipt.tax_number.trim(),
        )
    }

    pub fn from_paper(paper: &Paper<'_>) -> Self {
        Self::new(
            paper.shop,
            paper.address.trim(),
            paper.phone.trim(),
            paper.tax_number.trim(),
        )
    }

    /// The mark in the masthead: one or two letters, never an empty square.
    pub fn initials(&self) -> String {
        let mut out = String::new();
        for word in self.shop.split_whitespace() {
            if let Some(ch) = word.chars().next() {
                out.extend(ch.to_uppercase());
                if out.chars().count() == 2 {
                    break;
                }
            }
        }
        if out.chars().count() == 1
            && let Some(extra) = self.shop.chars().nth(1)
        {
            out.extend(extra.to_uppercase());
        }
        if out.is_empty() { "Z".to_owned() } else { out }
    }

    /// Address, telephone and tax number on one quiet line. Empty fields are
    /// dropped rather than leaving a separator around nothing.
    pub fn contact_line(&self) -> String {
        let mut parts = Vec::new();
        if !self.address.trim().is_empty() {
            parts.push(self.address.trim().to_owned());
        }
        if !self.phone.trim().is_empty() {
            parts.push(format!("Tel {}", self.phone.trim()));
        }
        if !self.tax.trim().is_empty() {
            parts.push(format!("Tax {}", self.tax.trim()));
        }
        parts.join("  |  ")
    }

    fn display_shop(&self) -> &str {
        let shop = self.shop.trim();
        if shop.is_empty() {
            crate::APP_NAME
        } else {
            shop
        }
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

/// The full masthead on the first page of a document.
///
/// Returns the first baseline the content may use. The mark is an outlined
/// square so it survives a photocopier; the shop name and its contact line sit
/// beside it, and the document's own name hangs from the right edge.
pub fn draw_masthead(page: &mut Page, brand: &Brand, kicker: &str, context: &str) -> f64 {
    page.rect_filled(0.0, 0.0, PAGE_W, BAND_TOP, BAND);

    page.push(Rect {
        x_mm: LEFT,
        y_mm: 8.5,
        width_mm: 13.0,
        height_mm: 13.0,
        width_pt: 0.8,
        fill: None,
        stroke: Some(ON_BAND),
    });
    Style {
        size: 9.5,
        bold: true,
        color: ON_BAND,
    }
    .put(page, LEFT + 6.5, 17.0, Align::Center, &brand.initials());

    let name_style = Style {
        size: 15.5,
        bold: true,
        color: ON_BAND,
    };
    let lines = name_style.wrap(brand.display_shop(), 98.0);
    let start = if lines.len() > 1 { 12.0 } else { 14.0 };
    for (index, line) in lines.iter().enumerate() {
        name_style.put(
            page,
            LEFT + 18.0,
            start + index as f64 * 6.2,
            Align::Left,
            line,
        );
    }
    let contact = brand.contact_line();
    if !contact.is_empty() {
        Style {
            size: 7.2,
            bold: false,
            color: ON_BAND_MUTED,
        }
        .put(
            page,
            LEFT + 18.0,
            start + lines.len() as f64 * 6.2 + 0.8,
            Align::Left,
            &contact,
        );
    }

    Style {
        size: 7.4,
        bold: true,
        color: ON_BAND,
    }
    .put(page, RIGHT, 13.0, Align::Right, kicker);
    if !context.trim().is_empty() {
        Style {
            size: 7.6,
            bold: false,
            color: ON_BAND_MUTED,
        }
        .put(page, RIGHT, 19.5, Align::Right, context);
    }

    BODY_TOP
}

/// A narrow dark band on every page after the first. It repeats whose document
/// this is and what it continues without spending a quarter of the page.
pub fn draw_continuation(page: &mut Page, brand: &Brand, document: &str) -> f64 {
    page.rect_filled(0.0, 0.0, PAGE_W, 10.0, BAND);
    Style {
        size: 7.4,
        bold: true,
        color: ON_BAND,
    }
    .put(page, LEFT, 6.6, Align::Left, brand.display_shop());
    Style {
        size: 7.4,
        bold: false,
        color: ON_BAND_MUTED,
    }
    .put(
        page,
        RIGHT,
        6.6,
        Align::Right,
        &format!("{document} - continued"),
    );
    18.0
}

/// The dark footer band. Shop on the left, the document's closing note in the
/// middle, the page count on the right, so every page can be put back in order.
pub fn draw_footer(
    page: &mut Page,
    brand: &Brand,
    note: &str,
    page_num: usize,
    total_pages: usize,
) {
    page.rect_filled(0.0, FOOTER_TOP, PAGE_W, PAGE_H - FOOTER_TOP, BAND);
    let quiet = Style {
        size: 7.0,
        bold: false,
        color: ON_BAND_MUTED,
    };
    quiet.put(page, LEFT, FOOTER_Y, Align::Left, brand.display_shop());
    if !note.trim().is_empty() {
        quiet.put(page, CENTRE, FOOTER_Y, Align::Center, note);
    }
    Style {
        size: 7.0,
        bold: true,
        color: ON_BAND,
    }
    .put(
        page,
        RIGHT,
        FOOTER_Y,
        Align::Right,
        &format!("Page {page_num} of {total_pages}"),
    );
}

/// A bordered statistic card: a small label above a value. Used for the receipt
/// reference, the buyer and the total, and for each report context figure.
/// The `printing` crate names the rectangle's corner, size, label and value
/// separately; grouping them into a struct at every call site would add noise
/// without clarifying this one primitive.
#[allow(clippy::too_many_arguments)]
pub fn draw_stat_card(
    page: &mut Page,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    label: &str,
    value: &str,
    value_style: &Style,
    align: Align,
) {
    // `printing` writes a filled-and-stroked rectangle as `re f S`, and `f`
    // clears the path before `S`, so the outline never appears. Draw the fill
    // and the outline as two rectangles until the shared crate is fixed.
    page.rect_filled(x, y, width, height, Color::WHITE);
    page.push(Rect {
        x_mm: x,
        y_mm: y,
        width_mm: width,
        height_mm: height,
        width_pt: 0.6,
        fill: None,
        stroke: Some(LINE),
    });
    Style {
        size: 6.6,
        bold: true,
        color: MUTED,
    }
    .put(page, x + 3.5, y + 5.4, Align::Left, label);
    let lines = value_style.wrap(value, (width - 7.0).max(10.0));
    for (index, line) in lines.iter().take(2).enumerate() {
        let text_x = match align {
            Align::Left => x + 3.5,
            Align::Center => x + width / 2.0,
            Align::Right => x + width - 3.5,
        };
        value_style.put(page, text_x, y + 12.6 + index as f64 * 4.5, align, line);
    }
}

/// A thin strip of labelled facts above the cards: date, cashier, item count.
/// The vertical rules are the only ornament; they keep three facts from reading
/// as one run-on sentence.
pub fn draw_meta_strip(page: &mut Page, y: f64, entries: &[(&str, &str)]) {
    if entries.is_empty() {
        return;
    }
    let zone = WIDTH / entries.len() as f64;
    for (index, (label, value)) in entries.iter().enumerate() {
        let x = LEFT + index as f64 * zone;
        if index > 0 {
            page.rule_colored(x, y - 1.5, x, y + 8.0, LINE);
        }
        Style {
            size: 6.4,
            bold: true,
            color: MUTED,
        }
        .put(
            page,
            x + if index == 0 { 0.0 } else { 3.0 },
            y,
            Align::Left,
            label,
        );
        Style {
            size: 9.0,
            bold: false,
            color: INK,
        }
        .put(
            page,
            x + if index == 0 { 0.0 } else { 3.0 },
            y + 5.2,
            Align::Left,
            value,
        );
    }
}

/// The dark column bar that opens a table. Reports put their column names here;
/// the sale receipt puts ITEM, QTY and AMOUNT here.
pub fn draw_dark_table_header(page: &mut Page, y: f64, names: &[(&str, Align, f64)]) -> f64 {
    let height = 7.5;
    page.rect_filled(LEFT, y, WIDTH, height, BAND);
    let style = Style {
        size: 7.0,
        bold: true,
        color: ON_BAND,
    };
    for (name, align, x) in names {
        style.put(page, *x, y + 5.1, *align, name);
    }
    y + height
}

/// The height [`draw_summary_card`] will need for this many rows and total.
/// Callers ask first so they can move to a new page before drawing a split card.
pub fn summary_card_height(rows: usize, has_total: bool) -> f64 {
    9.0 + rows as f64 * 4.9 + if has_total { 11.0 } else { 1.0 }
}

/// A bordered summary card with a dark total bar. The rows are adjustments or
/// subtotals; the last pair is the figure the reader is looking for.
pub fn draw_summary_card(
    page: &mut Page,
    x: f64,
    y: f64,
    width: f64,
    heading: &str,
    rows: &[(String, String)],
    total: Option<(&str, &str)>,
) -> f64 {
    let row_step = 4.9;
    let total_height = if total.is_some() { 11.0 } else { 1.0 };
    let height = 9.0 + rows.len() as f64 * row_step + total_height;
    page.rect_filled(x, y, width, height, WASH);
    page.push(Rect {
        x_mm: x,
        y_mm: y,
        width_mm: width,
        height_mm: height,
        width_pt: 0.6,
        fill: None,
        stroke: Some(LINE),
    });
    Style {
        size: 6.6,
        bold: true,
        color: MUTED,
    }
    .put(page, x + 3.5, y + 5.4, Align::Left, heading);

    let label_style = Style {
        size: 8.4,
        bold: false,
        color: INK_SOFT,
    };
    let value_style = Style {
        size: 8.4,
        bold: false,
        color: INK,
    };
    let mut cursor = y + 11.0;
    for (label, value) in rows {
        label_style.put(page, x + 3.5, cursor, Align::Left, label);
        value_style.put(page, x + width - 3.5, cursor, Align::Right, value);
        cursor += row_step;
    }

    if let Some((label, value)) = total {
        let bar_top = cursor - 1.2;
        page.rect_filled(x, bar_top, width, 10.0, BAND);
        Style {
            size: 8.2,
            bold: true,
            color: ON_BAND,
        }
        .put(page, x + 3.5, bar_top + 6.4, Align::Left, label);
        Style {
            size: 11.0,
            bold: true,
            color: ON_BAND,
        }
        .put(page, x + width - 3.5, bar_top + 6.6, Align::Right, value);
    }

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

    #[test]
    fn a_brand_mark_is_one_or_two_letters_from_the_shop_name() {
        assert_eq!(Brand::new("Nakawa Grocers", "", "", "").initials(), "NG");
        assert_eq!(Brand::new("Nakawa", "", "", "").initials(), "NA");
        assert_eq!(Brand::default().initials(), "Z");
    }

    #[test]
    fn a_brand_contact_line_drops_empty_fields() {
        let brand = Brand::new("Nakawa Grocers", "12 Main Rd", "", "TIN 1");
        assert_eq!(brand.contact_line(), "12 Main Rd  |  Tax TIN 1");
    }
}

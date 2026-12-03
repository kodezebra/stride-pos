//! Lists from the rest of the till, laid out on A4.
//!
//! A receipt has one shape; a day's takings, a credit list or a stock list do
//! not. They do share the same page furniture and the same rule as the receipt:
//! the content is built from the records the screen already shows, so a page
//! cannot quote a figure the operator did not see on the till.
//!
//! Reports carry the same "Executive" house style as the sale receipt: the
//! shop's dark masthead, bordered context cards, a dark table header, and a
//! summary card against the right edge. Ink only, so every report is legible on
//! any printer.

use printing::{Align, Document, Page};

use crate::print::layout::{
    BODY_BOTTOM, Brand, LEFT, LINE, MUTED, RIGHT, Style, TEXT_LEFT, WIDTH, ZEBRA,
    draw_continuation, draw_dark_table_header, draw_footer, draw_masthead, draw_stat_card,
    draw_summary_card, safe_file_name, summary_card_height,
};

/// One column of a report table. Weights split the width; the alignment says
/// which edge of the column the text hangs from.
#[derive(Clone, Debug)]
pub struct Column {
    pub label: String,
    pub align: Align,
    pub weight: f64,
}

impl Column {
    pub fn new(label: &str, align: Align, weight: f64) -> Self {
        Self {
            label: label.to_owned(),
            align,
            weight,
        }
    }
}

/// A printable list: a title, the window it covers, metadata, a table and the
/// figures that close it. Values are already formatted for the reader — the
/// money crate decides how a figure reads, this module only places it.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub title: String,
    pub context: String,
    pub brand: Brand,
    pub meta: Vec<(String, String)>,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
    pub totals: Vec<(String, String)>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            ..Self::default()
        }
    }

    pub fn context(mut self, context: impl Into<String>) -> Self {
        self.context = context.into();
        self
    }

    /// The shop identity every report page carries. Taking it from the settings
    /// here keeps the five report builders from each inventing a letterhead.
    pub fn brand_from_settings(mut self, settings: &crate::settings::Settings) -> Self {
        self.brand = Brand::from_settings(settings);
        self
    }

    pub fn meta(mut self, label: &str, value: impl Into<String>) -> Self {
        self.meta.push((label.to_owned(), value.into()));
        self
    }

    pub fn columns(mut self, columns: Vec<Column>) -> Self {
        self.columns = columns;
        self
    }

    pub fn row(mut self, cells: &[&str]) -> Self {
        self.rows
            .push(cells.iter().map(|cell| (*cell).to_owned()).collect());
        self
    }

    pub fn total(mut self, label: &str, value: impl Into<String>) -> Self {
        self.totals.push((label.to_owned(), value.into()));
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

/// Lay a report out on A4 and return the PDF bytes.
pub fn report_pdf(report: &Report) -> Vec<u8> {
    let title_style = Style {
        size: 19.0,
        bold: true,
        color: crate::print::layout::INK,
    };
    let small = Style {
        size: 8.0,
        bold: false,
        color: MUTED,
    };
    let body = Style {
        size: 9.2,
        bold: false,
        color: crate::print::layout::INK,
    };
    let card_value = Style {
        size: 9.6,
        bold: true,
        color: crate::print::layout::INK,
    };

    let columns = if report.columns.is_empty() {
        vec![Column::new("DETAIL", Align::Left, 1.0)]
    } else {
        report.columns.clone()
    };
    let edges = column_edges(&columns);
    let header: Vec<(&str, Align, f64)> = columns
        .iter()
        .zip(edges.iter())
        .map(|(column, (start, end))| {
            let x = match column.align {
                Align::Left => *start + 2.0,
                Align::Center => (*start + *end) / 2.0,
                Align::Right => *end - 2.0,
            };
            (column.label.as_str(), column.align, x)
        })
        .collect();

    let mut pages = vec![Page::a4()];
    // The report's period belongs beside its title, not repeated in the band.
    let mut y = draw_masthead(&mut pages[0], &report.brand, "REPORT", "");

    // The report's own name is the largest line on the page once the masthead
    // has established whose document this is.
    y += 4.0;
    for line in title_style.wrap(&report.title, 150.0) {
        title_style.put(&mut pages[0], LEFT, y + 3.0, Align::Left, &line);
        y += 7.2;
    }
    if !report.context.trim().is_empty() {
        small.put(&mut pages[0], LEFT, y + 3.0, Align::Left, &report.context);
        y += 5.5;
    }
    y += 4.0;

    // Context figures as cards rather than a grey panel: the same shape as the
    // receipt's reference cards, so the two documents read as one family.
    if !report.meta.is_empty() {
        let gap = 4.0;
        let columns_per_row = 3;
        let card_h = 16.0;
        let width = (WIDTH - gap * (columns_per_row - 1) as f64) / columns_per_row as f64;
        for (index, (label, value)) in report.meta.iter().enumerate() {
            let row = index / columns_per_row;
            let col = index % columns_per_row;
            draw_stat_card(
                pages.last_mut().unwrap(),
                LEFT + col as f64 * (width + gap),
                y + row as f64 * (card_h + gap),
                width,
                card_h,
                label,
                value,
                &card_value,
                Align::Left,
            );
        }
        let rows_used = report.meta.len().div_ceil(columns_per_row);
        y += rows_used as f64 * (card_h + gap) + 2.0;
    }

    y = draw_dark_table_header(pages.last_mut().unwrap(), y, &header);
    let mut row_index = 0usize;
    for row in &report.rows {
        let cells: Vec<Vec<(String, Align)>> = columns
            .iter()
            .zip(edges.iter())
            .zip(row.iter())
            .map(|((column, (start, end)), value)| {
                body.wrap(value, (*end - *start - 4.0).max(12.0))
                    .into_iter()
                    .map(|line| (line, column.align))
                    .collect()
            })
            .collect();
        let lines = cells.iter().map(Vec::len).max().unwrap_or(1);
        let height = lines.saturating_sub(1) as f64 * 4.8 + 7.4;
        if y + height > BODY_BOTTOM {
            y = new_page(&mut pages, &report.brand, &report.title);
            y = draw_dark_table_header(pages.last_mut().unwrap(), y, &header);
            row_index = 0;
        }
        let page = pages.last_mut().unwrap();
        if row_index % 2 == 1 {
            page.rect_filled(LEFT, y, WIDTH, height, ZEBRA);
        }
        for (cell, (start, end)) in cells.iter().zip(edges.iter()) {
            for (index, (line, align)) in cell.iter().enumerate() {
                let x = match align {
                    Align::Left => *start + 2.0,
                    Align::Center => (*start + *end) / 2.0,
                    Align::Right => *end - 2.0,
                };
                body.put(page, x, y + 4.9 + index as f64 * 4.8, *align, line);
            }
        }
        y += height;
        page.rule_colored(LEFT, y, RIGHT, y, LINE);
        row_index += 1;
    }

    // Totals hang from the right edge, with the report's notes in the space
    // beside them. Both are body content, not footer decoration.
    if !report.totals.is_empty() || !report.notes.is_empty() {
        y += 5.0;
        let card_width = 76.0;
        let card_x = RIGHT - card_width;
        let (summary_rows, total) = match report.totals.split_last() {
            Some((last, rest)) => (rest.to_vec(), Some((last.0.as_str(), last.1.as_str()))),
            None => (Vec::new(), None),
        };
        let card_height = if total.is_some() || !summary_rows.is_empty() {
            summary_card_height(summary_rows.len(), total.is_some())
        } else {
            0.0
        };
        let note_width = (card_x - LEFT - 10.0).max(40.0);
        let mut note_lines = Vec::new();
        for note in &report.notes {
            for line in small.wrap(note, note_width) {
                note_lines.push(line);
            }
        }
        let note_height = if note_lines.is_empty() {
            0.0
        } else {
            8.0 + note_lines.len() as f64 * 4.6
        };
        let block_height = card_height.max(note_height);
        if y + block_height > BODY_BOTTOM {
            y = new_page(&mut pages, &report.brand, &report.title);
        }
        let top = y;
        let page = pages.last_mut().unwrap();
        if card_height > 0.0 {
            draw_summary_card(
                page,
                card_x,
                top,
                card_width,
                "TOTALS",
                &summary_rows,
                total,
            );
        }
        if !note_lines.is_empty() {
            Style {
                size: 6.6,
                bold: true,
                color: MUTED,
            }
            .put(page, TEXT_LEFT, top + 5.4, Align::Left, "NOTES");
            for (index, line) in note_lines.iter().enumerate() {
                small.put(
                    page,
                    TEXT_LEFT,
                    top + 11.5 + index as f64 * 4.6,
                    Align::Left,
                    line,
                );
            }
        }
    }

    let total_pages = pages.len();
    for (index, page) in pages.iter_mut().enumerate() {
        draw_footer(page, &report.brand, "", index + 1, total_pages);
    }

    let mut pages = pages.into_iter();
    let mut document = Document::new(pages.next().expect("at least one page"));
    for page in pages {
        document.push(page);
    }
    document.to_pdf()
}

/// Column edges in millimetres, in the order the columns were declared.
fn column_edges(columns: &[Column]) -> Vec<(f64, f64)> {
    let total: f64 = columns.iter().map(|column| column.weight.max(0.1)).sum();
    let mut x = LEFT;
    columns
        .iter()
        .map(|column| {
            let width = WIDTH * column.weight.max(0.1) / total;
            let edges = (x, x + width);
            x += width;
            edges
        })
        .collect()
}

/// A continuation page keeps the shop band, the report name, and room for a
/// repeated table header so a loose page can be identified and read.
fn new_page(pages: &mut Vec<Page>, brand: &Brand, title: &str) -> f64 {
    let mut page = Page::a4();
    let y = draw_continuation(&mut page, brand, title);
    pages.push(page);
    y
}

/// A filename drawn from the title, safe for any filesystem.
pub fn file_name(title: &str) -> String {
    safe_file_name("report-", title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(rows: usize) -> Report {
        let mut report = Report::new("Day's takings")
            .context("1–7 December 2026")
            .meta("Till", "Front counter")
            .columns(vec![
                Column::new("ITEM", Align::Left, 3.0),
                Column::new("QTY", Align::Right, 1.0),
                Column::new("AMOUNT", Align::Right, 2.0),
            ])
            .total("Total", "271,000")
            .note("Thank you.");
        for index in 0..rows {
            report = report.row(&[&format!("Product {index}"), "2", "54,200"]);
        }
        report
    }

    fn content(pdf: &[u8]) -> String {
        String::from_utf8_lossy(pdf)
            .split("\nstream\n")
            .skip(1)
            .map(|chunk| chunk.split("endstream").next().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_report_is_an_a4_page_with_its_title_and_columns() {
        let text = content(&report_pdf(&report(2)));
        assert!(text.contains("Day's takings"), "{text}");
        assert!(text.contains("AMOUNT"), "{text}");
        assert!(text.contains("271,000"), "{text}");
        assert!(text.contains("Page 1 of 1"), "{text}");
    }

    #[test]
    fn a_long_report_continues_and_repeats_the_heading() {
        let text = content(&report_pdf(&report(60)));
        assert!(text.contains("Page 1 of 3"), "{text}");
        assert!(text.contains("Page 3 of 3"), "{text}");
        assert_eq!(text.matches("AMOUNT").count(), 3, "{text}");
    }

    #[test]
    fn a_report_is_ink_only() {
        let text = content(&report_pdf(&report(2)));
        assert!(text.contains("0.078 0.078 0.078 rg"), "{text}");
        assert!(text.contains("REPORT"), "{text}");
        assert!(text.contains("NOTES"), "{text}");
    }

    /// A real report for `pdfinfo` / `pdftoppm`; not part of the normal suite.
    #[test]
    #[ignore = "writes a sample PDF to /tmp/opencode"]
    fn dump_a4_report() {
        let mut sample = report(3);
        sample.brand = Brand::new(
            "Nakawa Grocers",
            "12 Main Rd, Kampala",
            "0700 123 456",
            "TIN 1000123456",
        );
        std::fs::write("/tmp/opencode/pos-a4-report.pdf", report_pdf(&sample))
            .expect("sample report PDF");
    }

    #[test]
    fn the_file_name_is_safe_and_names_the_report() {
        assert_eq!(file_name("Day's takings"), "report-Day-s-takings.pdf");
    }
}

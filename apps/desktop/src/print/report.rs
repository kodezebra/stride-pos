//! Lists from the rest of the till, laid out on A4.
//!
//! A receipt has one shape; a day's takings, a credit list or a stock list do
//! not. They do share the same page furniture and the same rule as the receipt:
//! the content is built from the records the screen already shows, so a page
//! cannot quote a figure the operator did not see on the till.

use printing::{Align, Color, Document, Page};

use crate::print::layout::{
    BODY_BOTTOM, CENTRE, INK, LEFT, LINE, MUTED, RIGHT, Style, TEXT_LEFT, TEXT_RIGHT, WASH, WIDTH,
    draw_table_header, draw_wrapped_pair, pair_lines, safe_file_name,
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
pub fn report_pdf(report: &Report, accent: Color) -> Vec<u8> {
    let title_style = Style {
        size: 19.0,
        bold: true,
        color: INK,
    };
    let small = Style {
        size: 8.5,
        bold: false,
        color: MUTED,
    };
    let heading = Style {
        size: 8.5,
        bold: true,
        color: MUTED,
    };
    let body = Style {
        size: 9.5,
        bold: false,
        color: INK,
    };
    let strong = Style {
        size: 10.0,
        bold: true,
        color: INK,
    };
    let loud = Style {
        size: 11.0,
        bold: true,
        color: accent,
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
    pages[0].rect_filled(LEFT, 14.0, WIDTH, 1.4, accent);
    let mut y = 26.0;
    for line in title_style.wrap(&report.title, WIDTH) {
        title_style.put(&mut pages[0], CENTRE, y, Align::Center, &line);
        y += 7.0;
    }
    if !report.context.trim().is_empty() {
        small.put(
            &mut pages[0],
            CENTRE,
            y + 1.0,
            Align::Center,
            &report.context,
        );
        y += 6.0;
    }
    y += 3.0;

    if !report.meta.is_empty() {
        let row_step = 5.2;
        let top = y - 3.5;
        let height = report.meta.len() as f64 * row_step + 4.0;
        pages[0].rect_filled(LEFT, top, WIDTH, height, WASH);
        for (index, (label, value)) in report.meta.iter().enumerate() {
            let baseline = top + row_step + index as f64 * row_step;
            small.put(&mut pages[0], TEXT_LEFT, baseline, Align::Left, label);
            if !value.is_empty() {
                body.put(&mut pages[0], TEXT_RIGHT, baseline, Align::Right, value);
            }
        }
        y = top + height + 5.0;
    }

    y = draw_table_header(pages.last_mut().unwrap(), y, &heading, &header);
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
        let height = lines.saturating_sub(1) as f64 * 5.0 + 8.0;
        if y + height > BODY_BOTTOM {
            y = new_page(&mut pages, &report.title, accent);
            y = draw_table_header(pages.last_mut().unwrap(), y, &heading, &header);
        }
        let page = pages.last_mut().unwrap();
        for (cell, (start, end)) in cells.iter().zip(edges.iter()) {
            for (index, (line, align)) in cell.iter().enumerate() {
                let x = match align {
                    Align::Left => *start + 2.0,
                    Align::Center => (*start + *end) / 2.0,
                    Align::Right => *end - 2.0,
                };
                body.put(page, x, y + 5.0 + index as f64 * 5.0, *align, line);
            }
        }
        y += height;
        page.rule_colored(LEFT, y - 3.0, RIGHT, y - 3.0, LINE);
    }

    if !report.totals.is_empty() {
        y += 4.0;
        for (index, (label, value)) in report.totals.iter().enumerate() {
            let last = index + 1 == report.totals.len();
            let style = if last { &loud } else { &strong };
            if y + 12.0 > BODY_BOTTOM {
                y = new_page(&mut pages, &report.title, accent);
            }
            let page = pages.last_mut().unwrap();
            if last {
                page.rect_filled(LEFT, y - 2.0, WIDTH, 10.0, WASH);
                page.rect_filled(LEFT, y - 2.0, 1.2, 10.0, accent);
            }
            let lines = pair_lines(label, value, style);
            draw_wrapped_pair(page, &lines, value, y + 5.0, style);
            y += if last { 13.0 } else { lines.len() as f64 * 5.2 };
        }
    }

    let total_pages = pages.len();
    for (index, page) in pages.iter_mut().enumerate() {
        page.rule_colored(LEFT, 268.0, RIGHT, 268.0, LINE);
        for (line, note) in report.notes.iter().enumerate() {
            small.put(page, CENTRE, 275.0 + line as f64 * 5.0, Align::Center, note);
        }
        small.put(
            page,
            RIGHT,
            289.0,
            Align::Right,
            &format!("Page {} of {}", index + 1, total_pages),
        );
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

/// A continuation page keeps the report title and a light header rule.
fn new_page(pages: &mut Vec<Page>, title: &str, accent: Color) -> f64 {
    let mut page = Page::a4();
    page.rect_filled(LEFT, 14.0, WIDTH, 1.4, accent);
    Style {
        size: 8.5,
        bold: false,
        color: MUTED,
    }
    .put(
        &mut page,
        LEFT,
        26.0,
        Align::Left,
        &format!("{title} — continued"),
    );
    page.rule_colored(LEFT, 30.0, RIGHT, 30.0, LINE);
    pages.push(page);
    38.0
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
        let text = content(&report_pdf(&report(2), INK));
        assert!(text.contains("Day's takings"), "{text}");
        assert!(text.contains("AMOUNT"), "{text}");
        assert!(text.contains("271,000"), "{text}");
        assert!(text.contains("Page 1 of 1"), "{text}");
    }

    #[test]
    fn a_long_report_continues_and_repeats_the_heading() {
        let text = content(&report_pdf(&report(60), INK));
        assert!(text.contains("Page 1 of 3"), "{text}");
        assert!(text.contains("Page 3 of 3"), "{text}");
        assert_eq!(text.matches("AMOUNT").count(), 3, "{text}");
    }

    /// A real report for `pdfinfo` / `pdftoppm`; not part of the normal suite.
    #[test]
    #[ignore = "writes a sample PDF to /tmp/opencode"]
    fn dump_a4_report() {
        std::fs::write(
            "/tmp/opencode/pos-a4-report.pdf",
            report_pdf(&report(3), INK),
        )
        .expect("sample report PDF");
    }

    #[test]
    fn the_file_name_is_safe_and_names_the_report() {
        assert_eq!(file_name("Day's takings"), "report-Day-s-takings.pdf");
    }
}

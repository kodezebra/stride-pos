//! One sale on A4 paper.
//!
//! The receipt's [`crate::receipt::rows`] are the content; this module decides
//! where each row sits and asks `printing` for the PDF bytes. Keeping the two
//! apart means a shop can move its prices, its credit rules or its footer
//! without touching the page geometry, and a page-margin fix cannot change what
//! the slip says.
//!
//! A4 is the first paper size. Thermal 80 mm and 58 mm come later, from the
//! same rows.
//!
//! The sale is laid out in the house "Executive" style: a dark masthead, three
//! statistic cards (receipt, buyer, total), a three-column item table, tender
//! and a summary card side by side, then a marked credit panel when the sale
//! was on account. It is ink only, so the same page prints on any printer.

use std::io;
use std::path::Path;

use money::Currency;
use printing::{Align, Document, Page};

use crate::db::SaleDetail;
use crate::print::layout::{
    BODY_BOTTOM, Brand, CENTRE, FOOTER_TOP, INK, LEFT, LINE, MUTED, RIGHT, Style, TEXT_LEFT,
    TEXT_RIGHT, WASH, WIDTH, ZEBRA, draw_continuation, draw_dark_table_header, draw_footer,
    draw_masthead, draw_meta_strip, draw_stat_card, draw_summary_card, safe_file_name,
    summary_card_height,
};
use crate::receipt::{Paper, Row};

/// One printed line of the sale, split into the three table columns.
struct ItemLine {
    name: String,
    qty: String,
    amount: String,
}

struct CreditBlock {
    settled: String,
    balance: String,
    detail: Option<String>,
    note: Option<String>,
}

/// What the sale says, read back from the rows the receipt already produced.
///
/// The rows are the single source of the document. Parsing them here means the
/// page cannot invent a customer, a total or a tender that the till did not
/// record; it only chooses where those facts sit.
struct Facts {
    receipt: String,
    date: String,
    time: String,
    items: String,
    cashier: String,
    customer: Option<String>,
    lines: Vec<ItemLine>,
    adjustments: Vec<(String, String)>,
    total: Option<(String, String)>,
    payments: Vec<(String, String)>,
    credit: Option<CreditBlock>,
}

/// Lay one sale out on A4 and return the PDF bytes.
///
/// `reprint` says the slip is being printed from the archive rather than handed
/// to the customer at the till. The credit block then carries a note, because
/// its balance is the balance now and not the balance on the sale date.
pub fn sale_pdf(
    detail: &SaleDetail,
    paper: &Paper<'_>,
    currency: Currency,
    reprint: bool,
) -> Vec<u8> {
    let note = reprint.then_some("as of printing, not the sale date");
    let rows = crate::receipt::rows(detail, paper, currency, note);
    // rows() ends with a blank before the policy and footer. Those belong at
    // the foot of the last page, not wherever the last item happened to land.
    let split = rows
        .iter()
        .rposition(|row| matches!(row, Row::Blank))
        .unwrap_or(rows.len());
    let (body, tail) = rows.split_at(split);
    let closing: Vec<String> = tail
        .iter()
        .filter_map(|row| match row {
            Row::Centered(line) => Some(line.clone()),
            _ => None,
        })
        .collect();

    let facts = facts(body, detail);
    let brand = Brand::from_paper(paper);
    let document = format!("Receipt {}", facts.receipt);

    let small = Style {
        size: 7.6,
        bold: false,
        color: MUTED,
    };
    let body_style = Style {
        size: 9.2,
        bold: false,
        color: INK,
    };
    let strong = Style {
        size: 9.6,
        bold: true,
        color: INK,
    };
    let card_value = Style {
        size: 9.6,
        bold: true,
        color: INK,
    };
    let loud = Style {
        size: 13.0,
        bold: true,
        color: INK,
    };

    let mut pages = vec![Page::a4()];
    let kicker = if detail.is_on_credit || detail.tax_minor > 0 {
        "TAX INVOICE"
    } else {
        "RECEIPT"
    };
    let mut y = draw_masthead(&mut pages[0], &brand, kicker, &facts.date);

    let issued = match (facts.date.trim(), facts.time.trim()) {
        ("", "") => "-".to_owned(),
        ("", time) => time.to_owned(),
        (date, "") => date.to_owned(),
        (date, time) => format!("{date} - {time}"),
    };
    let cashier = if facts.cashier.trim().is_empty() {
        "-"
    } else {
        facts.cashier.trim()
    };
    let items = if facts.items.trim().is_empty() {
        "-"
    } else {
        facts.items.trim()
    };
    draw_meta_strip(
        &mut pages[0],
        y + 2.0,
        &[("ISSUED", &issued), ("CASHIER", cashier), ("ITEMS", items)],
    );
    y += 11.0;

    // Three cards: what this document is, who it is for, and what it comes to.
    // The total gets more width and a louder face because it is the one figure
    // every reader looks for first.
    let gap = 4.0;
    let first_w = 56.0;
    let second_w = 74.0;
    let third_w = WIDTH - first_w - second_w - gap * 2.0;
    let card_h = 19.0;
    draw_stat_card(
        &mut pages[0],
        LEFT,
        y,
        first_w,
        card_h,
        kicker,
        &facts.receipt,
        &card_value,
        Align::Left,
    );
    draw_stat_card(
        &mut pages[0],
        LEFT + first_w + gap,
        y,
        second_w,
        card_h,
        "BILLED TO",
        facts.customer.as_deref().unwrap_or("Walk-in customer"),
        &card_value,
        Align::Left,
    );
    let (total_label, total_value) = match &facts.credit {
        Some(credit) if detail.balance_minor > 0 => ("BALANCE DUE", credit.balance.clone()),
        _ => (
            "TOTAL PAID",
            facts
                .total
                .as_ref()
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| "-".to_owned()),
        ),
    };
    draw_stat_card(
        &mut pages[0],
        LEFT + first_w + second_w + gap * 2.0,
        y,
        third_w,
        card_h,
        total_label,
        &total_value,
        &loud,
        Align::Right,
    );
    y += card_h + 8.0;

    // Item table: ITEM, QTY and AMOUNT. The quantity is split out of the row's
    // existing "2× Flat white" label so the table reads as columns without the
    // receipt module having to grow a second content model.
    let header = |page: &mut Page, top: f64| {
        draw_dark_table_header(
            page,
            top,
            &[
                ("ITEM", Align::Left, TEXT_LEFT),
                ("QTY", Align::Right, LEFT + WIDTH * 5.0 / 7.0 - 2.0),
                ("AMOUNT", Align::Right, TEXT_RIGHT),
            ],
        )
    };
    if y + 14.0 > BODY_BOTTOM {
        y = new_page(&mut pages, &brand, &document);
    }
    y = header(pages.last_mut().unwrap(), y);

    let item_width = WIDTH * 4.0 / 7.0 - 6.0;
    let qty_right = LEFT + WIDTH * 5.0 / 7.0 - 2.0;
    let mut row_index = 0usize;
    for item in &facts.lines {
        let lines = body_style.wrap(&item.name, item_width);
        let row_height = lines.len().saturating_sub(1) as f64 * 4.6 + 7.4;
        if y + row_height > BODY_BOTTOM {
            y = new_page(&mut pages, &brand, &document);
            y = header(pages.last_mut().unwrap(), y);
            row_index = 0;
        }
        let page = pages.last_mut().unwrap();
        if row_index % 2 == 1 {
            page.rect_filled(LEFT, y, WIDTH, row_height, ZEBRA);
        }
        for (index, line) in lines.iter().enumerate() {
            body_style.put(
                page,
                TEXT_LEFT,
                y + 4.9 + index as f64 * 4.6,
                Align::Left,
                line,
            );
        }
        body_style.put(page, qty_right, y + 4.9, Align::Right, &item.qty);
        strong.put(page, TEXT_RIGHT, y + 4.9, Align::Right, &item.amount);
        y += row_height;
        page.rule_colored(LEFT, y, RIGHT, y, LINE);
        row_index += 1;
    }
    y += 5.0;

    // Tender on the left, arithmetic on the right. Keeping them apart stops a
    // long list of tenders from pushing the total down the page.
    let summary_rows = &facts.adjustments;
    let summary_total = facts
        .total
        .as_ref()
        .map(|(label, value)| (label.as_str(), value.as_str()));
    let summary_height = summary_card_height(summary_rows.len(), summary_total.is_some());
    let payment_height = if facts.payments.is_empty() {
        0.0
    } else {
        8.0 + facts.payments.len() as f64 * 5.0
    };
    let block_height = summary_height.max(payment_height);
    if y + block_height > BODY_BOTTOM {
        y = new_page(&mut pages, &brand, &document);
    }
    let block_top = y;

    let page = pages.last_mut().unwrap();
    if facts.payments.is_empty() {
        small.put(page, TEXT_LEFT, block_top + 3.0, Align::Left, "PAYMENT");
        small.put(
            page,
            TEXT_LEFT,
            block_top + 8.5,
            Align::Left,
            "No tender recorded.",
        );
    } else {
        small.put(page, TEXT_LEFT, block_top + 3.0, Align::Left, "PAYMENT");
        for (index, (label, value)) in facts.payments.iter().enumerate() {
            let row_y = block_top + 9.0 + index as f64 * 5.0;
            body_style.put(page, TEXT_LEFT, row_y, Align::Left, label);
            body_style.put(page, LEFT + 104.0, row_y, Align::Right, value);
        }
    }

    let summary_x = RIGHT - 74.0;
    let summary_end = draw_summary_card(
        page,
        summary_x,
        block_top,
        74.0,
        "SUMMARY",
        summary_rows,
        summary_total,
    );
    y = block_top.max(summary_end) + 6.0;

    // A credit sale is a callout: it cannot be mistaken for a cash receipt,
    // even when the balance has since been settled.
    if let Some(credit) = &facts.credit {
        let height = 23.0
            + if credit.detail.is_some() { 5.0 } else { 0.0 }
            + if credit.note.is_some() { 5.0 } else { 0.0 };
        if y + height > BODY_BOTTOM {
            y = new_page(&mut pages, &brand, &document);
        }
        let page = pages.last_mut().unwrap();
        page.rect_filled(LEFT, y, WIDTH, height, WASH);
        page.rect_filled(LEFT, y, 1.4, height, INK);
        page.rule_colored(LEFT, y + height, RIGHT, y + height, LINE);
        Style {
            size: 8.4,
            bold: true,
            color: INK,
        }
        .put(page, TEXT_LEFT, y + 6.5, Align::Left, "CREDIT SALE");
        small.put(page, TEXT_LEFT, y + 13.5, Align::Left, "Settled so far");
        body_style.put(page, TEXT_RIGHT, y + 13.5, Align::Right, &credit.settled);
        strong.put(page, TEXT_LEFT, y + 19.0, Align::Left, "Balance due");
        Style {
            size: 11.0,
            bold: true,
            color: INK,
        }
        .put(page, TEXT_RIGHT, y + 19.0, Align::Right, &credit.balance);
        let mut note_y = y + 24.5;
        if let Some(detail) = &credit.detail {
            small.put(page, TEXT_LEFT, note_y, Align::Left, detail);
            note_y += 5.0;
        }
        if let Some(note) = &credit.note {
            small.put(page, TEXT_LEFT, note_y, Align::Left, note);
        }
        y += height + 6.0;
    }

    // Policy and thank-you sit just above the footer band on the last page.
    let closing_style = Style {
        size: 8.0,
        bold: false,
        color: MUTED,
    };
    let mut closing_lines = Vec::new();
    for line in &closing {
        for wrapped in closing_style.wrap(line, 150.0) {
            closing_lines.push(wrapped);
        }
    }
    if !closing_lines.is_empty() {
        let closing_height = closing_lines.len() as f64 * 4.4 + 4.0;
        if y + closing_height > FOOTER_TOP - 2.0 {
            y = new_page(&mut pages, &brand, &document);
        }
        let mut closing_y = (FOOTER_TOP - 2.0 - closing_height).max(y + 4.0);
        for line in closing_lines {
            closing_style.put(
                pages.last_mut().unwrap(),
                CENTRE,
                closing_y + 4.4,
                Align::Center,
                &line,
            );
            closing_y += 4.4;
        }
    }

    let total_pages = pages.len();
    for (index, page) in pages.iter_mut().enumerate() {
        draw_footer(page, &brand, "", index + 1, total_pages);
    }

    let mut pages = pages.into_iter();
    let mut document = Document::new(pages.next().expect("at least one page"));
    for page in pages {
        document.push(page);
    }
    document.to_pdf()
}

/// Read the printed rows back into the facts the new layout needs.
fn facts(body: &[Row], detail: &SaleDetail) -> Facts {
    let fallback = detail
        .receipt_no
        .clone()
        .unwrap_or_else(|| format!("#{}", detail.id));
    let mut out = Facts {
        receipt: fallback,
        date: String::new(),
        time: String::new(),
        items: String::new(),
        cashier: String::new(),
        customer: None,
        lines: Vec::new(),
        adjustments: Vec::new(),
        total: None,
        payments: Vec::new(),
        credit: None,
    };

    let mut i = 0;
    if matches!(body.first(), Some(Row::Shop(_))) {
        i = 1;
    }
    while matches!(body.get(i), Some(Row::Centered(_))) {
        i += 1;
    }
    if matches!(body.get(i), Some(Row::Blank)) {
        i += 1;
    }

    // First pair: the receipt number and its date.
    if let Some(Row::Pair { label, value, .. }) = body.get(i) {
        out.receipt = label.strip_prefix("Receipt #").unwrap_or(label).to_owned();
        out.date = value.clone();
        i += 1;
    }
    // Second pair: "14:03 · 4 items" and the cashier.
    if let Some(Row::Pair { label, value, .. }) = body.get(i) {
        match label.split_once('·').or_else(|| label.split_once(" - ")) {
            Some((time, items)) => {
                out.time = time.trim().to_owned();
                out.items = items.trim().to_owned();
            }
            None => out.time = label.trim().to_owned(),
        }
        out.cashier = value
            .strip_prefix("Cashier: ")
            .unwrap_or(value)
            .trim()
            .to_owned();
        i += 1;
    }
    // An optional named buyer arrives as a pair with no figure.
    if let Some(Row::Pair { label, value, .. }) = body.get(i)
        && value.trim().is_empty()
    {
        out.customer = Some(label.clone());
        i += 1;
    }
    if matches!(body.get(i), Some(Row::Divider)) {
        i += 1;
    }

    // Items until the divider that closes the table.
    while i < body.len() {
        match &body[i] {
            Row::Pair { label, value, .. } => {
                let (name, qty) = split_item(label);
                out.lines.push(ItemLine {
                    name,
                    qty,
                    amount: value.clone(),
                });
            }
            Row::Bare(text) => out.lines.push(ItemLine {
                name: text.clone(),
                qty: String::new(),
                amount: String::new(),
            }),
            _ => break,
        }
        i += 1;
    }
    if matches!(body.get(i), Some(Row::Divider)) {
        i += 1;
    }

    // Adjustments, the strong total, then tender and the credit block.
    while i < body.len() {
        match &body[i] {
            Row::Pair {
                label,
                value,
                strong,
            } => {
                if *strong {
                    out.total = Some((label.clone(), value.clone()));
                } else if out.total.is_none() {
                    out.adjustments.push((label.clone(), value.clone()));
                } else {
                    out.payments.push((label.clone(), value.clone()));
                }
            }
            Row::Credit {
                settled,
                balance,
                detail,
                note,
            } => {
                out.credit = Some(CreditBlock {
                    settled: settled.clone(),
                    balance: balance.clone(),
                    detail: detail.clone(),
                    note: note.clone(),
                });
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Split an item label such as "2× Flat white" into its quantity and name. A
/// label that does not carry a quantity stays whole rather than losing words.
fn split_item(label: &str) -> (String, String) {
    if let Some((qty, name)) = label.split_once('×') {
        let qty = qty.trim();
        if !qty.is_empty() {
            return (name.trim().to_owned(), qty.to_owned());
        }
    }
    (label.to_owned(), String::new())
}

/// A continuation page keeps the shop band, a compact document name and a
/// repeated table header so a loose second page is still identifiable.
fn new_page(pages: &mut Vec<Page>, brand: &Brand, document: &str) -> f64 {
    let mut page = Page::a4();
    let y = draw_continuation(&mut page, brand, document);
    pages.push(page);
    y
}

/// A filename a shop can find again: the printed receipt number.
pub fn file_name(detail: &SaleDetail) -> String {
    let printed = detail
        .receipt_no
        .clone()
        .unwrap_or_else(|| format!("#{}", detail.id));
    safe_file_name("receipt-", &printed)
}

/// Write the PDF to the system temporary directory so it can be previewed
/// without choosing a save location first.
pub fn write_preview(detail: &SaleDetail, pdf: &[u8]) -> io::Result<std::path::PathBuf> {
    crate::print::write_pdf(&file_name(detail), pdf)
}

/// Write the PDF to the system temporary directory and open it in the
/// computer's PDF viewer.
pub fn preview_pdf(detail: &SaleDetail, pdf: &[u8]) -> io::Result<std::path::PathBuf> {
    let path = write_preview(detail, pdf)?;
    open_in_viewer(&path)?;
    Ok(path)
}

/// Open the saved file in the computer's own PDF viewer. A machine without one
/// still keeps the file; only the convenience of opening it is lost.
pub fn open_in_viewer(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(path).spawn();

    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{DetailLine, PaidBy};
    use money::Currency;

    fn paper() -> Paper<'static> {
        Paper {
            shop: "Nakawa Grocers",
            address: "12 Main Rd, Kampala",
            phone: "0700 123 456",
            tax_number: "TIN 1000123456",
            return_policy: "Exchanges within 7 days with this receipt.",
            footer: "Thank you for shopping with us.",
            show_cashier: true,
        }
    }

    fn sale() -> SaleDetail {
        let mut detail = crate::receipt::sample();
        detail.receipt_no = Some("18CA-20261102-042".to_owned());
        detail
    }

    fn content(pdf: &[u8]) -> String {
        String::from_utf8_lossy(pdf)
            .split("\nstream\n")
            .skip(1)
            .map(|chunk| chunk.split("endstream").next().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_sale_prints_on_one_a4_page() {
        let pdf = sale_pdf(&sale(), &paper(), Currency::UGX, false);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/MediaBox [0 0 595.276 841.890]"));
        assert!(text.contains("/Count 1"));
        assert!(content(&pdf).contains("Nakawa Grocers"));
    }

    #[test]
    fn the_layout_is_ink_only_and_uses_table_headings() {
        let content = content(&sale_pdf(&sale(), &paper(), Currency::UGX, false));
        assert!(content.contains("0.078 0.078 0.078 rg"), "{content}");
        assert!(!content.contains("0.059 0.463 0.431 rg"), "{content}");
        assert!(content.contains("RECEIPT"), "{content}");
        assert!(content.contains("ITEM"), "{content}");
        assert!(content.contains("QTY"), "{content}");
        assert!(content.contains("AMOUNT"), "{content}");
        assert!(content.contains("Page 1 of 1"), "{content}");
    }

    #[test]
    fn a_credit_sale_is_marked_and_shows_both_amounts() {
        let mut detail = sale();
        detail.is_on_credit = true;
        detail.settled_minor = 2_790;
        detail.balance_minor = 12_000;
        let content = content(&sale_pdf(&detail, &paper(), Currency::UGX, true));

        assert!(content.contains("CREDIT SALE"), "{content}");
        assert!(content.contains("Settled so far"), "{content}");
        assert!(content.contains("2,790"), "{content}");
        assert!(content.contains("12,000"), "{content}");
        assert!(content.contains("as of printing"), "{content}");
    }

    #[test]
    fn a_settled_credit_sale_is_still_marked() {
        let mut detail = sale();
        detail.is_on_credit = true;
        detail.settled_minor = detail.paid_minor;
        detail.balance_minor = 0;
        let content = content(&sale_pdf(&detail, &paper(), Currency::UGX, false));
        assert!(content.contains("CREDIT SALE"));
        assert!(content.contains("Balance due"));
        assert!(!content.contains("as of printing"));
    }

    #[test]
    fn a_long_sale_continues_on_a_second_page() {
        let mut detail = sale();
        detail.lines = (0..40)
            .map(|i| DetailLine {
                name: format!("Item {i}"),
                qty: 1,
                unit_minor: 1_000,
                total_minor: 1_000,
                unit_factor: 1,
                unit_label: None,
            })
            .collect();
        let pdf = sale_pdf(&detail, &paper(), Currency::UGX, false);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 2"), "{text}");
        let content = content(&pdf);
        assert!(content.contains("continued"), "{content}");
        assert!(content.contains("Page 1 of 2"), "{content}");
        assert!(content.contains("Page 2 of 2"), "{content}");
    }

    #[test]
    fn two_tenders_and_a_reference_stay_on_the_pdf() {
        let mut detail = sale();
        detail.payments = vec![
            PaidBy {
                method: "cash".to_owned(),
                amount_minor: 4_000,
                tendered_minor: 5_000,
                change_minor: 1_000,
                reference: None,
            },
            PaidBy {
                method: "mtn_momo".to_owned(),
                amount_minor: 8_750,
                tendered_minor: 8_750,
                change_minor: 0,
                reference: Some("TXN-4471".to_owned()),
            },
        ];
        let text = content(&sale_pdf(&detail, &paper(), Currency::UGX, false));
        assert!(text.contains("Paid by Cash"), "{text}");
        assert!(text.contains("Paid by MTN MoMo"), "{text}");
        assert!(text.contains("TXN-4471"), "{text}");
        assert!(text.contains("PAYMENT"), "{text}");
    }

    #[test]
    fn a_taxed_sale_is_labelled_a_tax_invoice() {
        let mut detail = sale();
        detail.tax_minor = 1_340;
        let text = content(&sale_pdf(&detail, &paper(), Currency::UGX, false));
        assert!(text.contains("TAX INVOICE"), "{text}");
        assert!(!text.contains("RECEIPT)"), "{text}");
    }

    #[test]
    fn a_credit_sale_names_the_buyer_on_the_invoice() {
        let mut detail = sale();
        detail.is_on_credit = true;
        detail.customer_name = Some("Nakawa School".to_owned());
        let text = content(&sale_pdf(&detail, &paper(), Currency::UGX, true));
        assert!(text.contains("BILLED TO"), "{text}");
        assert!(text.contains("Nakawa School"), "{text}");
        assert!(text.contains("TAX INVOICE"), "{text}");
    }

    /// Write a real sale to a file for `pdfinfo` / `pdftoppm`; no printer needed.
    /// Ignored by the normal suite because it writes outside the test directory.
    #[test]
    #[ignore = "writes a sample PDF to /tmp/opencode"]
    fn dump_a4_sample() {
        let mut detail = sale();
        detail.is_on_credit = true;
        detail.settled_minor = 2_790;
        detail.balance_minor = 12_000;
        std::fs::write(
            "/tmp/opencode/pos-a4-receipt.pdf",
            sale_pdf(&detail, &paper(), Currency::UGX, true),
        )
        .expect("sample PDF");
    }

    #[test]
    fn the_filename_uses_the_printed_number_and_is_safe() {
        let mut detail = sale();
        assert_eq!(file_name(&detail), "receipt-18CA-20261102-042.pdf");
        detail.receipt_no = Some("18/CA 42".to_owned());
        assert_eq!(file_name(&detail), "receipt-18-CA-42.pdf");
    }

    #[test]
    fn write_preview_writes_pdf_to_temp_dir() {
        let detail = sale();
        let pdf = sale_pdf(&detail, &paper(), Currency::UGX, true);
        let path = write_preview(&detail, &pdf).expect("write preview");
        assert_eq!(path, std::env::temp_dir().join(file_name(&detail)));
        assert_eq!(std::fs::read(&path).expect("read preview"), pdf);
        let _ = std::fs::remove_file(&path);
    }
}

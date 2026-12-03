//! The receipt, drawn once.
//!
//! Two screens show a sale: the confirmation after payment and the record
//! behind a row in Sales. They are the same paper, so they share this block —
//! shop, lines, money — in the order a receipt prints it. Two renderers would
//! drift, and a shop whose till and whose archive disagree about a sale has no
//! record at all.
//!
//! The order follows the trade, not the schema: merchant first, because the
//! customer's copy has to say whose shop this is; then what was bought; then
//! the money, subtotal before total and the change last, because that is the
//! figure the customer counts on the way out. Square and Shopify print the
//! same sequence, and a cashier reading ours should not have to learn a second
//! one.
//!
//! Amounts are what the sale recorded — `qty × unit` as charged, the rounding
//! the customer actually paid — never a re-derivation that could disagree with
//! the ledger.

use money::{Currency, Money};
use ui_kit::components;
use ui_kit::theme;
use ui_kit::tokens::{SPACING, TYPE};
use ui_shell::egui;

use crate::db::{DetailLine, PaidBy, SaleDetail};
use crate::settings::ReceiptDetails;

/// The paper around a sale: whose shop it is, how to reach them, and the lines
/// that close the slip.
///
/// Kept apart from [`SaleDetail`] because the same sale can be reprinted after
/// the shop moves premises or changes its returns policy. The sale is the
/// record; this is the letterhead it is printed on.
pub struct Paper<'a> {
    pub shop: &'a str,
    pub address: &'a str,
    pub phone: &'a str,
    pub tax_number: &'a str,
    pub return_policy: &'a str,
    pub footer: &'a str,
    pub show_cashier: bool,
}

impl<'a> Paper<'a> {
    pub fn from_receipt(shop: &'a str, receipt: &'a ReceiptDetails) -> Self {
        Self {
            shop,
            address: &receipt.address,
            phone: &receipt.phone,
            tax_number: &receipt.tax_number,
            return_policy: &receipt.return_policy,
            footer: receipt.footer_text(),
            show_cashier: receipt.show_cashier,
        }
    }

    fn footer_text(&self) -> &str {
        let footer = self.footer.trim();
        if footer.is_empty() {
            "Thank you."
        } else {
            footer
        }
    }
}

/// One line of the canonical slip, in the order a customer reads it.
///
/// Both the clipboard text and the A4 PDF render these rows. Keeping the
/// content in one place matters most for the conditional lines — tax, rounding,
/// a second tender, an unsettled credit sale — because two renderers that each
/// decide whether to print one are two receipts that disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// The merchant, centred and emphasised.
    Shop(String),
    /// A centred secondary line: address, phone, tax id, policy, footer.
    Centered(String),
    /// A label on the left and a figure on the right.
    Pair {
        label: String,
        value: String,
        strong: bool,
    },
    /// A line that stands alone, such as "no line items were recorded".
    Bare(String),
    /// Vertical air.
    Blank,
    /// A section break; text renders it as a blank line, paper as a rule.
    Divider,
    /// A credit sale always gets a marked block, even once settled.
    Credit {
        settled: String,
        balance: String,
        /// Terms, due date and invoice number on one short line.
        detail: Option<String>,
        note: Option<String>,
    },
}

/// The whole slip, as ordered content.
///
/// `note` is a short qualifier for a reprint, where the balance on paper is the
/// balance now rather than the balance when the sale was rung up. A text slip
/// handed to a customer at the till passes `None`.
/// Terms, due date and invoice number for a credit sale's printed block.
fn credit_detail(detail: &SaleDetail) -> Option<String> {
    if !detail.is_on_credit {
        return None;
    }
    let invoice = detail
        .invoice_no
        .clone()
        .unwrap_or_else(|| format!("#{}", detail.id));
    let terms = crate::db::terms_label(&detail.terms);
    match detail.due_date.as_deref() {
        Some(date) => {
            let parts: Vec<&str> = date.split('-').collect();
            let due = if parts.len() == 3 {
                format!("{}/{}/{}", parts[2], parts[1], parts[0])
            } else {
                date.to_owned()
            };
            Some(format!("{terms} · due {due} · inv {invoice}"))
        }
        // A sale settled on receipt has no due date to print. Inventing one
        // would put a dash where a customer expects a date.
        None => Some(format!("{terms} · inv {invoice}")),
    }
}

pub fn rows(
    detail: &SaleDetail,
    paper: &Paper<'_>,
    currency: Currency,
    note: Option<&str>,
) -> Vec<Row> {
    let mut out = Vec::new();

    out.push(Row::Shop(
        non_empty(paper.shop).unwrap_or(crate::APP_NAME).to_owned(),
    ));
    for line in [
        non_empty(paper.address).map(str::to_owned),
        non_empty(paper.phone).map(|phone| format!("Tel: {phone}")),
        non_empty(paper.tax_number).map(|tax| format!("Tax/VAT: {tax}")),
    ]
    .into_iter()
    .flatten()
    {
        out.push(Row::Centered(line));
    }
    out.push(Row::Blank);

    let (date, time) = stamp_parts(&detail.created_at);
    out.push(Row::Pair {
        label: receipt_number(detail),
        value: date,
        strong: false,
    });
    let left = meta_left(&time, detail);
    let right = if paper.show_cashier {
        cashier(detail)
    } else {
        String::new()
    };
    out.push(Row::Pair {
        label: left,
        value: right,
        strong: false,
    });
    if let Some(name) = detail.customer_name.as_deref().and_then(non_empty) {
        out.push(Row::Pair {
            label: name.to_owned(),
            value: String::new(),
            strong: false,
        });
    }
    out.push(Row::Divider);

    if detail.lines.is_empty() {
        out.push(Row::Bare(
            "No line items were recorded on this sale.".to_owned(),
        ));
    }
    for line in &detail.lines {
        out.push(Row::Pair {
            label: item_label(line),
            value: amount(line.total_minor, currency),
            strong: false,
        });
    }
    out.push(Row::Divider);

    if detail.discount_minor > 0 || detail.rounding_minor != 0 {
        out.push(Row::Pair {
            label: "Subtotal".to_owned(),
            value: amount(detail.total_minor + detail.discount_minor, currency),
            strong: false,
        });
    }
    if detail.discount_minor > 0 {
        out.push(Row::Pair {
            label: discount_label(detail),
            value: amount(-detail.discount_minor, currency),
            strong: false,
        });
    }
    if detail.tax_minor > 0 {
        out.push(Row::Pair {
            label: "Pre-tax".to_owned(),
            value: amount(detail.total_minor - detail.tax_minor, currency),
            strong: false,
        });
        out.push(Row::Pair {
            label: format!("Tax (@ {}%)", detail.tax_minor * 100 / detail.total_minor),
            value: amount(detail.tax_minor, currency),
            strong: false,
        });
    }
    if detail.rounding_minor != 0 {
        out.push(Row::Pair {
            label: if detail.rounding_minor < 0 {
                "Rounded down".to_owned()
            } else {
                "Rounded up".to_owned()
            },
            value: amount(detail.rounding_minor, currency),
            strong: false,
        });
    }
    out.push(Row::Pair {
        label: format!("Total ({})", currency.code()),
        value: amount(detail.paid_minor, currency),
        strong: true,
    });

    if detail.payments.is_empty() {
        if detail.tendered_minor != 0 {
            out.push(Row::Pair {
                label: format!("Paid by {}", detail.method),
                value: amount(detail.tendered_minor, currency),
                strong: false,
            });
        }
    } else {
        for payment in &detail.payments {
            out.push(Row::Pair {
                label: format!(
                    "Paid by {}",
                    crate::state::payment_method_label(&payment.method)
                ),
                value: amount(payment.tendered_minor, currency),
                strong: false,
            });
            if let Some(reference) = &payment.reference {
                out.push(Row::Pair {
                    label: "Ref".to_owned(),
                    value: reference.clone(),
                    strong: false,
                });
            }
        }
    }
    if detail.change_minor != 0 {
        out.push(Row::Pair {
            label: "Change".to_owned(),
            value: amount(detail.change_minor, currency),
            strong: false,
        });
    }
    if detail.is_on_credit {
        out.push(Row::Credit {
            settled: amount(detail.settled_minor, currency),
            balance: amount(detail.balance_minor, currency),
            detail: credit_detail(detail),
            note: note.map(str::to_owned),
        });
    }

    out.push(Row::Blank);
    if let Some(policy) = non_empty(paper.return_policy) {
        out.push(Row::Centered(policy.to_owned()));
    }
    out.push(Row::Centered(paper.footer_text().to_owned()));
    out
}

/// A short, realistic sale for Settings → Receipt. Deliberately not a real
/// sale: a preview that borrowed the last sale would disappear on a fresh till
/// and change under the owner while they typed.
pub fn sample() -> SaleDetail {
    SaleDetail {
        id: 1042,
        receipt_no: Some("18CA-20261102-042".to_owned()),
        cashier: Some("Amina".to_owned()),
        created_at: "02/11/2026 14:03".to_owned(),
        total_minor: 14_750,
        discount_minor: 0,
        discount_bp: 0,
        price_mode: "retail".to_owned(),
        customer_name: None,
        customer_id: None,
        is_on_credit: false,
        terms: "cash".to_owned(),
        due_date: None,
        invoice_no: None,
        rounding_minor: 0,
        tax_minor: 0,
        paid_minor: 14_750,
        method: "cash".to_owned(),
        payments: vec![PaidBy {
            method: "cash".to_owned(),
            amount_minor: 14_750,
            tendered_minor: 20_000,
            change_minor: 5_250,
            reference: None,
        }],
        tendered_minor: 20_000,
        change_minor: 5_250,
        settled_minor: 14_750,
        balance_minor: 0,
        lines: vec![
            DetailLine {
                name: "Flat white".to_owned(),
                qty: 2,
                unit_minor: 3_500,
                total_minor: 7_000,
                unit_factor: 1,
                unit_label: None,
            },
            DetailLine {
                name: "Cinnamon roll".to_owned(),
                qty: 1,
                unit_minor: 3_250,
                total_minor: 3_250,
                unit_factor: 1,
                unit_label: None,
            },
            DetailLine {
                name: "Orange juice".to_owned(),
                qty: 1,
                unit_minor: 4_500,
                total_minor: 4_500,
                unit_factor: 1,
                unit_label: None,
            },
        ],
    }
}

/// Draw the receipt for one recorded sale.
///
/// Takes the currency rather than the whole [`crate::state::State`] so both
/// callers can hold their own borrow while the modal is open, and the shop name
/// rather than reading settings, so the preview can show a name that has not
/// been saved yet.
///
/// `with_change` is false on the till's confirmation, which prints the change
/// as its own callout above the slip: the same figure twice on one screen reads
/// as two different amounts, and the cashier needs it where the eye lands, not
/// at the end of a scroll.
pub fn body(
    ui: &mut egui::Ui,
    detail: &SaleDetail,
    paper: &Paper<'_>,
    currency: Currency,
    with_change: bool,
) {
    let palette = theme::current(ui.ctx());
    let text = egui::Color32::from(palette.text);
    let muted = egui::Color32::from(palette.text_muted);

    // The merchant is the one centred thing on the page: on paper it is the
    // letterhead, and it is what makes the slip identifiable in a drawer full
    // of them.
    let shop = non_empty(paper.shop).unwrap_or(crate::APP_NAME);
    ui.vertical_centered(|ui| {
        ui.label(components::semibold(shop).size(TYPE.body).color(text));
        for line in [
            non_empty(paper.address).map(str::to_owned),
            non_empty(paper.phone).map(|phone| format!("Tel: {phone}")),
            non_empty(paper.tax_number).map(|tax| format!("Tax/VAT: {tax}")),
        ]
        .into_iter()
        .flatten()
        {
            ui.add(
                egui::Label::new(egui::RichText::new(line).size(TYPE.small).color(muted)).wrap(),
            );
        }
    });
    ui.add_space(SPACING.xs);

    // Two compact key-value rows instead of one label per fact. Four stacked
    // lines of metadata cost a third of a narrow slip before the first item,
    // and the customer only needs to find the receipt number and the cashier.
    let (date, time) = stamp_parts(&detail.created_at);
    let number = receipt_number(detail);
    meta_row(ui, &number, &date);
    let left = meta_left(&time, detail);
    let right = if paper.show_cashier {
        cashier(detail)
    } else {
        String::new()
    };
    if !left.is_empty() || !right.is_empty() {
        meta_row(ui, &left, &right);
    }
    if let Some(name) = detail.customer_name.as_deref().and_then(non_empty) {
        meta_row(ui, name, "");
    }
    ui.add_space(SPACING.xs);

    components::divider(ui);

    if detail.lines.is_empty() {
        components::caption(ui, "No line items were recorded on this sale.");
    }
    for line in &detail.lines {
        item(ui, line, currency);
    }

    components::divider(ui);

    // The shelf total earns a line whenever a figure below it moves: a discount
    // takes money off, and rounding moves the cash. Without either it would only
    // repeat the total a centimetre below it. It is the sum of the lines, so the
    // slip reconciles from the top down.
    if detail.discount_minor > 0 || detail.rounding_minor != 0 {
        row(
            ui,
            "Subtotal",
            &amount(detail.total_minor + detail.discount_minor, currency),
            Weight::Plain,
        );
    }

    // The discount sits above the tax breakdown because it changes what the
    // customer pays: tax was backed out of the discounted total, and a reader
    // who meets the tax first cannot reconcile the two.
    if detail.discount_minor > 0 {
        row(
            ui,
            &discount_label(detail),
            &amount(-detail.discount_minor, currency),
            Weight::Plain,
        );
    }

    // When the till charges tax, the shelf price is tax-inclusive: the receipt
    // backs the tax out of the total so the customer can see what the shop
    // keeps and what goes to the authority. Zero tax means no line — some small
    // stores are not VAT-registered.
    if detail.tax_minor > 0 {
        row(
            ui,
            "Pre-tax",
            &amount(detail.total_minor - detail.tax_minor, currency),
            Weight::Plain,
        );
        row(
            ui,
            &format!("Tax (@ {}%)", detail.tax_minor * 100 / detail.total_minor),
            &amount(detail.tax_minor, currency),
            Weight::Plain,
        );
    }

    // Rounding is named by the direction it went, the same words the payment
    // screen uses.
    if detail.rounding_minor != 0 {
        row(
            ui,
            if detail.rounding_minor < 0 {
                "Rounded down"
            } else {
                "Rounded up"
            },
            &amount(detail.rounding_minor, currency),
            Weight::Plain,
        );
    }
    row(
        ui,
        &format!("Total ({})", currency.code()),
        &amount(detail.paid_minor, currency),
        Weight::Strong,
    );
    if detail.payments.is_empty() {
        // A sale written before the till recorded tenders separately still
        // says what it always said.
        if detail.tendered_minor != 0 {
            row(
                ui,
                &format!("Paid by {}", detail.method),
                &amount(detail.tendered_minor, currency),
                Weight::Plain,
            );
        }
    } else {
        for payment in &detail.payments {
            row(
                ui,
                &format!(
                    "Paid by {}",
                    crate::state::payment_method_label(&payment.method)
                ),
                &amount(payment.tendered_minor, currency),
                Weight::Plain,
            );
            if let Some(reference) = &payment.reference {
                row(ui, "Ref", reference, Weight::Plain);
            }
        }
    }
    if with_change && detail.change_minor != 0 {
        row(
            ui,
            "Change",
            &amount(detail.change_minor, currency),
            Weight::Change,
        );
    }
    if detail.is_on_credit {
        // A credit sale is marked even once settled: a slip that looks like a
        // cash sale is the wrong answer when a customer asks what they owe.
        ui.add_space(SPACING.xs);
        components::caption(ui, "CREDIT SALE");
        row(
            ui,
            "Settled so far",
            &amount(detail.settled_minor, currency),
            Weight::Plain,
        );
        row(
            ui,
            "Balance due",
            &amount(detail.balance_minor, currency),
            Weight::Strong,
        );
        if let Some(detail_text) = credit_detail(detail) {
            row(ui, "Terms", &detail_text, Weight::Plain);
        }
    }

    ui.add_space(SPACING.sm);
    if let Some(policy) = non_empty(paper.return_policy) {
        ui.vertical_centered(|ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(policy).size(TYPE.small).color(muted)).wrap(),
            );
        });
    }
    ui.vertical_centered(|ui| components::caption(ui, paper.footer_text()));
}

/// The same slip as plain text, used by tests to read the figures back.
///
/// The order matches [`body`] so the two cannot tell different stories — the
/// difference is only that text must carry the change itself, because there is
/// no big green figure above it to do that job.
#[cfg(test)]
pub fn plain(detail: &SaleDetail, paper: &Paper<'_>, currency: Currency) -> String {
    let mut out = String::new();
    for row in rows(detail, paper, currency, None) {
        match row {
            Row::Shop(line) | Row::Centered(line) | Row::Bare(line) => {
                out.push_str(&line);
                out.push('\n');
            }
            Row::Pair { label, value, .. } => push_pair(&mut out, &label, &value),
            Row::Blank | Row::Divider => out.push('\n'),
            Row::Credit {
                settled,
                balance,
                detail,
                note,
            } => {
                out.push_str("CREDIT SALE\n");
                out.push_str(&text_row("Settled so far", &settled));
                out.push('\n');
                out.push_str(&text_row("Balance due", &balance));
                out.push('\n');
                if let Some(detail) = detail {
                    out.push_str(&text_row("Terms", &detail));
                    out.push('\n');
                }
                if let Some(note) = note {
                    out.push_str(&note);
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// A label on the left and a figure on the right, in a fixed text column.
///
/// Padding rather than tabs: a tab stops at whatever the reader's editor decides
/// is 4 or 8 columns, and a receipt that misaligns in the customer's messaging
/// app is a receipt that looks wrong.
#[cfg(test)]
fn text_row(label: &str, value: &str) -> String {
    const COLUMN: usize = 30;
    let pad = COLUMN.saturating_sub(label.chars().count()).max(1);
    format!("{label}{}{value}", " ".repeat(pad))
}

/// A metadata row where either side may be absent.
///
/// A two-column header is only worth its line when both columns have something
/// to say; an empty right column would otherwise leave trailing spaces in the
/// text rendering.
#[cfg(test)]
fn text_pair(label: &str, value: &str) -> String {
    match (label.trim().is_empty(), value.trim().is_empty()) {
        (true, true) => String::new(),
        (true, false) => value.to_owned(),
        (false, true) => label.to_owned(),
        (false, false) => text_row(label, value),
    }
}

#[cfg(test)]
fn push_pair(out: &mut String, label: &str, value: &str) {
    let pair = text_pair(label, value);
    if !pair.is_empty() {
        out.push_str(&pair);
        out.push('\n');
    }
}

/// One line item: the quantity with the name, the line total on the right.
///
/// The count sits in the name rather than on a second line. On narrow paper a
/// `2 × 3,500` row under every multi-unit item doubles the height of the slip,
/// and the unit price is already derivable from the line total. The exception
/// belongs to the day the sale model can carry a discount or a weighed item:
/// then the second line explains a figure that no longer divides cleanly.
///
/// The name wraps instead of being cut. A cart row may truncate because the
/// full name is one hover away; the customer's copy cannot, because the hover
/// is not printed.
fn item(ui: &mut egui::Ui, line: &DetailLine, currency: Currency) {
    let palette = theme::current(ui.ctx());
    let text = egui::Color32::from(palette.text);

    ui.horizontal_top(|ui| {
        // Right to left, amount first: the figure holds the right edge and the
        // name gets whatever is left, however many lines it needs.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            ui.label(
                components::numeric(amount(line.total_minor, currency))
                    .size(TYPE.receipt)
                    .color(text),
            );

            let width = (ui.available_width() - ui.spacing().item_spacing.x).max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(item_label(line))
                                .size(TYPE.body)
                                .color(text),
                        )
                        .wrap(),
                    );
                },
            );
        });
    });
    ui.add_space(SPACING.xs);
}

/// The item as it prints: the quantity, then the name.
///
/// The count is always shown, including `1×`, so the eye gets a consistent
/// quantity column down the slip. A lone item without a count makes the name
/// column shift left on every other row, which is exactly the misalignment a
/// narrow thermal receipt cannot afford.
///
/// The multiplication sign rather than `x` keeps the count visually separate
/// from a product whose name happens to start with a letter.
fn item_label(line: &DetailLine) -> String {
    let label = if line.unit_factor > 1 {
        line.unit_label
            .clone()
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| format!("pack of {}", line.unit_factor))
    } else {
        line.unit_label.clone().unwrap_or_default()
    };
    if label.is_empty() {
        format!("{}× {}", line.qty, line.name)
    } else {
        format!("{}× {} ({})", line.qty, line.name, label)
    }
}

/// How many units are on the slip, not how many rows: a customer checking a
/// bag counts three things when one line says two flat whites and another says
/// one roll.
fn item_count(detail: &SaleDetail) -> i64 {
    detail.lines.iter().map(|line| line.qty).sum()
}

fn item_count_text(detail: &SaleDetail) -> String {
    let count = item_count(detail);
    if count == 1 {
        "1 item".to_owned()
    } else {
        format!("{count} items")
    }
}

/// The lower-left metadata cell: the time, then how many units were sold.
///
/// Either half can be missing on an old or hand-edited sale, so the cell
/// degrades to the half that exists rather than printing a separator around
/// nothing.
/// What the slip calls itself: the device's number, or the row id it was
/// printed with before numbers carried a device.
///
/// One helper for both renderers because the screen and the text version are
/// the same paper: a customer who was told `#42` on screen must not find
/// `18CA-20261114-003` in the message they were sent.
fn receipt_number(detail: &SaleDetail) -> String {
    match detail.receipt_no.as_deref() {
        Some(number) => format!("Receipt #{number}"),
        None => format!("Receipt #{}", detail.id),
    }
}

fn meta_left(time: &str, detail: &SaleDetail) -> String {
    let count = item_count(detail);
    match (time.is_empty(), count) {
        (true, 0) => String::new(),
        (true, _) => item_count_text(detail),
        (false, 0) => time.to_owned(),
        (false, _) => format!("{time} · {}", item_count_text(detail)),
    }
}

/// A date a customer can read without knowing the database's format. The till
/// stores ISO or `DD/MM/YYYY`; paper gets `2 Nov 2026, 14:03`, which cannot be
/// mistaken for a month-first date in a conversation about a return.
fn date_time(raw: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let (date, time) = raw.split_once(' ').unwrap_or((raw, ""));
    let (day, month, year) = if date.len() >= 10 && date.as_bytes().get(4) == Some(&b'-') {
        (&date[8..10], &date[5..7], &date[0..4])
    } else if date.len() >= 10 && date.as_bytes().get(2) == Some(&b'/') {
        (&date[0..2], &date[3..5], &date[6..10])
    } else {
        return raw.to_owned();
    };

    let (Ok(day), Ok(month)) = (day.parse::<u32>(), month.parse::<usize>()) else {
        return raw.to_owned();
    };
    if !(1..=12).contains(&month) {
        return raw.to_owned();
    }
    let month = MONTHS[month - 1];
    let time = time.get(0..5).unwrap_or("");

    if time.is_empty() {
        format!("{day} {month} {year}")
    } else {
        format!("{day} {month} {year}, {time}")
    }
}

/// The display date split where a compact header can put it: the day on the
/// receipt-number row, the clock on the item-count row.
fn stamp_parts(raw: &str) -> (String, String) {
    let stamp = date_time(raw);
    match stamp.split_once(", ") {
        Some((date, time)) => (date.to_owned(), time.to_owned()),
        None => (stamp, String::new()),
    }
}

/// `Some` only when a field would print something; a line of spaces is blank.
fn non_empty(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.is_empty() { None } else { Some(value) }
}

/// How the slip names a basket discount: `Discount (5%)`, or plain `Discount`
/// when the sale recorded money off without a rate, as a wholesale basket does.
fn discount_label(detail: &SaleDetail) -> String {
    if detail.discount_bp > 0 {
        format!("Discount ({})", percent(detail.discount_bp))
    } else {
        "Discount".to_owned()
    }
}

/// A basis-point rate as the slip prints it: `5%`, `2.5%`, `12.25%`.
///
/// Trailing zeroes are dropped, so a whole-percent shop reads `5%` and not
/// `5.00%`; the rate is the shop's own term, not a computed figure.
fn percent(bp: i64) -> String {
    let whole = bp / 100;
    let frac = bp % 100;
    if frac == 0 {
        format!("{whole}%")
    } else if frac % 10 == 0 {
        format!("{whole}.{}%", frac / 10)
    } else {
        format!("{whole}.{frac:02}%")
    }
}

/// How much weight a money row carries.
#[derive(Clone, Copy)]
enum Weight {
    /// A supporting figure: subtotal, tender.
    Plain,
    /// The amount the sale came to.
    Strong,
    /// What goes back over the counter: the one number read aloud.
    Change,
}

/// A compact two-column metadata line, such as the receipt number and date.
///
/// Fixed height for the same reason as [`row`]: a right-to-left child inside an
/// auto-sized receipt would otherwise stretch the line to the bottom of the
/// pane.
fn meta_row(ui: &mut egui::Ui, left: &str, right: &str) {
    let palette = theme::current(ui.ctx());
    let muted = egui::Color32::from(palette.text_muted);
    let left = egui::RichText::new(left).size(TYPE.small).color(muted);
    let right = egui::RichText::new(right).size(TYPE.small).color(muted);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), TYPE.small * 1.7),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(left);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(right);
            });
        },
    );
}

/// A label on the left, a figure on the right, on one fixed-height line.
///
/// Fixed height because a right-to-left child otherwise claims the rest of the
/// pane, which turns a short receipt into one line and a lot of blank paper.
fn row(ui: &mut egui::Ui, label: &str, value: &str, weight: Weight) {
    let palette = theme::current(ui.ctx());
    let text = egui::Color32::from(palette.text);
    let muted = egui::Color32::from(palette.text_muted);
    let success = egui::Color32::from(palette.success);

    let (height, label_text, value_text) = match weight {
        Weight::Plain => (
            TYPE.receipt * 1.9,
            egui::RichText::new(label).size(TYPE.receipt).color(muted),
            components::numeric(value).size(TYPE.receipt).color(text),
        ),
        Weight::Strong => (
            TYPE.body * 1.9,
            components::semibold(label).size(TYPE.body).color(text),
            components::numeric(value).size(TYPE.body).color(text),
        ),
        Weight::Change => (
            TYPE.body * 1.9,
            components::semibold(label).size(TYPE.body).color(text),
            components::numeric(value).size(TYPE.body).color(success),
        ),
    };

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(label_text);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(value_text);
            });
        },
    );
}

/// Who took the money, as the slip prints it. A sale from before the till
/// asked for a name still has to read as a complete receipt.
fn cashier(detail: &SaleDetail) -> String {
    match detail.cashier.as_deref() {
        Some(name) => format!("Cashier: {name}"),
        None => "Cashier: -".to_owned(),
    }
}

/// The amount as the receipt prints it: grouped, without the currency symbol.
///
/// Repeating `USh` on every line spends width on a narrow slip and tells the
/// customer what they already know. The currency is named once, on the total
/// row, and the figures beneath it stay a clean right-aligned column.
pub(crate) fn amount(minor: i64, currency: Currency) -> String {
    let scale = Money::new(minor, currency).scale() as usize;
    let sign = if minor < 0 { "-" } else { "" };
    let digits = minor.unsigned_abs().to_string();
    // Pad with leading zeroes so a sub-unit amount still has a whole part:
    // 5 KES cents is "0.05", not ".5".
    let digits = format!("{digits:0>width$}", width = scale + 1);
    let whole = &digits[..digits.len() - scale];
    let fraction = &digits[digits.len() - scale..];

    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (index, ch) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }

    if scale == 0 {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{fraction}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slip has to say what left the shelf: a pack of 100 is not one item
    /// at the tablet price, and a named tablet is not a generic unit.
    #[test]
    fn an_item_label_names_the_pack_and_the_loose_unit() {
        let mut line = DetailLine {
            name: "Amoxicillin".to_owned(),
            qty: 1,
            unit_minor: 2_800,
            total_minor: 2_800,
            unit_factor: 100,
            unit_label: Some("pack of 100".to_owned()),
        };
        assert_eq!(item_label(&line), "1× Amoxicillin (pack of 100)");

        line.qty = 3;
        line.unit_minor = 30;
        line.total_minor = 90;
        line.unit_factor = 1;
        line.unit_label = Some("tablet".to_owned());
        assert_eq!(item_label(&line), "3× Amoxicillin (tablet)");
    }

    /// One sale with everything on it: two units of one thing, one of another,
    /// small rounding, and change coming back. The shape a real slip has.
    fn sale() -> SaleDetail {
        SaleDetail {
            id: 12,
            // Deliberately the old form: this is a sale written before
            // numbers carried a device, and it must keep saying `#12`.
            receipt_no: None,
            cashier: Some("Amina".to_owned()),
            created_at: "2026-11-02 14:03".to_owned(),
            total_minor: 12_400,
            discount_minor: 0,
            discount_bp: 0,
            price_mode: "retail".to_owned(),
            customer_name: None,
            customer_id: None,
            is_on_credit: false,
            terms: "cash".to_owned(),
            due_date: None,
            invoice_no: None,
            rounding_minor: 100,
            tax_minor: 0,
            paid_minor: 12_500,
            method: "cash".to_owned(),
            payments: vec![PaidBy {
                method: "cash".to_owned(),
                amount_minor: 12_500,
                tendered_minor: 20_000,
                change_minor: 7_500,
                reference: None,
            }],
            tendered_minor: 20_000,
            change_minor: 7_500,
            settled_minor: 12_500,
            balance_minor: 0,
            lines: vec![
                DetailLine {
                    name: "Flat white".to_owned(),
                    qty: 2,
                    unit_minor: 3_500,
                    total_minor: 7_000,
                    unit_factor: 1,
                    unit_label: None,
                },
                DetailLine {
                    name: "Cinnamon roll".to_owned(),
                    qty: 1,
                    unit_minor: 5_400,
                    total_minor: 5_400,
                    unit_factor: 1,
                    unit_label: None,
                },
            ],
        }
    }

    fn paper(shop: &str) -> Paper<'_> {
        Paper {
            shop,
            address: "",
            phone: "",
            tax_number: "",
            return_policy: "",
            footer: "",
            show_cashier: true,
        }
    }

    /// The clipboard slip has to be able to answer a customer on its own: who
    /// sold it, when, what it held, what it came to, and what went back. Any of
    /// those missing turns the copy into a list of numbers with no seller.
    #[test]
    fn the_text_receipt_carries_the_whole_slip() {
        let text = plain(&sale(), &paper("Nakawa Grocers"), Currency::UGX);

        assert!(text.starts_with("Nakawa Grocers\n"), "{text}");
        assert!(text.contains("Receipt #12"), "{text}");
        assert!(text.contains("2 Nov 2026"), "{text}");
        assert!(text.contains("14:03 · 3 items"), "{text}");
        assert!(text.contains("Cashier: Amina"), "{text}");
        assert!(text.contains("2× Flat white"), "{text}");
        assert!(text.contains("1× Cinnamon roll"), "{text}");
        assert!(text.contains("7,000"), "{text}");
        assert!(text.contains("12,500"), "{text}");
        assert!(text.contains("7,500"), "{text}");
        assert!(text.contains("Total (UGX)"), "{text}");
        assert!(!text.contains("USh"), "{text}");
        assert!(text.contains("Paid by Cash"), "{text}");
        assert!(text.trim_end().ends_with("Thank you."), "{text}");
    }

    /// The order of the money block is the order on paper: the subtotal and the
    /// rounding explain the total, and the change comes after the total is read.
    #[test]
    fn the_text_receipt_explains_the_total_before_it_prints_the_change() {
        let text = plain(&sale(), &paper("Nakawa Grocers"), Currency::UGX);

        let subtotal = text.find("Subtotal").expect("subtotal line");
        let rounding = text.find("Rounded up").expect("rounding line");
        let total = text.find("Total").expect("total line");
        let change = text.find("Change").expect("change line");

        assert!(subtotal < rounding, "{text}");
        assert!(rounding < total, "{text}");
        assert!(total < change, "{text}");
    }

    /// A multi-unit line keeps its count in the name and spends no second line
    /// on the unit price. The customer checks the line total; a narrow slip has
    /// no height to spare repeating a figure that divides back out.
    #[test]
    fn a_multi_unit_line_prints_its_count_without_a_unit_price_line() {
        let text = plain(&sale(), &paper("Nakawa Grocers"), Currency::UGX);

        assert!(text.contains("2× Flat white"), "{text}");
        assert!(text.contains("1× Cinnamon roll"), "{text}");
        assert!(!text.contains("2 × 3,500"), "{text}");
        assert!(!text.contains("3,500"), "{text}");

        let item_lines = text
            .lines()
            .filter(|line| line.contains("Flat white") || line.contains("Cinnamon roll"))
            .count();
        assert_eq!(item_lines, 2, "one printed line per item: {text}");
    }

    #[test]
    fn a_single_item_uses_the_singular_count() {
        let mut one = sale();
        one.lines.truncate(1);
        one.lines[0].qty = 1;
        one.lines[0].total_minor = 3_500;

        let text = plain(&one, &paper("Nakawa Grocers"), Currency::UGX);

        assert!(text.contains("1 item"), "{text}");
        assert!(!text.contains("1 items"), "{text}");
        assert!(text.contains("1× Flat white"), "{text}");
    }

    #[test]
    fn a_date_reads_as_a_day_and_a_month_name() {
        assert_eq!(date_time("2026-11-02 14:03"), "2 Nov 2026, 14:03");
        assert_eq!(date_time("02/11/2026 14:03"), "2 Nov 2026, 14:03");
        assert_eq!(date_time("2026-11-02"), "2 Nov 2026");
        assert_eq!(date_time("not a date"), "not a date");
    }

    /// Metadata is two rows, not five: the receipt number and date share the
    /// first, the clock and item count share the second, and the cashier rides
    /// on the right of the second. That is the whole vertical saving on 58 mm.
    #[test]
    fn the_header_keeps_metadata_to_two_rows() {
        let text = plain(&sale(), &paper("Nakawa Grocers"), Currency::UGX);
        let header = text
            .lines()
            .skip_while(|line| !line.contains("Receipt #12"))
            .take(2)
            .collect::<Vec<_>>();

        assert_eq!(header.len(), 2, "{text}");
        assert!(header[0].contains("2 Nov 2026"), "{text}");
        assert!(header[1].contains("14:03 · 3 items"), "{text}");
        assert!(header[1].contains("Cashier: Amina"), "{text}");
    }

    /// The currency belongs on the total, not on every line. Figures are
    /// grouped so a six-figure shilling total can be read at a glance.
    #[test]
    fn amounts_are_grouped_and_the_currency_is_named_once() {
        let text = plain(&sale(), &paper("Nakawa Grocers"), Currency::UGX);

        assert!(text.contains("2× Flat white"), "{text}");
        assert!(text.contains("7,000"), "{text}");
        assert!(text.contains("Total (UGX)"), "{text}");
        assert_eq!(text.matches("UGX").count(), 1, "{text}");
        assert!(!text.contains("USh"), "{text}");
    }

    #[test]
    fn grouping_keeps_the_decimal_part_and_the_sign() {
        assert_eq!(amount(1_234_567, Currency::UGX), "1,234,567");
        assert_eq!(amount(123_456, Currency::KES), "1,234.56");
        assert_eq!(amount(5, Currency::KES), "0.05");
        assert_eq!(amount(-500, Currency::UGX), "-500");
    }

    /// The optional fields are the shop's, and the draft preview and the saved
    /// slip must print the same block. A blank field is absent, not an empty
    /// line with a label.
    #[test]
    fn the_text_receipt_prints_the_shop_details_and_closing_lines() {
        let receipt = ReceiptDetails {
            address: "12 Kampala Road".to_owned(),
            phone: "+256 700 123 456".to_owned(),
            tax_number: "TIN 1000123456".to_owned(),
            return_policy: "Exchanges within 7 days with this receipt.".to_owned(),
            footer: "Thank you for shopping with us.".to_owned(),
            show_cashier: true,
        };
        let text = plain(
            &sale(),
            &Paper::from_receipt("Nakawa Grocers", &receipt),
            Currency::UGX,
        );

        assert!(text.contains("12 Kampala Road"), "{text}");
        assert!(text.contains("Tel: +256 700 123 456"), "{text}");
        assert!(text.contains("Tax/VAT: TIN 1000123456"), "{text}");
        assert!(
            text.contains("Exchanges within 7 days with this receipt."),
            "{text}"
        );
        assert!(
            text.trim_end().ends_with("Thank you for shopping with us."),
            "{text}"
        );
    }

    #[test]
    fn a_hidden_cashier_is_not_printed() {
        let receipt = ReceiptDetails {
            show_cashier: false,
            ..ReceiptDetails::default()
        };
        let text = plain(
            &sale(),
            &Paper::from_receipt("Nakawa Grocers", &receipt),
            Currency::UGX,
        );

        assert!(!text.contains("Cashier:"), "{text}");
    }

    /// Labels pad to a column so the figures line up in any monospace reader,
    /// but a name longer than the column must still keep its figure — one space
    /// is enough, and eating the amount is not.
    #[test]
    fn a_long_label_keeps_one_space_before_its_figure() {
        let long = "a".repeat(40);
        let row = text_row(&long, "9,000");

        assert_eq!(row, format!("{long} 9,000"));
        assert_eq!(text_row("Total", "9,000").len(), 30 + "9,000".len());
    }
}

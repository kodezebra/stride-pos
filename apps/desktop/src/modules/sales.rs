//! Sales: the list of what has been sold, and the receipt behind each sale.
//!
//! A sale is what the till already committed. This screen only reads, so it is
//! the quietest of the six — the drawer summary at the top, the list below, and
//! one modal that shows the lines, tender and change of a single sale.

use super::*;
use crate::db::SalesMethodFilter;
use crate::print::report::{Column, Report};
use printing::Align;

/// The transactions the list is showing, as an A4 report.
///
/// It reads the same window, scope and lookup as the list, with the same hundred
/// rows and the same total, so the paper cannot claim a figure the screen did
/// not show. The amount is the money actually taken, rounding included.
fn sales_report(state: &State) -> Report {
    let scope = state.report_scope();
    let user = scope.user().map(str::to_owned);
    let (sales, total) = crate::db::search_sales(
        &state.store,
        state.range,
        100,
        user.as_deref(),
        &state.sales_lookup,
    );

    let mut report = Report::new("Transactions")
        .context(format!(
            "{} · {}",
            state::range_caption(state.range),
            lookup_window_caption(state)
        ))
        .meta(
            "Cashier",
            if scope.is_shop() {
                "All cashiers".to_owned()
            } else {
                user.unwrap_or_else(|| "-".to_owned())
            },
        )
        .meta("Shown", format!("{} of {total}", sales.len()))
        .columns(vec![
            Column::new("RECEIPT", Align::Left, 2.0),
            Column::new("WHEN", Align::Left, 2.0),
            Column::new("CASHIER", Align::Left, 2.0),
            Column::new("AMOUNT", Align::Right, 2.0),
        ])
        .note("Amounts include the rounding actually taken.");

    let mut sum_minor = 0_i64;
    for sale in sales {
        sum_minor += sale.paid_minor;
        let number = sale
            .receipt_no
            .clone()
            .unwrap_or_else(|| format!("#{}", sale.id));
        report = report.row(&[
            &number,
            &sale.created_at,
            sale.cashier.as_deref().unwrap_or("-"),
            &crate::receipt::amount(sale.paid_minor, state.currency),
        ]);
    }
    report.total(
        "Total shown",
        crate::receipt::amount(sum_minor, state.currency),
    )
}

///
/// The receipt behind a list row. Every figure on it is what was recorded at
/// the time — `unit × qty` as charged, the rounding the customer actually
/// paid — because a customer conversation starts from "this is what the till
/// says", not from a re-derivation that can disagree with the ledger.
pub fn sale_detail_modal(ctx: &egui::Context, state: &mut State) {
    let Some(detail) = state.sale_open.as_ref() else {
        return;
    };
    let currency = state.currency;
    let shop = state.settings.shop_name().to_owned();
    let paper = crate::receipt::Paper::from_receipt(&shop, &state.settings.receipt);
    // Built before the modal opens: the PDF is pure data, so nothing needs the
    // UI borrow while the operator browses. The shop's accent comes from the
    // installed theme, so paper and screen agree without a second setting to
    // keep in step.
    let accent = ui_kit::theme::current(ctx).accent;
    let pdf = crate::print::receipt::sale_pdf(
        detail,
        &paper,
        currency,
        true,
        printing::Color::new(accent.r, accent.g, accent.b),
    );

    // A notice lives on the state, not in this function: the file dialogs block
    // the frame, and the message must still be there on the next one.
    let notice = state.sale_notice.clone();
    let mut close = false;
    let mut next_notice: Option<String> = None;

    modal(ctx, egui::Id::new("pos_sale_detail")).show(ctx, |ui| {
        ui.set_width(460.0);

        // The same block the customer saw at the till, scrolled when the sale
        // is longer than the window: an owner checking a discrepancy is
        // reading paper, not a summary of paper.
        egui::ScrollArea::vertical()
            .max_height(420.0)
            .show(ui, |ui| {
                crate::receipt::body(ui, detail, &paper, currency, true)
            });

        actions::footer(ui, |ui| {
            if actions::secondary(ui, "Close").clicked() {
                close = true;
            }
            if actions::secondary(ui, "Print A4")
                .on_hover_text("Send this A4 receipt to the printer, or open it in the PDF viewer")
                .clicked()
            {
                next_notice = Some(
                    match crate::print::write_pdf(&crate::print::receipt::file_name(detail), &pdf)
                        .and_then(|path| crate::print::dispatch::print_pdf(&path))
                    {
                        Ok(route) => route.message(),
                        Err(error) => format!("Could not print the receipt: {error}"),
                    },
                );
            }
            if actions::secondary(ui, "Open PDF")
                .on_hover_text("Open this receipt in the computer's PDF viewer")
                .clicked()
            {
                next_notice = Some(match crate::print::receipt::preview_pdf(detail, &pdf) {
                    Ok(_) => "Opened in PDF viewer.".to_owned(),
                    Err(error) => format!("Could not open the PDF: {error}"),
                });
            }
        });
        if let Some(message) = next_notice.as_deref().or(notice.as_deref()) {
            components::caption(ui, message);
        }
    });

    if let Some(message) = next_notice {
        state.sale_notice = Some(message);
    }

    // Escape, because an owner checking sale after sale keeps one hand on the
    // keyboard and the list one keypress away.
    if close || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        state.close_sale();
    }
}

// ---------------------------------------------------------------------------
// Sales
// ---------------------------------------------------------------------------

pub(super) struct Sales;

/// The cash drawer, at the top of the Transactions page.
///
/// One card with two states. Open: what the till expects to be in the drawer,
/// and the one number it cannot know — what is actually there. Closed: what was
/// counted and how it compared. Nothing is drawn before the first sale of the
/// day, because there is nothing to count and a card saying so is noise.
///
/// The drawer is the shop's, not the cashier's: the count covers every sale in
/// the shift even when the list below is scoped to one person.
pub(super) fn drawer_card(ui: &mut egui::Ui, state: &mut State) {
    let Some(drawer) = state.drawer.clone() else {
        return;
    };
    let palette = theme::current(ui.ctx());

    components::card(ui, |ui| {
        ui.set_min_width(ui.available_width());

        let opened_by = drawer
            .shift
            .opened_by
            .as_deref()
            .map(|name| format!(" · {name}"))
            .unwrap_or_default();
        let count = drawer.totals.sales_count;
        let sales = match count {
            0 => String::new(),
            1 => "1 sale · ".to_owned(),
            _ => format!("{count} sales · "),
        };
        let title = if drawer.shift.is_open() {
            "Cash drawer"
        } else {
            "Day closed"
        };
        ui.horizontal(|ui| {
            ui.label(components::semibold(title).size(TYPE.body));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                components::caption(
                    ui,
                    &format!("{sales}opened {}{opened_by}", drawer.shift.opened_at),
                );
            });
        });
        ui.add_space(SPACING.md);

        // The figures are peers in one row, not a form: three numbers a shopkeeper
        // reads at a glance, the same three every day.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 40.0;
            drawer_figure(
                ui,
                "Cash taken",
                &state.money(drawer.totals.cash_minor),
                None,
            );
            if drawer.shift.float_minor > 0 {
                drawer_figure(
                    ui,
                    "Change float",
                    &state.money(drawer.shift.float_minor),
                    None,
                );
            }
            drawer_figure(
                ui,
                "Expected in drawer",
                &state.money(drawer.expected_minor()),
                None,
            );

            if drawer.shift.is_open() {
                return;
            }
            if let Some(counted) = drawer.shift.counted_minor {
                drawer_figure(ui, "Counted", &state.money(counted), None);
            }
            if let Some(difference) = drawer.difference_minor() {
                let (text, color) = match difference.cmp(&0) {
                    std::cmp::Ordering::Equal => ("Balanced".to_owned(), palette.success),
                    std::cmp::Ordering::Less => (
                        format!("Short {}", state.money(-difference)),
                        palette.danger,
                    ),
                    std::cmp::Ordering::Greater => {
                        (format!("Over {}", state.money(difference)), palette.warning)
                    }
                };
                drawer_figure(ui, "Difference", &text, Some(egui::Color32::from(color)));
            }
        });

        // Who handled this drawer's cash. The shop view is the only one that
        // may see other people's takings, and one cashier's figure is already
        // the total above: show the split only when there is more than one name
        // to compare, which is exactly when a short count needs explaining.
        if state.report_scope().is_shop() {
            let people = crate::db::drawer_by_person(&state.store, &drawer.shift.uid);
            if people.len() > 1 {
                ui.add_space(SPACING.md);
                components::caption(ui, "Cash by person in this drawer");
                ui.add_space(SPACING.xs);
                tally_row(ui, state, "Person", "Sales", "Cash", RowStyle::header());
                for (index, person) in people.iter().enumerate() {
                    tally_row(
                        ui,
                        state,
                        &person.name,
                        &person.sales.to_string(),
                        &state.money(person.cash_minor),
                        RowStyle::data(index % 2 == 1),
                    );
                }
            }
        }

        if !drawer.shift.is_open() {
            return;
        }

        // The list below can be one person's; the drawer never is. Say so where
        // the two disagree, rather than leaving a cashier to wonder whose cash
        // they are counting.
        if !state.report_scope().is_shop() {
            ui.add_space(SPACING.xs);
            components::caption(
                ui,
                "The drawer is the shop's: this count covers every sale since it opened.",
            );
        }

        // A rule, because what follows is the one thing the till is asking
        // rather than telling.
        ui.add_space(SPACING.md);
        let rule = ui.available_rect_before_wrap();
        ui.painter().hline(
            rule.x_range(),
            rule.top(),
            egui::Stroke::new(1.0_f32, palette.border),
        );
        ui.add_space(SPACING.md);

        let mut close = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SPACING.sm;
            components::field_label(ui, "Cash counted");
            let response = text_field(ui, &mut state.drawer_count, "0", 140.0);
            // Enter is the keyboard-first path: count, Enter, done. The button is
            // the same act with a finger.
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                close = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if actions::primary(ui, "Close day").clicked() {
                    close = true;
                }
            });
        });
        if close {
            state.close_day();
        }

        if let Some(error) = state.drawer_error.clone() {
            ui.add_space(SPACING.xs);
            ui.label(
                egui::RichText::new(error)
                    .size(TYPE.small)
                    .color(palette.danger),
            );
        }

        ui.add_space(SPACING.xs);
        components::caption(
            ui,
            if drawer.shift.float_minor > 0 {
                "Type what is in the drawer, then close. Take the takings out and leave the float."
            } else {
                "Type what is in the drawer, then close. Take the takings out."
            },
        );
    });
    ui.add_space(SPACING.lg);
}

/// One figure with its caption above it, in a row of peers.
pub(super) fn drawer_figure(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    color: Option<egui::Color32>,
) {
    ui.vertical(|ui| {
        components::field_label(ui, label);
        ui.add_space(2.0);
        let text = components::numeric(value).size(TYPE.heading);
        ui.label(match color {
            Some(color) => text.color(color),
            None => text,
        });
    });
}

/// One tender choice in the Lookup sidebar, drawn like the other page pills.
fn tender_chip(
    ui: &mut egui::Ui,
    current: &mut SalesMethodFilter,
    option: SalesMethodFilter,
    label: &str,
) {
    let palette = theme::current(ui.ctx());
    let active = *current == option;
    let text = egui::RichText::new(label).size(TYPE.small);
    let text = if active {
        text.family(theme::semibold())
            .color(egui::Color32::from(palette.accent_ink()))
    } else {
        text.color(egui::Color32::from(palette.text))
    };
    let button = egui::Button::new(text)
        .min_size(egui::vec2(0.0, 32.0))
        .fill(if active {
            palette.accent_soft
        } else {
            palette.surface
        })
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(RADII.sm as u8));
    if ui.add(button).clicked() {
        *current = option;
    }
}

/// The words describing the active custom window, for the caption above the list.
fn lookup_window_caption(state: &State) -> String {
    if let Some(days) = state.sales_lookup.last_days_value() {
        format!("last {days} days")
    } else if let Ok(Some((from, to))) = state.sales_lookup.date_bounds() {
        if from == to {
            from.clone()
        } else {
            format!("{from} to {to}")
        }
    } else {
        // A search or a tender filter leaves the report window alone.
        state::range_caption(state.range).to_lowercase()
    }
}

impl Module for Sales {
    fn sidebar(&mut self, ui: &mut egui::Ui, state: &mut State) {
        components::section_title(ui, "Range");
        for (index, range) in state::RANGES.iter().enumerate() {
            if regions::nav_item(ui, state.range == index, range).clicked() {
                state.range = index;
            }
        }

        ui.add_space(SPACING.lg);
        components::section_title(ui, "Lookup");
        components::caption(ui, "Narrow the list. The cards above keep the Range.");
        ui.add_space(SPACING.xs);

        components::field_label(ui, "Last N days");
        let days = text_field(ui, &mut state.sales_lookup.last_days, "e.g. 40", 120.0);
        if days.changed() {
            // One window, not two that silently contradict each other.
            state.sales_lookup.from.clear();
            state.sales_lookup.to.clear();
        }
        ui.add_space(SPACING.xs);
        components::field_label(ui, "From");
        let from = text_field(ui, &mut state.sales_lookup.from, "YYYY-MM-DD", 140.0);
        components::field_label(ui, "To");
        let to = text_field(ui, &mut state.sales_lookup.to, "YYYY-MM-DD", 140.0);
        if from.changed() || to.changed() {
            state.sales_lookup.last_days.clear();
        }
        if let Some(error) = state.sales_lookup.date_bounds().err() {
            ui.add_space(SPACING.xs);
            ui.label(
                egui::RichText::new(error)
                    .size(TYPE.small)
                    .color(egui::Color32::from(theme::current(ui.ctx()).danger)),
            );
        }

        ui.add_space(SPACING.sm);
        components::field_label(ui, "Tender");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = SPACING.xs;
            tender_chip(
                ui,
                &mut state.sales_lookup.method,
                SalesMethodFilter::All,
                "All",
            );
            tender_chip(
                ui,
                &mut state.sales_lookup.method,
                SalesMethodFilter::Cash,
                "Cash",
            );
            tender_chip(
                ui,
                &mut state.sales_lookup.method,
                SalesMethodFilter::MobileMoney,
                "MoMo",
            );
            tender_chip(
                ui,
                &mut state.sales_lookup.method,
                SalesMethodFilter::Credit,
                "Credit",
            );
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, state: &mut State) {
        let mut export = false;
        let mut print = false;
        // The same bar every list uses: Ctrl+F reaches the field, Escape clears
        // it, and the title gave way to the question the operator is asking.
        action_bar(
            ui,
            PageLeft::Search {
                text: &mut state.sales_lookup.search,
                hint: "Receipt, customer, item or amount",
                count: None,
            },
            |ui| {
                // Text, not an icon: "Export" is a page action, and a page action
                // says what it does. The columns it writes belong in the tooltip.
                if actions::toolbar_compact(ui, "Print A4")
                    .on_hover_text("Print the transactions shown as an A4 report")
                    .clicked()
                {
                    print = true;
                }
                if actions::toolbar_compact(ui, "Export")
                    .on_hover_text(
                        "Export the transactions shown, as sale_id, receipt, when, cashier, total, rounding, paid, method",
                    )
                    .clicked()
                {
                    export = true;
                }
            },
        );
        if export {
            state.start_export(ExportKind::Sales);
        }
        if print {
            let report = sales_report(state);
            let accent = ui_kit::theme::current(ui.ctx()).accent;
            let pdf = crate::print::report::report_pdf(
                &report,
                printing::Color::new(accent.r, accent.g, accent.b),
            );
            let name = crate::print::report::file_name(&report.title);
            state.file_notice = Some(
                match crate::print::write_pdf(&name, &pdf)
                    .and_then(|path| crate::print::dispatch::print_pdf(&path))
                {
                    Ok(route) => route.message(),
                    Err(error) => format!("Could not print the report: {error}"),
                },
            );
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui, state: &mut State) {
        // The drawer belongs to the report range. A lookup is a question about
        // the books, not something anybody counts cash against.
        if state.range == 0 {
            drawer_card(ui, state);
        }

        let scope = state.report_scope();
        let shop = scope.is_shop();
        let user = scope.user().map(str::to_owned);
        let user = user.as_deref();
        let active = state.sales_lookup.is_active();

        if active {
            components::caption(
                ui,
                &format!(
                    "Lookup: {} · cards above show {}",
                    lookup_window_caption(state),
                    state::range_caption(state.range)
                ),
            );
            ui.add_space(SPACING.xs);
        }

        if !shop {
            // The export reads the same scope and lookup as the list, so the
            // caption promises the same thing about both.
            components::caption(ui, "Only your sales · the export matches this list");
        }
        file_feedback(ui, state);

        let (sales, total) =
            crate::db::search_sales(&state.store, state.range, 100, user, &state.sales_lookup);
        if total > sales.len() as i64 {
            components::caption(ui, &format!("{} of {total} transactions", sales.len()));
        }
        if sales.is_empty() {
            components::empty_state_card(
                ui,
                if active {
                    "No matching transactions"
                } else {
                    "No transactions"
                },
                if active {
                    "Clear the search or the lookup fields to see the whole range."
                } else {
                    "Every completed sale in this range is listed here, newest first."
                },
                240.0,
            );
            return;
        }

        // The page scrolls (the shell owns it), so the table is laid out whole.
        components::card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            table_row(ui, state, "Sale", "When", "By", "Total", RowStyle::header());
            for (index, sale) in sales.iter().enumerate() {
                // The number the customer's slip carries. A sale from before
                // numbers had a device keeps the row id it was printed with.
                let receipt = sale
                    .receipt_no
                    .clone()
                    .unwrap_or_else(|| format!("#{}", sale.id));
                if table_row(
                    ui,
                    state,
                    &receipt,
                    &sale.created_at,
                    sale.cashier.as_deref().unwrap_or("-"),
                    &state.money(sale.paid_minor),
                    RowStyle::data(index % 2 == 1),
                )
                .clicked()
                {
                    state.open_sale(sale.id);
                }
            }
        });
    }
}

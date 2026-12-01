//! The pieces more than one screen draws.
//!
//! A dialog frame, a form field, a label/amount row, the row shapes the money
//! tables share, and the small action icons. They live here rather than beside
//! the first screen that needed them because a second screen needed them too,
//! and a copy per screen is how the cart and the payment screen drift apart.

use super::*;

/// A form-level validation message: it names no single field.
///
/// Field-specific errors are drawn by [`inline_error`] beside their input, so
/// the banner at the foot of a form is now the exception, not the rule.
pub(super) fn general_error(ui: &mut egui::Ui, error: Option<&state::FieldError>) {
    if let Some(error) = error.filter(|error| error.field == state::Field::General) {
        ui.add_space(SPACING.sm);
        ui.label(
            egui::RichText::new(error.message.clone())
                .size(TYPE.small)
                .color(ui.visuals().error_fg_color),
        );
    }
}

/// The same banner for drafts whose error is not field-tagged (import, payment).
pub(super) fn string_error(ui: &mut egui::Ui, error: Option<&String>) {
    if let Some(error) = error {
        ui.add_space(SPACING.sm);
        ui.label(
            egui::RichText::new(error.clone())
                .size(TYPE.small)
                .color(ui.visuals().error_fg_color),
        );
    }
}

/// A validation message directly under the control it describes.
///
/// The caller draws this right after that field, so the red line is where the
/// cashier is already looking when a save is refused.
pub(super) fn inline_error(
    ui: &mut egui::Ui,
    error: Option<&state::FieldError>,
    field: state::Field,
) {
    if let Some(error) = error.filter(|error| error.field == field) {
        ui.add_space(SPACING.xs);
        ui.label(
            egui::RichText::new(error.message.clone())
                .size(TYPE.small)
                .color(ui.visuals().error_fg_color),
        );
    }
}

/// The column headings a product picker shares with the Catalog table.
///
/// The action heading is optional because the Track stock picker has no row
/// action — selection is enough there. Drawing both pickers from this helper
/// keeps their rules and spacing identical to the product list.
/// How one data row is drawn: a heading, or a striped/plain data row.
///
/// Bundling the two flags keeps the table helpers inside clippy's argument
/// budget, and makes a header impossible to stripe by accident.
#[derive(Clone, Copy)]
pub(super) struct RowStyle {
    pub header: bool,
    pub stripe: bool,
}

impl RowStyle {
    pub(super) const fn header() -> Self {
        Self {
            header: true,
            stripe: false,
        }
    }

    pub(super) const fn data(stripe: bool) -> Self {
        Self {
            header: false,
            stripe,
        }
    }
}

pub(super) fn product_picker_header(ui: &mut egui::Ui, action: &str) {
    ui.horizontal(|ui| {
        components::table_header(ui, "Product");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !action.is_empty() {
                components::table_header(ui, action);
            }
        });
    });
    components::divider(ui);
}

/// One product candidate in a picker, drawn like a Catalog product row.
///
/// The pill, caption and hairline rule are the Catalog page's components, not a
/// second version of them. The whole row remains the click target, with a small
/// action at the edge for people who would rather tap a button than a name.
/// Long names wear an ellipsis and offer the full name on hover instead of
/// pushing the action off the row. Unlike a Catalog row, this one has no
/// per-row frame: the picker sits inside the form's card already.
pub(super) fn product_picker_row(
    ui: &mut egui::Ui,
    name: &str,
    detail: &str,
    stock: Option<&StockItem>,
    action: &str,
    selected: bool,
) -> bool {
    // Match the Catalog row height. The action column is fixed so the pill and
    // caption do not move when a row becomes selected or gains a second word.
    const HEIGHT: f32 = 52.0;
    const ACTIONS_WIDTH: f32 = 128.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), HEIGHT),
        egui::Sense::click(),
    );
    let mut action_clicked = false;

    if ui.is_rect_visible(rect) {
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Min)),
        );
        row.set_min_height(HEIGHT);

        let text_width = (rect.width() - ACTIONS_WIDTH).max(120.0);
        row.allocate_ui_with_layout(
            egui::vec2(text_width, HEIGHT),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.horizontal(|ui| {
                    let (badge_text, color, hint) = match stock {
                        Some(item) => {
                            let (color, hint) = catalog::stock_badge(ui, item);
                            (item.on_hand.to_string(), color, hint)
                        }
                        // A dash, not a zero: the product has no ledger, and a
                        // count of zero would be a statement the shop never made.
                        None => (
                            "—".to_owned(),
                            theme::current(ui.ctx()).text_muted,
                            "Stock is not tracked for this product.".to_owned(),
                        ),
                    };
                    // Reserve the pill's full width before truncating the name.
                    // Otherwise a long name eats the pill's slot and the count
                    // wraps onto the next line.
                    let badge_width = ui.ctx().fonts_mut(|fonts| {
                        fonts
                            .layout_no_wrap(
                                badge_text.clone(),
                                egui::FontId::new(TYPE.small, egui::FontFamily::Proportional),
                                egui::Color32::WHITE,
                            )
                            .size()
                            .x
                    }) + 13.0;
                    let name_width = (ui.available_width() - badge_width).max(80.0);
                    let label = ui
                        .allocate_ui_with_layout(
                            egui::vec2(name_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(components::semibold(name).size(TYPE.body))
                                        .truncate(),
                                )
                            },
                        )
                        .inner;
                    if is_cut(ui, name, name_width) {
                        label.on_hover_text(name);
                    }
                    let pill = ui
                        .allocate_ui_with_layout(
                            egui::vec2(badge_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| components::badge(ui, &badge_text, color),
                        )
                        .response;
                    pill.on_hover_text(hint);
                });
                components::caption(ui, detail);
            },
        );

        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_height(HEIGHT);
            if selected {
                components::caption(ui, "Selected");
            }
            if !action.is_empty() {
                action_clicked = actions::quiet_compact(ui, action).clicked();
            }
        });
    }

    components::divider(ui);

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        || action_clicked
}

/// One label/amount row: the cart's totals and the payment screen's due.
///
/// Shared with `checkout` on purpose — the amount the cashier reads on the cart
/// and the amount on the payment screen must sit on the same pixel.
pub(crate) fn amount_row(ui: &mut egui::Ui, label: &str, amount: &str, strong: bool) {
    let palette = theme::current(ui.ctx());
    // One right-to-left row of a *fixed* height, amount first: the total must
    // end on the same pixel as the Pay button above it, and the row must claim
    // only its own line. A bare `with_layout` child starts out as tall as the
    // space left in the pane, which would push every later row to the bottom.
    let height = if strong {
        TYPE.total * 1.4
    } else {
        TYPE.small * 1.8
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let text = components::numeric(amount);
            let text = if strong {
                text.size(TYPE.total).color(palette.text)
            } else {
                text.size(TYPE.small).color(palette.text_muted)
            };
            ui.label(text);

            if strong {
                ui.label(components::semibold(label).size(TYPE.body));
            } else {
                components::caption(ui, label);
            }
        },
    );
}

/// How a cell is drawn: text in the UI face, counts and money in the numeric
/// face so the figures line up in a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cell {
    Text,
    Code,
    Money,
}

/// One column of a ledger row. `at` is a fraction of the row width; `1.0`
/// pins the cell to the right edge, where every money column must end.
pub(super) struct Column<'a> {
    pub at: f32,
    pub text: &'a str,
    pub cell: Cell,
}

impl<'a> Column<'a> {
    pub(super) fn text(at: f32, text: &'a str) -> Self {
        Self {
            at,
            text,
            cell: Cell::Text,
        }
    }

    pub(super) fn code(at: f32, text: &'a str) -> Self {
        Self {
            at,
            text,
            cell: Cell::Code,
        }
    }

    pub(super) fn money(at: f32, text: &'a str) -> Self {
        Self {
            at,
            text,
            cell: Cell::Money,
        }
    }
}

/// The one row shape behind Sales, Trends and the drawer card.
///
/// A row is drawn by rectangle rather than with `Grid` because the last money
/// column must sit on the card's right edge: a left-to-right grid sizes every
/// column to its content and leaves a column of totals ragged in the middle.
/// Stripe and hover are painted here, once, so a row being reached for reads
/// the same on even and odd rows.
pub(super) fn data_row(
    ui: &mut egui::Ui,
    state: &State,
    style: RowStyle,
    interactive: bool,
    columns: &[Column<'_>],
) -> egui::Response {
    let palette = theme::current(ui.ctx());
    let width = ui.available_width();
    let height = if style.header {
        30.0
    } else {
        state.density.row_height()
    };
    let sense = if interactive && !style.header {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    let painter = ui.painter();

    if style.stripe {
        painter.rect_filled(
            rect,
            egui::CornerRadius::ZERO,
            egui::Color32::from(palette.surface_alt),
        );
    }
    if response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::ZERO,
            egui::Color32::from(palette.surface),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let color = if style.header {
        egui::Color32::from(palette.text_muted)
    } else {
        egui::Color32::from(palette.text)
    };
    let size = if style.header { TYPE.small } else { TYPE.body };
    let family = if style.header {
        theme::semibold()
    } else {
        egui::FontFamily::Proportional
    };
    let numeric = theme::numeric();
    let y = rect.center().y;

    for column in columns {
        let face = match column.cell {
            Cell::Text => family.clone(),
            Cell::Code | Cell::Money => numeric.clone(),
        };
        let galley =
            painter.layout_no_wrap(column.text.to_owned(), egui::FontId::new(size, face), color);
        let x = if column.at >= 1.0 {
            rect.right() - galley.size().x
        } else {
            rect.left() + width * column.at
        };
        painter.galley(egui::pos2(x, y - galley.size().y * 0.5), galley, color);
    }

    if style.header {
        painter.hline(
            rect.x_range(),
            rect.max.y,
            egui::Stroke::new(1.0_f32, palette.border),
        );
    }

    response
}

/// One row of a sales table: sale number, when, by whom, and the amount paid.
///
/// Data rows answer clicks: the detail behind a sale lives one tap away.
pub(super) fn table_row(
    ui: &mut egui::Ui,
    state: &State,
    id: &str,
    when: &str,
    by: &str,
    amount: &str,
    style: RowStyle,
) -> egui::Response {
    data_row(
        ui,
        state,
        style,
        true,
        &[
            Column::code(0.0, id),
            Column::text(0.30, when),
            Column::text(0.55, by),
            Column::money(1.0, amount),
        ],
    )
}

/// One row of a three-column tally: a name, a count, and the money.
///
/// Shared by "By person" and "Top items" on purpose: both are ranked lists
/// whose middle column is a count the shopkeeper glances at.
pub(super) fn tally_row(
    ui: &mut egui::Ui,
    state: &State,
    name: &str,
    count: &str,
    amount: &str,
    style: RowStyle,
) {
    data_row(
        ui,
        state,
        style,
        false,
        &[
            Column::text(0.0, name),
            Column::code(0.45, count),
            Column::money(1.0, amount),
        ],
    );
}

/// One row of the By person table: a name, sales, cash, and takings.
///
/// Cash and takings are both money and must line up as columns, or the eye
/// has to compare two figures that wander with the name beside them.
pub(super) fn person_row(
    ui: &mut egui::Ui,
    state: &State,
    person: &str,
    sales: &str,
    cash: &str,
    takings: &str,
    style: RowStyle,
) {
    data_row(
        ui,
        state,
        style,
        false,
        &[
            Column::text(0.0, person),
            Column::code(0.42, sales),
            Column::money(0.66, cash),
            Column::money(1.0, takings),
        ],
    );
}

/// The edit glyph for a catalogue row.
///
/// `settings-2` is the edit affordance the desktop uses. It is in the Lucide
/// set but not yet in `ui-kit`'s vocabulary, so it is resolved by name — the
/// same lookup a settings file uses. The fallback means a renamed glyph costs a
/// different icon, never a missing button.
pub(super) fn edit_icon() -> Icon {
    Icon::named("settings-2").unwrap_or(Icon::SETTINGS)
}

/// A dialog frame, with the same breathing room everywhere.
///
/// egui's popup frame is sized for a menu: fine for a list of choices, cramped
/// for a form that is read and typed into. Every modal in the till goes through
/// here, so the product form, the receipt and the payment screen sit the same
/// distance from their edge — and at the dialog radius rather than the menu's.
pub(crate) fn modal(ctx: &egui::Context, id: egui::Id) -> egui::Modal {
    egui::Modal::new(id).frame(
        egui::Frame::popup(&ctx.global_style())
            .inner_margin(egui::Margin::same(SPACING.xl as i8))
            .corner_radius(egui::CornerRadius::same(RADII.lg as u8)),
    )
}

/// A single-line field at a fixed width, matching the height of `search_field`.
pub(crate) fn text_field(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    field(ui, text, hint, width, false)
}

/// The same field, with the characters replaced by dots.
///
/// A PIN typed at a counter has a queue in front of it. The field still reports
/// what it holds to the caller; only the screen forgets.
pub(crate) fn secret_field(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    field(ui, text, hint, width, true)
}

/// A field with a fixed prefix inside its frame, for an amount in one currency.
///
/// `TextEdit` has no prefix API, so the left margin is widened to make room and
/// the code is painted over the frame. The number then starts where the code
/// ends instead of floating in a box that looks empty.
pub(crate) fn prefixed_field(
    ui: &mut egui::Ui,
    text: &mut String,
    prefix: &str,
    hint: &str,
    width: f32,
) -> egui::Response {
    let palette = theme::current(ui.ctx());
    let font = egui::FontId::proportional(TYPE.body);
    let prefix_width = ui
        .painter()
        .layout_no_wrap(prefix.to_owned(), font.clone(), ui.visuals().text_color())
        .size()
        .x;
    let left = (12.0 + prefix_width + 6.0)
        .round()
        .clamp(0.0, i8::MAX as f32) as i8;

    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from(palette.border_strong));
        let edit = egui::TextEdit::singleline(text)
            .hint_text(hint)
            .margin(egui::Margin {
                left,
                right: 12,
                top: 12,
                bottom: 12,
            });
        let response = ui.add_sized([width, 44.0], edit);
        ui.painter().text(
            egui::pos2(response.rect.min.x + 12.0, response.rect.center().y),
            egui::Align2::LEFT_CENTER,
            prefix,
            font,
            egui::Color32::from(palette.text_muted),
        );
        response
    })
    .inner
}

pub(super) fn field(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    secret: bool,
) -> egui::Response {
    let palette = theme::current(ui.ctx());
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from(palette.border_strong));
        let edit = egui::TextEdit::singleline(text)
            .hint_text(hint)
            .margin(egui::Margin::symmetric(12, 12));
        ui.add_sized(
            [width, 44.0],
            if secret { edit.password(true) } else { edit },
        )
    })
    .inner
}

/// What a module shows when the person cannot open it.
///
/// The module stays on the rail so the cashier can see it exists and ask for it,
/// rather than finding out from a colleague that the screen is missing.
pub(super) fn locked_card(ui: &mut egui::Ui, permission: crate::auth::Permission) {
    components::section_title(ui, "A manager is needed");
    components::empty_state_card(
        ui,
        "Ask a manager",
        &format!(
            "Your account cannot {}. A manager or the owner can approve it for one minute.",
            permission.action()
        ),
        220.0,
    );
}

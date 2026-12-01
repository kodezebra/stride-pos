//! The till's action vocabulary.
//!
//! A button is not a visual style; it is a claim about what happens next. The
//! till keeps four kinds so a cashier can predict the weight of an action before
//! reading it:
//!
//! - [`primary`] completes the screen's purpose. One per view, rightmost in a
//!   footer.
//! - [`toolbar`] is a command: Save, Export, Turn on, Sync now. It shares the
//!   neutral style with [`secondary`] but makes a different claim, so the two
//!   cannot quietly drift into one another.
//! - [`secondary`] is an alternate or dismissive action: Cancel, Copy, Back to
//!   cart. Never more visual weight than the primary.
//! - [`quiet`] is a tertiary route that should stay available without competing
//!   with the decision: a fallback path, a template, a password reminder.
//! - [`destructive`] is the only red control, reserved for hard-to-undo work.
//! - The `_compact` variants are the same claims in a toolbar or settings card,
//!   where a full-height action would make the row jump.
//!
//! Footer actions are added primary first because the footer lays out right to
//! left; the first button is therefore the rightmost one on screen. Tertiary
//! routes belong above the footer, not beside the decision.
//!
//! Words are part of the contract too. `Cancel` abandons unsaved edits or a
//! pending choice. `Close` dismisses a finished or read-only view. `Back to
//! cart` leaves payment without pretending the sale was cancelled. A new verb
//! is a new outcome, not a new style.

use ui_kit::components;
use ui_kit::theme;
use ui_kit::tokens::{RADII, SPACING, TYPE};
use ui_shell::egui;

/// Labels that name an outcome once. Callers use these instead of spelling the
/// words again, so a synonym cannot creep back into a toolbar or a palette.
pub mod labels {
    pub const CLEAR_CART: &str = "Clear cart";
    pub const CLEAR_SELECTION: &str = "Clear selection";
    pub const SAVE_TEMPLATE: &str = "Save template";
    pub const FORGOT_OWNER: &str = "Forgot the owner password?";
    pub const RECORD_STOCK_MOVE: &str = "Record stock move";
}

/// Height of an action that carries a whole screen or dialog.
const MAIN: f32 = 44.0;
/// Height of an action inside a list row, a field row, or a settings card.
const COMPACT: f32 = 36.0;

/// The one emphasised action on a screen or in a dialog footer.
pub fn primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    components::primary_button(ui, label)
}

/// The same claim in a pinned toolbar, where a 44 px action would fill the
/// strip edge to edge. It is still the primary action; only the height changes.
pub fn primary_compact(ui: &mut egui::Ui, label: &str) -> egui::Response {
    components::primary_action(ui, label, COMPACT)
}

/// A command, at dialog weight. Neutral styling; the claim is "do this".
pub fn toolbar(ui: &mut egui::Ui, label: &str) -> egui::Response {
    neutral_button(ui, label, MAIN, false)
}

/// A command inside a toolbar, row or settings card.
pub fn toolbar_compact(ui: &mut egui::Ui, label: &str) -> egui::Response {
    neutral_button(ui, label, COMPACT, false)
}

/// An alternate or dismissive action, at dialog weight.
pub fn secondary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    neutral_button(ui, label, MAIN, false)
}

/// A tertiary route, at dialog weight.
pub fn quiet(ui: &mut egui::Ui, label: &str) -> egui::Response {
    neutral_button(ui, label, MAIN, true)
}

/// A tertiary route inside a row or settings card.
pub fn quiet_compact(ui: &mut egui::Ui, label: &str) -> egui::Response {
    neutral_button(ui, label, COMPACT, true)
}

/// A toolbar flyout: one glyph for the family, one word for the destination,
/// and a menu for the variants. A menu is a container, not an action, so it
/// keeps its word even though its neighbours are icon-only.
pub fn toolbar_menu(
    ui: &mut egui::Ui,
    icon: ui_kit::icons::Icon,
    label: &str,
    add: impl FnOnce(&mut egui::Ui),
) {
    let palette = theme::current(ui.ctx());
    let text = egui::RichText::new(label)
        .size(TYPE.button)
        .family(theme::semibold())
        .color(egui::Color32::from(palette.text));
    let button = egui::Button::image_and_text(
        icon.image(18.0, egui::Color32::from(palette.text_muted)),
        text,
    )
    .min_size(egui::vec2(0.0, COMPACT))
    .corner_radius(egui::CornerRadius::same(RADII.sm as u8));

    let _ = egui::containers::menu::MenuButton::from_button(button).ui(ui, add);
}

/// A hard-to-undo action. It is the one place in the vocabulary where the
/// danger role is allowed, so red never competes with the primary decision.
pub fn destructive(ui: &mut egui::Ui, label: &str) -> egui::Response {
    destructive_action(ui, label, MAIN)
}

/// The same claim at the height of a toolbar or settings card.
pub fn destructive_compact(ui: &mut egui::Ui, label: &str) -> egui::Response {
    destructive_action(ui, label, COMPACT)
}

fn destructive_action(ui: &mut egui::Ui, label: &str, height: f32) -> egui::Response {
    let palette = theme::current(ui.ctx());
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .size(TYPE.button)
                .family(theme::semibold())
                .color(egui::Color32::from(palette.danger.best_ink())),
        )
        .fill(egui::Color32::from(palette.danger))
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADII.sm as u8))
        .min_size(egui::vec2(0.0, height)),
    )
}

/// What a row's two-step destructive choice resolved to this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    None,
    Confirm,
    Cancel,
}

/// The one destructive pattern on a list row: a named question and two icons.
///
/// A row has no room for a sentence and a filled button, so it asks with the
/// caption and confirms with the check. Both rows that can remove something —
/// products and suppliers — use this, so "the left icon cancels" never needs
/// to be learned twice.
pub fn row_confirm(
    ui: &mut egui::Ui,
    question: &str,
    confirm_hint: &str,
    critical: bool,
) -> ConfirmChoice {
    let mut choice = ConfirmChoice::None;
    let danger = theme::current(ui.ctx()).danger;
    let confirm_color = if critical {
        egui::Color32::from(danger)
    } else {
        ui.visuals().text_color()
    };
    if tinted_icon_button(ui, ui_kit::icons::Icon::CHECK, confirm_hint, confirm_color) {
        choice = ConfirmChoice::Confirm;
    }
    if components::icon_button(ui, ui_kit::icons::Icon::CLOSE, 44.0)
        .on_hover_text("Cancel")
        .clicked()
    {
        choice = ConfirmChoice::Cancel;
    }
    if critical {
        let danger = theme::current(ui.ctx()).danger;
        ui.label(
            egui::RichText::new(question)
                .size(TYPE.small)
                .color(egui::Color32::from(danger)),
        );
    } else {
        components::caption(ui, question);
    }
    choice
}

/// A row icon with an explicit colour, for the one case where the control
/// itself must carry severity. The shared `icon_button` stays neutral.
fn tinted_icon_button(
    ui: &mut egui::Ui,
    icon: ui_kit::icons::Icon,
    hint: &str,
    color: egui::Color32,
) -> bool {
    let palette = theme::current(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            egui::Color32::from(palette.surface_alt)
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect(
            rect,
            egui::CornerRadius::same(RADII.sm as u8),
            fill,
            egui::Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        let glyph = 44.0 * 0.55;
        icon.image(glyph, color).paint_at(
            ui,
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(glyph)),
        );
    }
    response.on_hover_text(hint).clicked()
}

/// The ellipsis menu every dense list uses for its rare row actions.
///
/// The ordinary action stays on the row as a labelled icon; anything a person
/// does once a month goes behind this menu. A menu is a container, not an
/// action: callers keep writing the words on the items and close the menu
/// themselves after one is chosen.
pub fn row_menu(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let glyph =
        ui_kit::icons::Icon::named("ellipsis-vertical").unwrap_or(ui_kit::icons::Icon::SETTINGS);
    let more = components::icon_button(ui, glyph, 44.0).on_hover_text("More actions");
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(210.0);
        add(ui);
    });
}

/// A dialog footer: primary rightmost, then secondary, then quiet.
///
/// Add the primary first. The layout runs right to left, so the first call is
/// the rightmost button and every reader gets the same decision at the same
/// edge of the dialog.
pub fn footer(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(SPACING.md);
    end(ui, add);
}

/// The same right alignment without the leading space, for a confirmation that
/// lives inside a settings card rather than a dialog.
pub fn end(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    // `with_layout` would take every pixel left in the parent, and a footer
    // that claims the rest of a dialog pushes the thing being paid for out of
    // view. Give the row exactly one action's height instead.
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), MAIN),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACING.sm;
            add(ui);
        },
    );
}

fn neutral_button(ui: &mut egui::Ui, label: &str, height: f32, quiet: bool) -> egui::Response {
    let palette = theme::current(ui.ctx());
    let text = if quiet {
        egui::RichText::new(label)
            .size(TYPE.button)
            .color(palette.text_muted)
    } else {
        egui::RichText::new(label)
            .size(TYPE.button)
            .family(theme::semibold())
    };

    let mut button = egui::Button::new(text)
        .min_size(egui::vec2(0.0, height))
        .corner_radius(egui::CornerRadius::same(RADII.sm as u8));
    if quiet {
        button = button.frame(false);
    }
    ui.add(button)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_labels_stay_canonical() {
        assert_eq!(labels::CLEAR_CART, "Clear cart");
        assert_eq!(labels::CLEAR_SELECTION, "Clear selection");
        assert_eq!(labels::SAVE_TEMPLATE, "Save template");
        assert_eq!(labels::FORGOT_OWNER, "Forgot the owner password?");
        assert_eq!(labels::RECORD_STOCK_MOVE, "Record stock move");
    }

    #[test]
    fn a_footer_takes_one_action_of_height_not_the_rest_of_the_dialog() {
        let ctx = egui::Context::default();
        let mut consumed = 0.0;
        let mut row_spacing = 0.0;

        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(420.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                let before = ui.cursor().top();
                row_spacing = ui.spacing().item_spacing.y;
                footer(ui, |ui| {
                    let _ = ui.add(egui::Button::new("Done").min_size(egui::vec2(0.0, MAIN)));
                });
                consumed = ui.cursor().top() - before;
            },
        );
        output.drop_without_applying_deltas();

        // The parent adds one row gap after the footer; anything more means
        // the footer itself grew to fill the dialog.
        assert!(
            consumed <= SPACING.md + MAIN + row_spacing + 1.0,
            "a footer consumed {consumed} px of a 600 px dialog"
        );
    }
}

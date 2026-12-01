//! The command palette's contents.
//!
//! One list, built from the same module indices the rail uses. A command is an
//! ordinary closure over [`State`], which is the whole point: anything a widget
//! can do, the palette can do, without a second code path to keep in sync.
//!
//! Module commands go through [`modules::open`] rather than `State::select`, so
//! the palette cannot walk past a permission the rail enforces.
//!
//! The module list is the same role-filtered list the rail draws, so a cashier
//! is not offered a destination they cannot open. The palette is rebuilt when
//! the signed-in role changes, not every frame.

use ui_kit::theme::Theme;
use ui_shell::regions::Command;

use crate::auth::Role;
use crate::modules;
use crate::state::State;

/// The global keys, declared once beside the palette hints that advertise them.
///
/// `shell.rs` binds these constants and the palette prints their names. The
/// snapshot test at the bottom freezes both: a shortcut cannot move without a
/// deliberate change here, which is the whole point of a conditioned till.
pub mod keys {
    use ui_shell::egui::Key;

    pub const SIDEBAR: Key = Key::B;
    pub const PALETTE: Key = Key::P;
    pub const THEME: Key = Key::T;
    pub const LOCK: Key = Key::L;
    pub const PAY_ENTER: Key = Key::Enter;
    pub const PAY_F12: Key = Key::F12;
}

pub fn all(role: Role) -> Vec<Command<State>> {
    let mut commands = Vec::new();

    for &view in modules::views(role) {
        let tabs = modules::tabs(view, role);

        // A view with one page is reached by its own name. A view with several
        // is reached page by page, because "Go to Shop" would leave the person
        // to guess which page they wanted.
        if tabs.is_empty() {
            let index = modules::landing(view);
            commands.push(
                Command::new(
                    format!("Go to {}", view.label()),
                    move |state: &mut State| {
                        modules::open(state, index);
                    },
                )
                .hint(view.hotkey().name()),
            );
            continue;
        }

        for (offset, &index) in tabs.iter().enumerate() {
            let mut command = Command::new(
                format!("Go to {}", modules::tab_label(index)),
                move |state: &mut State| {
                    modules::open(state, index);
                },
            );
            // The key opens the view, and the view lands on its first tab, so
            // only that tab can claim it. Two rows promising F2 would be a lie
            // about one of them.
            if offset == 0 {
                command = command.hint(view.hotkey().name());
            }
            commands.push(command);
        }
    }

    commands.extend([
        Command::new("Toggle sidebar", State::toggle_sidebar).hint("Ctrl+B"),
        Command::new("Toggle theme", State::toggle_theme).hint("Ctrl+T"),
        Command::new("Toggle row density", State::toggle_density),
        Command::new("Use high contrast", |state: &mut State| {
            state.set_theme(Theme::Contrast);
        }),
        Command::new("Take payment", State::start_payment).hint("F12 or Ctrl+Enter"),
        Command::new("Clear cart", State::clear_cart),
        // Locking has to be reachable without the mouse: a cashier who walks
        // away should not have to find the right key first.
        Command::new("Lock till", |state: &mut State| {
            if state.permits(crate::auth::Permission::Lock) {
                state.lock();
            }
        })
        .hint("Ctrl+L"),
    ]);

    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_shell::egui::Key;

    /// Cashiers build motor sequences over weeks. Moving a key is a design
    /// event, not a refactor; this test makes that cost visible in review.
    #[test]
    fn the_global_shortcuts_are_frozen() {
        assert_eq!(keys::SIDEBAR, Key::B, "Ctrl+B shows and hides the sidebar");
        assert_eq!(keys::PALETTE, Key::P, "Ctrl+P opens the command palette");
        assert_eq!(keys::THEME, Key::T, "Ctrl+T flips the appearance");
        assert_eq!(keys::LOCK, Key::L, "Ctrl+L locks the till");
        assert_eq!(keys::PAY_ENTER, Key::Enter, "Ctrl+Enter takes payment");
        assert_eq!(keys::PAY_F12, Key::F12, "F12 takes payment");
    }

    #[test]
    fn the_four_views_keep_their_function_keys() {
        for (view, key) in [
            (modules::View::Sell, Key::F1),
            (modules::View::Day, Key::F2),
            (modules::View::Shop, Key::F3),
            (modules::View::Settings, Key::F4),
        ] {
            assert_eq!(view.hotkey(), key, "{} changed its key", view.label());
        }
    }

    #[test]
    fn appearance_choices_are_reachable_from_the_palette() {
        let manager = all(Role::Manager);
        for label in ["Toggle row density", "Use high contrast"] {
            assert!(
                manager.iter().any(|command| command.label == label),
                "{label} is only in Settings"
            );
        }
    }

    #[test]
    fn the_palette_hints_name_the_keys_the_shell_binds() {
        let hints: Vec<(String, String)> = all(Role::Owner)
            .into_iter()
            .map(|command| (command.label, command.hint))
            .collect();
        for (label, hint) in [
            ("Toggle sidebar", "Ctrl+B"),
            ("Toggle theme", "Ctrl+T"),
            ("Take payment", "F12 or Ctrl+Enter"),
            ("Lock till", "Ctrl+L"),
        ] {
            assert_eq!(
                hints
                    .iter()
                    .find(|(name, _)| name == label)
                    .map(|(_, hint)| hint.as_str()),
                Some(hint),
                "{label} advertises a key the shell does not bind"
            );
        }
    }

    #[test]
    fn the_palette_offers_only_the_rail_the_role_can_use() {
        let cashier: Vec<String> = all(Role::Cashier)
            .into_iter()
            .take(2)
            .map(|command| command.label)
            .collect();
        assert_eq!(cashier, vec!["Go to Sell", "Go to Transactions"]);

        let cashier = all(Role::Cashier);
        assert!(
            !cashier.iter().any(|command| command.label == "Go to Setup"),
            "a cashier has no Shop to set up"
        );
        assert!(
            !cashier
                .iter()
                .any(|command| command.label == "Go to Trends"),
            "trends read the shop's whole history; a cashier reads the day"
        );

        let manager = all(Role::Manager);
        let settings = manager
            .iter()
            .find(|command| command.label == "Go to Settings")
            .expect("a manager can open Settings");
        assert_eq!(settings.hint, "F4", "F4 opens Settings");
        let catalog = manager
            .iter()
            .find(|command| command.label == "Go to Catalog")
            .expect("a manager can open the catalog");
        assert_eq!(catalog.hint, "F3", "F3 opens Shop, and Shop lands on it");
    }

    #[test]
    fn the_palette_offers_customers_as_a_shop_page() {
        let manager = all(Role::Manager);
        let customers = manager
            .iter()
            .find(|command| command.label == "Go to Customers")
            .expect("a manager can manage regulars");
        assert_eq!(customers.hint, "", "only the landing tab claims F3");

        let cashier = all(Role::Cashier);
        assert!(
            !cashier
                .iter()
                .any(|command| command.label == "Go to Customers"),
            "a cashier has no Shop to manage regulars in"
        );
    }
}

//! Zedko POS.
//!
//! `main` wires crates together and nothing else. Product logic lives in the
//! modules below it, so this file stays readable as the app grows:
//!
//! | file          | role                                              |
//! |---------------|---------------------------------------------------|
//! | `print/`      | A4 receipts and reports, and the OS print handoff     |
//! | `actions.rs`  | the one action hierarchy: primary, secondary, quiet |
//! | `db.rs`       | schema and the few reads the shell needs           |
//! | `dialog.rs`   | the computer's own file chooser, on a thread       |
//! | `export.rs`   | the books, written out as CSV                      |
//! | `state.rs`    | everything the UI can change, in one struct        |
//! | `modules.rs`  | the modules and their sidebar/workspace             |
//! | `picker.rs`   | the fallback chooser, inside the app               |
//! | `auth.rs`     | staff, PINs, the lock screen, approvals            |
//! | `checkout.rs` | the payment modal: cash in, change out             |
//! | `commands.rs` | the command palette's contents                     |
//! | `prefs.rs`    | window/UI habits, persisted across restarts        |
//! | `receipt.rs`  | the receipt, shared by the confirmation and Sales  |
//! | `scan.rs`     | the phone scanner: pairing, token, LAN listener    |
//! | `settings.rs` | terminal configuration: appearance, later tax/printer |
//! | `shell.rs`    | the frame: rail, sidebar, workspace, status bar    |
//! | `update.rs`   | the quiet check for a newer release                |

mod actions;
mod auth;
mod category_seeds;
mod checkout;
mod commands;
mod currencies;
mod db;
mod dialog;
mod export;
mod firewall;
mod import;
mod lan;
mod license;
mod modules;
mod picker;
mod prefs;
mod print;
#[cfg(test)]
mod qa_tests;
mod receipt;
mod scan;
mod settings;
mod shell;
mod state;
mod sync;
mod theme;
mod update;

use std::process::ExitCode;

use crate::theme::{DARK, LIGHT};
use ui_shell::regions::{self, Window};

/// The one brand string. Window title and receipt header both read it, so a
/// rename touches this line and nothing else.
pub const APP_NAME: &str = "Zedko POS";

fn main() -> ExitCode {
    app_boot::run("pos", |ctx| {
        let mut store = storage::Store::open(ctx.data_path("pos.db"))?;
        // Claim before migrating: a file that belongs to another app is refused
        // before this one writes a single table into it.
        store.claim_application_id(db::APPLICATION_ID)?;
        // An intermediate build of the supplier directory created the table
        // before its columns were settled; repair that shape before the
        // forward-only migrations decide there is nothing left to do.
        db::repair_suppliers(&store)?;
        store.migrate(db::MIGRATIONS)?;

        // Ensure the `reference` column exists on the `payments` table.
        // Some databases may be at user_version 21 without the column having been
        // applied (e.g. the pragma was set without running the ALTER TABLE, or a
        // migration was otherwise skipped). This is safe to run repeatedly because
        // SQLite’s ALTER TABLE ADD COLUMN is a no-op if the column already exists;
        // if it is missing, it will be added.
        let _ = store
            .conn()
            .execute_batch("ALTER TABLE payments ADD COLUMN reference TEXT;");

        // The credit flag was added after the payment reference. A till that
        // already stamped its schema version can still be missing the column,
        // so check the shape rather than trusting the version number.
        let conn = store.conn();
        let has_is_on_credit = conn
            .prepare("PRAGMA table_info(sales)")
            .map(|mut statement| {
                statement
                    .query_map([], |row| row.get::<_, String>(1))
                    .map(|rows| rows.flatten().any(|name| name == "is_on_credit"))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !has_is_on_credit {
            conn.execute_batch(
                "ALTER TABLE sales ADD COLUMN is_on_credit INTEGER NOT NULL DEFAULT 0
                     CHECK (is_on_credit IN (0, 1));",
            )?;
        }

        let settings_path = ctx.config_path("settings.json");
        let settings: settings::Settings = config::load_or_default(&settings_path)?;
        let theme = settings.theme();

        let prefs_path = ctx.config_path("prefs.json");
        let mut prefs: prefs::Prefs = config::load_or_default(&prefs_path)?;
        // Move a file written before a module moved onto the current list. The
        // saved screen is a habit, so an old index must open the nearest page
        // rather than whichever module inherited its number.
        prefs.normalize();

        // A prefs file from a build with more modules must not index past the
        // end of the list. Clamp rather than crash: the user's habit is worth
        // less than their till opening.
        let module = prefs.module.min(modules::COUNT.saturating_sub(1));

        // The currency belongs to the install, stored in the database with the
        // amounts it names. Absent means this is a fresh till: default the frame
        // to UGX and let the shell demand a choice before anything is priced.
        let stored = db::currency(&store);
        let needs_currency = stored.is_none();
        let currency = stored
            .unwrap_or_else(|| money::tender_from_code("UGX").expect("UGX is an ISO 4217 tender"));

        let state = state::State::new(
            store,
            module,
            prefs.sidebar,
            settings,
            state::Paths {
                data: ctx.dirs.data.clone(),
                settings: settings_path,
            },
            currency,
            needs_currency,
        );
        let app = shell::PosShell::new(state, prefs_path);

        // The logo is compiled into the binary, so a till installed from the
        // package has its icon even though no asset file travels with it.
        let icon = ui_shell::icon_from_png_bytes(include_bytes!("../assets/zedko-pos.png"))
            .expect("the bundled POS logo must be a valid PNG");

        regions::run_app(
            APP_NAME,
            theme,
            LIGHT,
            DARK,
            Window::default().with_icon(icon),
            app,
            |ui, app| app.draw(ui),
        )?;

        Ok(())
    })
}

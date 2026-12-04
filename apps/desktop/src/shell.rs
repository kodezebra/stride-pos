//! The POS frame.
//!
//! Sell is not a page inside the school layout with different labels; it is a
//! different arrangement: no header, a 52 px activity rail, a sidebar that
//! belongs to the module, and a cart pinned to the right of the workspace. That
//! is why this app composes [`ui_shell::regions`] instead of using
//! [`ui_shell::Shell`] — same chrome, different skeleton.
//!
//! Keyboard first, because a till is operated without looking at a menu:
//!
//! | Key         | Action                    |
//! |-------------|---------------------------|
//! | `F1`..`F3`  | Sell, Day, Shop           |
//! | `Ctrl+B`    | Collapse/expand sidebar   |
//! | `Ctrl+P`    | Command palette           |
//! | `Ctrl+Enter`| Take payment              |
//! | `Ctrl+T`    | Light/dark                |

use std::path::PathBuf;

use money::Currency;
use ui_kit::components;
use ui_kit::icons::Icon;
use ui_kit::theme::Theme;
use ui_kit::tokens::{RADII, SPACING, TYPE};
use ui_shell::egui;
use ui_shell::regions::{self, Command, Palette, RailItem, Sidebar, size};

use crate::actions;
use crate::auth::Role;
use crate::commands::keys;
use crate::currencies;
use crate::modules::{self, Module};
use crate::prefs::Prefs;
use crate::state::State;
use crate::theme::palette_for;

pub struct PosShell {
    state: State,
    modules: Vec<Box<dyn Module>>,
    commands: Vec<Command<State>>,
    /// The role the command list was built for. The rail is derived every
    /// frame, but the palette owns boxed closures and is rebuilt only when the
    /// signed-in person changes.
    commands_role: Option<Role>,
    palette: Palette,
    prefs_path: PathBuf,
    /// The shop's one LAN listener. Owned by the frame, not by Settings: it
    /// must keep running while the operator is on any other screen.
    lan: crate::lan::Service,
    /// The background loop that pulls from other tills. Same lifetime, same
    /// reason: sync is a property of the process, not of the card that set it.
    sync: crate::sync::service::Service,
    /// Whether the host firewall is dropping the port the listener is on, and
    /// the privileged step that opens it. Owned here for the same reason.
    firewall: crate::firewall::Service,
    /// License activation calls. Also process-owned: a request started on the
    /// License card must finish after the operator navigates away.
    license: crate::license::Service,
    /// The once-a-day release check. Its worker is process-owned so a slow
    /// website cannot delay the first frame of a shift.
    update: crate::update::Service,
    /// When the manifest was last checked. Kept in memory: a till that opens
    /// every day hears about new releases without polling while it runs.
    update_checked: Option<std::time::Instant>,
    /// A newer release, until the operator dismisses it.
    update_notice: Option<crate::update::Notice>,
    /// Dismissed by version, so the next release shows the banner again.
    update_dismissed: Option<String>,
    /// When the automatic backup was last *looked at*. Not when one was last
    /// written: the file name is that record, and a restored database carries
    /// its own.
    backup_checked: Option<std::time::Instant>,
    /// Decoded once on the first frame and reused by the lock screen. Loading
    /// a texture is a GPU upload; doing it per frame would churn for no reason.
    brand_logo: Option<egui::TextureHandle>,
}

impl PosShell {
    pub fn new(state: State, prefs_path: PathBuf) -> Self {
        // One database, two extra connections: the listener and the worker each
        // open their own so neither can hold up checkout.
        let db_path = state.paths.data.join("pos.db");
        let mut shell = Self {
            state,
            modules: modules::all(),
            commands: crate::commands::all(Role::Cashier),
            commands_role: Some(Role::Cashier),
            palette: Palette::default(),
            prefs_path,
            lan: crate::lan::Service::new(db_path.clone()),
            sync: crate::sync::service::Service::new(db_path),
            firewall: crate::firewall::Service::new(),
            license: crate::license::Service::new(),
            update: crate::update::Service::new(),
            update_checked: None,
            update_notice: None,
            update_dismissed: None,
            backup_checked: None,
            brand_logo: None,
        };

        // A till that was activated yesterday still checks in when it opens.
        // Offline is fine: verify() falls back to the token's grace window on
        // this machine, and a failed check never erases the saved activation.
        let license = shell.state.settings.license.clone();
        if !license.token.is_empty()
            && !license.public_key_pem.is_empty()
            && !license.machine_id.is_empty()
        {
            shell.license.submit(crate::license::Job::Refresh {
                server: license.server_url,
                token: license.token,
                pem: license.public_key_pem,
                machine_id: license.machine_id,
            });
        }
        shell
    }

    /// A copy of the database once a day, without being asked.
    ///
    /// Checking is a directory listing and a string comparison, so it is polled
    /// rather than scheduled; the poll is throttled because the answer only
    /// changes once a day. The work is done on this thread: the store hands out
    /// one shared connection, and a second writer is a bigger risk than a
    /// hundred milliseconds on the first frame of a shift.
    fn auto_backup(&mut self) {
        const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);
        const KEEP_HOURS: i64 = 24;

        let now = std::time::Instant::now();
        if let Some(checked) = self.backup_checked
            && now.duration_since(checked) < CHECK_EVERY
        {
            return;
        }
        self.backup_checked = Some(now);

        let folder = self.state.paths.data.join("backups");
        match crate::db::backup_if_due(&self.state.store, &folder, KEEP_HOURS) {
            Ok(Some(path)) => {
                tracing::info!(path = %path.display(), "wrote the day's backup");
                self.state.auto_backup_error = None;
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(error = %format!("{err:#}"), "automatic backup failed");
                self.state.auto_backup_error = Some(format!("{err:#}"));
            }
        }
    }

    /// Entry point, handed to [`ui_shell::regions::run_app`].
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        // A theme switch takes effect here, at the top of the next frame. The
        // shell is the only place that installs global visuals; the Settings
        // screen only records the intent on `state`. The palette is the POS's
        // own — ui-kit never invents brand colors.
        if self.state.theme_dirty {
            let (palette, dark) = palette_for(self.state.theme);
            if let Some(accent) = self.state.brand_accent {
                ui_kit::theme::install_accent(ui.ctx(), palette, accent, dark);
            } else {
                ui_kit::theme::install(ui.ctx(), palette, dark);
            }
            self.state.theme_dirty = false;
        }

        // Time passes even when nobody touches anything: the idle clock is what
        // puts the till on the lock screen.
        self.state.tick(ui.ctx());

        // The shop's whole record is one file, and the person running the till
        // will not remember to copy it. Runs before anything is drawn so a slow
        // `VACUUM` delays the first frame, not a click.
        self.auto_backup();

        // One quiet manifest check a day. A slow or offline website only writes
        // to the log; it never puts an error in front of someone selling.
        let now = std::time::Instant::now();
        if self
            .update_checked
            .is_none_or(|at| now.duration_since(at) >= crate::update::CHECK_EVERY)
        {
            self.update_checked = Some(now);
            self.update.check();
        }
        for done in self.update.poll() {
            match done {
                crate::update::Done::Available(notice) => {
                    self.update_notice = Some(notice);
                    ui.ctx().request_repaint();
                }
                crate::update::Done::Current => self.update_notice = None,
                crate::update::Done::Unavailable(message) => {
                    tracing::debug!(error = %message, "update check skipped");
                }
            }
        }

        // The phone scanner and till-to-till sync live for the process, not for
        // the screen that enabled them. Sync first so a switch flipped on the
        // Settings page takes effect on the next frame, then hand every scan to
        // the same routing a keyboard scan uses.
        self.lan.sync(
            &self.state.settings.scanner,
            &self.state.settings.sync,
            self.state.settings.tax_rate_percent,
            self.state.settings.brand_accent(),
        );
        let events = self.lan.drain();
        let had_scan = !events.is_empty();
        for event in events {
            self.state.receive_scan(event);
        }
        self.state.scanner_status = self.lan.status().clone();

        // The worker parks when sync is off and is woken by the toggle. "Sync
        // now" from the card is a one-shot request, not a mode.
        self.sync.set_enabled(self.state.settings.sync.enabled);
        if std::mem::take(&mut self.state.sync_now_requested) {
            self.sync.now();
        }
        let sync_events = self.sync.drain();
        let had_sync = !sync_events.is_empty();
        for event in &sync_events {
            self.sync.observe(event);
            if let crate::sync::SyncEvent::CatalogSettings(catalog) = event
                && self.state.settings.tax_rate_percent != catalog.tax_rate_percent
            {
                // Settings change on the UI thread only; the worker hands the
                // value over instead of writing the file itself.
                self.state.settings.tax_rate_percent = catalog.tax_rate_percent;
                self.state.settings_dirty = true;
            }
        }
        if had_sync {
            // The worker records per-peer errors and last-seen times; a pass
            // that just finished is the moment to show them.
            self.state.reload_sync_peers();
        }
        self.state.sync_status = self.sync.status().clone();
        // A scan or a peer that arrived while the till was idle still lands
        // within a single frame: ask egui to repaint immediately so the cart
        // and the card update instead of waiting for the next touch.
        if had_scan || had_sync {
            ui.ctx().request_repaint();
        }

        // A healthy listener can still be unreachable, because the host
        // firewall drops the packet first. Probe the port the listener is on,
        // and let Settings ask for it to be opened. The port is shared, so one
        // probe covers scanning and sync.
        let port = (self.state.settings.scanner.enabled || self.state.settings.sync.enabled)
            .then_some(self.state.settings.scanner.port);
        self.firewall.sync(port);
        if std::mem::take(&mut self.state.firewall_allow_requested) {
            self.firewall.allow();
        }
        self.firewall.poll();
        let firewall = self.firewall.status();
        self.state.firewall = firewall.snapshot;
        self.state.firewall_busy = firewall.busy;
        self.state.firewall_error = firewall.error;

        // License activation is also one-shot. Both requests carry the machine
        // id derived from this install's UUID, so a license cannot be moved
        // from one till to another by copying settings.json.
        if std::mem::take(&mut self.state.license_activate_requested) {
            self.state.save_license_server();
            self.state.license_key_draft = self.state.license_key_draft.trim().to_uppercase();
            self.state.save_license_key();
            match crate::db::ensure_device_id(&self.state.store) {
                Ok(id) => {
                    let machine = crate::license::machine_id(&id);
                    self.state.settings.license.machine_id.clone_from(&machine);
                    self.state.settings_dirty = true;
                    self.state.license.error = None;
                    self.license.submit(crate::license::Job::Activate {
                        server: self.state.settings.license.server_url.clone(),
                        key: self.state.settings.license.license_key.clone(),
                        machine_id: machine,
                    });
                }
                Err(error) => {
                    self.state.license.error =
                        Some(format!("Could not read this till's identity: {error}"));
                }
            }
        }
        if std::mem::take(&mut self.state.license_refresh_requested) {
            let license = self.state.settings.license.clone();
            if !license.token.is_empty()
                && !license.public_key_pem.is_empty()
                && !license.machine_id.is_empty()
            {
                self.state.license.error = None;
                self.license.submit(crate::license::Job::Refresh {
                    server: license.server_url,
                    token: license.token,
                    pem: license.public_key_pem,
                    machine_id: license.machine_id,
                });
            }
        }
        if std::mem::take(&mut self.state.license_deactivate_requested) {
            let license = self.state.settings.license.clone();
            if license.deactivate_secret.is_empty() {
                self.state.license.error =
                    Some("There is no deactivation secret saved for this till.".to_owned());
            } else {
                self.state.license.error = None;
                self.license.submit(crate::license::Job::Deactivate {
                    server: license.server_url,
                    machine_id: license.machine_id,
                    secret: license.deactivate_secret,
                });
            }
        }
        if std::mem::take(&mut self.state.license_forget_requested) {
            let license = &mut self.state.settings.license;
            license.token.clear();
            license.license_key.clear();
            license.deactivate_secret.clear();
            license.public_key_pem.clear();
            license.last_check_in = 0;
            // Forgetting local data is not a way out of a revocation: only a
            // successful activation clears that flag.
            self.state.license_key_draft.clear();
            self.state.license = crate::license::status_from_config(license);
            self.state.settings_dirty = true;
        }
        for done in self.license.poll() {
            use crate::license::Done;
            match done {
                Done::Activated {
                    token,
                    secret,
                    summary,
                    pem,
                } => {
                    self.state.settings.license.token = token;
                    self.state.settings.license.public_key_pem = pem;
                    self.state.settings.license.revoked_at = 0;
                    self.state.settings.license.last_check_in = crate::license::now_seconds();
                    self.state.license =
                        crate::license::status_from_config(&self.state.settings.license);
                    if let Some(secret) = secret {
                        self.state.settings.license.deactivate_secret = secret;
                    } else {
                        self.state.license.detail =
                            format!("Already active on this machine · {summary}");
                    }
                    self.state.settings_dirty = true;
                }
                Done::Refreshed { token } => {
                    self.state.settings.license.token = token;
                    self.state.settings.license.revoked_at = 0;
                    self.state.settings.license.last_check_in = crate::license::now_seconds();
                    self.state.license =
                        crate::license::status_from_config(&self.state.settings.license);
                    self.state.settings_dirty = true;
                }
                Done::RefreshSkipped => {
                    // Offline is a normal state for this till. Recompute from
                    // the signed token and keep quiet about the missing socket.
                    let status = crate::license::status_from_config(&self.state.settings.license);
                    self.state.license.revoked = status.revoked;
                    self.state.license.detail = if status.revoked {
                        status.detail
                    } else {
                        format!("Offline · {}", status.detail)
                    };
                    self.state.license.error = None;
                }
                Done::Revoked => {
                    let license = &mut self.state.settings.license;
                    crate::license::mark_revoked(license);
                    // Put the key back in the form: if the shop is reinstated,
                    // Activate is then a single click.
                    self.state
                        .license_key_draft
                        .clone_from(&license.license_key);
                    self.state.license = crate::license::status_from_config(license);
                    self.state.settings_dirty = true;
                }
                Done::Deactivated => {
                    let license = &mut self.state.settings.license;
                    license.token.clear();
                    license.deactivate_secret.clear();
                    license.license_key.clear();
                    license.last_check_in = 0;
                    license.revoked_at = 0;
                    self.state.license_key_draft.clear();
                    self.state.license_confirm_deactivate = false;
                    self.state.license = crate::license::Status {
                        detail:
                            "Deactivated. The seat is free and this till no longer keeps the key."
                                .to_owned(),
                        error: None,
                        expiring_soon: false,
                        busy: false,
                        revoked: false,
                    };
                    self.state.settings_dirty = true;
                }
                Done::Failed { message } => {
                    self.state.license.error = Some(message);
                }
            }
            ui.ctx().request_repaint();
        }
        self.state.license.busy = self.license.busy();
        if self.state.license.busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }

        // A file question is answered in the system's window, on its own
        // thread. Look for the answer every frame, and keep frames coming while
        // the question is open: nothing else would wake the till, and the file
        // would sit unread until the operator touched the window again.
        self.state.poll_dialog();
        if self.state.dialog_busy() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }

        // A license that is revoked, expired or past its offline grace owns the
        // whole screen. The card on it stays reachable so a renewed key can be
        // activated without a reinstall.
        if crate::license::license_locked(&self.state.settings.license) {
            let palette = ui_kit::theme::current(ui.ctx());
            ui.painter().rect_filled(
                ui.max_rect(),
                egui::CornerRadius::ZERO,
                egui::Color32::from(palette.bg),
            );
            crate::modules::license_lock_screen(ui, &mut self.state);
            self.persist();
            return;
        }

        // Locked is a whole screen, not a modal over the workspace: the takings
        // behind it are the reason for the lock, and a modal leaves them legible
        // around its edges.
        if self.state.locked() {
            // The panels below paint their own fills, so the normal frame needs
            // no background of its own. Locked, there are no panels: the root
            // `Ui` is bare, and without this the lock screen would float on
            // whatever the compositor happens to have behind the window.
            let palette = ui_kit::theme::current(ui.ctx());
            ui.painter().rect_filled(
                ui.max_rect(),
                egui::CornerRadius::ZERO,
                egui::Color32::from(palette.bg),
            );
            let logo = self
                .brand_logo
                .get_or_insert_with(|| crate::auth::brand_logo(ui.ctx()));
            crate::auth::lock_screen(ui, &mut self.state, logo);
            self.persist();
            return;
        }

        // The palette and hotkey router are role-scoped. Rebuild them at the
        // first frame after a new person signs in, not on every frame.
        self.sync_role();

        // First run is a single question: nothing behind the modal is reachable,
        // so module hotkeys and the palette stay off until it is answered.
        let setup = self.state.needs_currency;
        if !setup {
            self.handle_keys(ui.ctx());
        }
        self.draw_frame(ui);
        // Drawn after the frame so the modal's backdrop covers it. `Modal` puts
        // itself in the foreground layer, but a same-frame repaint is cheaper
        // than waiting for one more.
        if !setup {
            self.palette.show(ui.ctx(), &self.commands, &mut self.state);
        }
        self.currency_picker(ui.ctx());
        // The product form is owned by the Products module but drawn here, with
        // the rest of the foreground: a modal inside a module's workspace would
        // be clipped to that panel and could not dim the list behind it.
        crate::modules::product_editor_modal(ui.ctx(), &mut self.state);
        crate::modules::warning_modal(ui.ctx(), &mut self.state);
        // The supplier directory's form, owned by its module for the same
        // reason and drawn in the same foreground layer.
        crate::modules::supplier_editor_modal(ui.ctx(), &mut self.state);
        // Inventory's three surfaces: starting a count, recording one movement,
        // and reading the ledger behind one product. Drawn in that order so a
        // history modal never opens underneath a movement form.
        crate::modules::track_modal(ui.ctx(), &mut self.state);
        crate::modules::stock_move_modal(ui.ctx(), &mut self.state);
        crate::modules::stock_history_modal(ui.ctx(), &mut self.state);
        crate::modules::count_modal(ui.ctx(), &mut self.state);
        crate::modules::global_history_modal(ui.ctx(), &mut self.state);
        // Choosing the file to read or the folder to write into. Drawn before
        // the typed import form so that "Type path instead" can hand the
        // screen over in the same frame, without a flash of both.
        crate::picker::picker_modal(ui.ctx(), &mut self.state);
        // The bulk sibling of the product editor: a CSV import is one owner's
        // setup job, but it still owns the screen while it reads its file.
        crate::modules::import_modal(ui.ctx(), &mut self.state);
        // The receipt behind a sales row, one tap from either list that shows
        // sales; it owns the screen while it holds the floor.
        crate::modules::sale_detail_modal(ui.ctx(), &mut self.state);
        // Setting a cart line's count, which must finish before the basket can
        // be paid for: the modal is drawn under payment so a shortcut cannot
        // leave a quantity editor floating over a sale in progress.
        crate::modules::cart_quantity_modal(ui.ctx(), &mut self.state);
        // A regular paying off an earlier credit sale, after the basket is
        // built but before the till hands the keys to a manager override.
        crate::modules::credit_settle_modal(ui.ctx(), &mut self.state);
        // Paying a supplier, open from a received trip. Drawn before the
        // override modal so a manager's approval still owns the screen.
        crate::modules::supplier_payment_modal(ui.ctx(), &mut self.state);
        // Paying is not a modal: it is the cart's footer. Drawn by the Sell
        // module itself, so there is nothing to show here — the only thing that
        // still owns the screen at this point is a manager's authority.
        crate::auth::override_modal(ui.ctx(), &mut self.state);
        self.persist();
    }

    /// The role whose navigation the frame should show. Locked means no
    /// session, and the most restrictive rail is the safe default.
    fn current_role(&self) -> Role {
        self.state
            .session
            .as_ref()
            .map(|session| session.role)
            .unwrap_or(Role::Cashier)
    }

    fn sync_role(&mut self) {
        let role = self.current_role();
        if self.commands_role != Some(role) {
            self.commands = crate::commands::all(role);
            self.commands_role = Some(role);
        }
    }

    /// The currency chooser: required on first run, optional from Settings while
    /// the till still has no sales.
    ///
    /// A modal because a till with no currency cannot price anything, and on
    /// first run it is not dismissible: there is no "later" for a setting every
    /// amount on the screen depends on.
    fn currency_picker(&mut self, ctx: &egui::Context) {
        // The owner picks the currency: setup comes first, so the till has
        // somebody responsible for its amounts before it stores any.
        if self.state.session.is_none() {
            return;
        }

        let required = self.state.needs_currency;
        if !required && !self.state.currency_picker {
            return;
        }

        // Read what the closure needs into locals: it borrows `self.state`
        // immutably while the write happens after the modal closes.
        let current = self.state.currency;
        let error = self.state.currency_error.clone();
        let mut chosen = None;
        let mut cancel = false;

        crate::modules::modal(ctx, egui::Id::new("pos_currency_picker")).show(ctx, |ui| {
            ui.set_width(400.0);

            ui.label(components::semibold("Currency").size(TYPE.heading));
            components::caption(
                ui,
                "One currency per till. It is stored with the database and locked \
                 after the first sale.",
            );

            ui.add_space(SPACING.md);

            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for (title, choices) in currencies::GROUPS {
                        currency_group(ui, title, choices, current, &mut chosen);
                    }
                });

            if let Some(error) = &error {
                ui.add_space(SPACING.sm);
                ui.label(
                    egui::RichText::new(error)
                        .size(TYPE.small)
                        .color(ui.visuals().error_fg_color),
                );
            }

            if !required {
                actions::footer(ui, |ui| {
                    if actions::secondary(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            }
        });

        if cancel {
            self.state.currency_picker = false;
        }
        if let Some(currency) = chosen {
            self.state.set_currency(currency);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let mut jump = None;
        let order = modules::views(self.current_role());
        ctx.input(|input| {
            // Walk the visible rail, not the whole module table: an F-key for a
            // destination this role cannot use should do nothing, not open a
            // manager prompt from a key the cashier pressed by accident.
            for &view in order {
                if input.key_pressed(view.hotkey()) {
                    jump = Some(modules::landing(view));
                }
            }
        });
        // Through the same gate as the rail and the palette: an F-key is a route
        // into a module like any other. Not while a sale is being paid for: the
        // tender lives in the Sell cart, and jumping away would hide the money
        // the cashier is holding.
        if let Some(index) = jump
            && !self.state.is_tendering()
        {
            modules::open(&mut self.state, index);
        }

        let (toggle_sidebar, open_palette, toggle_theme, lock, take_payment) = ctx.input(|input| {
            let command = input.modifiers.command;
            (
                command && input.key_pressed(keys::SIDEBAR),
                command && input.key_pressed(keys::PALETTE),
                command && input.key_pressed(keys::THEME),
                command && input.key_pressed(keys::LOCK),
                (command && input.key_pressed(keys::PAY_ENTER)) || input.key_pressed(keys::PAY_F12),
            )
        });

        if toggle_sidebar {
            self.state.toggle_sidebar();
        }
        if open_palette {
            self.palette.request_open();
        }
        if toggle_theme {
            self.state.toggle_theme();
        }
        // Locking wins over anything else pressed in the same frame: whatever was
        // about to happen, it should happen to someone who is signed in.
        if lock {
            self.state.lock();
            return;
        }
        // Escape backs out of whatever is on top. While a sale is being paid
        // for that is the tender panel: the basket is untouched, so the cashier
        // lands exactly where they were rather than in an empty till.
        if self.state.payment.is_some() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.state.close_payment();
            return;
        }
        // Not while another modal owns the keyboard: the product and supplier
        // forms save on Enter, and a payment opening behind one would be a
        // second, invisible thing to dismiss.
        if take_payment
            && self.state.product_editor.is_none()
            && self.state.supplier_editor.is_none()
            && self.state.stock_editor.is_none()
            && self.state.stock_move.is_none()
            && self.state.stock_history.is_none()
            && self.state.cart_quantity.is_none()
            && self.state.payment.is_none()
        {
            self.state.start_payment();
        }
    }

    fn draw_frame(&mut self, ui: &mut egui::Ui) {
        // Borrow the fields separately: the closures below need `state` mutably
        // while the frame reads `modules`.
        let Self {
            state,
            modules,
            update_notice,
            update_dismissed,
            ..
        } = self;

        let active = state.module;
        let role = state
            .session
            .as_ref()
            .map(|session| session.role)
            .unwrap_or(Role::Cashier);
        let order = modules::views(role);
        let rail: Vec<RailItem> = order
            .iter()
            .map(|&view| RailItem {
                icon: view.icon(),
                label: view.label(),
                hotkey: view.hotkey().name(),
            })
            .collect();
        let selected = order
            .iter()
            .position(|&view| view == modules::view_of(active))
            .unwrap_or(usize::MAX);

        regions::status(ui, |ui| status_bar(ui, state));

        // The rail's index is the visible row, not the view: the order is
        // role-filtered, so row 1 is Day for everyone and row 2 only exists for
        // a manager.
        //
        // While the tender owns the screen the rail stops working: switching
        // views mid-payment would leave a sale open behind a page that cannot
        // show it. A panel cannot be wrapped in a disabled scope without
        // breaking the layout it carves, so the click is dropped and a veil
        // dims the rail the way the grid dims behind the tender.
        let tendering = state.is_tendering();
        let rail_rect = egui::Rect::from_min_size(
            ui.available_rect_before_wrap().min,
            egui::vec2(size::RAIL, ui.available_height()),
        );
        if let Some(next) = regions::rail(ui, &rail, selected)
            && !tendering
        {
            modules::open(state, modules::landing(order[next]));
        }
        if tendering {
            let palette = ui_kit::theme::current(ui.ctx());
            let bg = egui::Color32::from(palette.bg);
            ui.painter().rect_filled(
                rail_rect,
                egui::CornerRadius::ZERO,
                egui::Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 170),
            );
        }

        let module = &mut modules[active];
        if module.has_sidebar() {
            let spec = match module.fixed_sidebar() {
                Some(width) => Sidebar::new(width).fixed(),
                None => Sidebar::default(),
            };

            // `show_collapsible` flips this flag when the user drags the sidebar
            // shut, so the state is committed after the frame rather than read once.
            let mut open = state.sidebar_open(active);
            // The sidebar is part of the map, not of the cart: while the tender owns
            // the screen it dims with the grid. On Sell that stops a category tap
            // from re-filtering the products behind the panel the cashier is reading.
            regions::sidebar(ui, spec, &mut open, |ui| {
                if tendering {
                    ui.set_opacity(0.35);
                    ui.disable();
                }
                // A long category list scrolls instead of running under the panel's
                // edge; the sidebar owns the height it is given.
                egui::ScrollArea::vertical()
                    .id_salt(("sidebar", active))
                    .auto_shrink([false, false])
                    .show(ui, |ui| module.sidebar(ui, state));
            });
            state.set_sidebar_open(active, open);
        }

        regions::workspace(ui, |ui| {
            // The update notice sits above the page, outside its scroll area,
            // so it stays visible however long the list underneath is. It is
            // the only thing the app does with the manifest: open a browser at
            // the release page, leave the download and install to the shop.
            if let Some(notice) = update_notice.as_ref()
                && update_dismissed.as_ref() != Some(&notice.version)
            {
                let palette = ui_kit::theme::current(ui.ctx());
                egui::Frame::new()
                    .fill(egui::Color32::from(palette.accent_soft))
                    .inner_margin(egui::Margin::symmetric(SPACING.md as i8, SPACING.sm as i8))
                    .corner_radius(egui::CornerRadius::same(RADII.sm as u8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Update available: {}",
                                    notice.version
                                ))
                                .strong(),
                            );
                            ui.add_space(SPACING.md);
                            if crate::actions::primary_compact(ui, "Download").clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(&notice.url));
                            }
                            if crate::actions::quiet_compact(ui, "Not now").clicked() {
                                *update_dismissed = Some(notice.version.clone());
                            }
                        });
                        if !notice.notes.is_empty() {
                            ui.label(egui::RichText::new(&notice.notes).small());
                        }
                    });
                ui.add_space(SPACING.md);
            }

            // A view with more than one page shows its tabs where a page title
            // would go. Sell has one page, so it gets no tab strip: the counter
            // is the counter, and its page bar carries the scan field alone.
            let tabs = modules::tabs(modules::view_of(state.module), role);
            if tabs.len() > 1
                && let Some(index) = tab_strip(ui, tabs, state.module)
            {
                modules::open(state, index);
            }

            // Pages scroll as a whole: the dashboard's 30-day chart and the
            // staff list both run past the fold, and a page that cannot scroll
            // hides the bottom of itself. Sell opts out — its cart is pinned to
            // the pane, and an unbounded height would un-pin it.
            let active = state.module;
            let module = &mut modules[active];
            // Pinned actions sit outside the scroll area: a long list must not
            // take "New product" or "Export" past the fold with it.
            module.toolbar(ui, state);
            if module.scrolls() {
                egui::ScrollArea::vertical()
                    .id_salt(("page", active))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        module.workspace(ui, state);
                        // The panel margin frames the viewport, not the end of
                        // the page. Without this, a long list finishes flush
                        // against the bottom edge and looks cut off.
                        ui.add_space(SPACING.lg);
                    });
            } else {
                module.workspace(ui, state);
            }
        });
    }

    fn persist(&mut self) {
        if self.state.prefs_dirty {
            let prefs = Prefs {
                version: Prefs::CURRENT,
                module: self.state.module,
                sidebar: self.state.sidebar_open.clone(),
            };

            match config::save(&self.prefs_path, &prefs) {
                Ok(()) => self.state.prefs_dirty = false,
                Err(err) => {
                    // Clear the flag anyway: retrying every frame would rewrite
                    // the log 60 times a second, and a config directory that
                    // cannot be written is not something this loop can fix.
                    self.state.prefs_dirty = false;
                    tracing::warn!(error = %err, path = %self.prefs_path.display(), "could not save prefs");
                }
            }
        }

        if self.state.settings_dirty {
            let path = self.state.paths.settings.clone();
            match config::save(&path, &self.state.settings) {
                Ok(()) => {
                    self.state.settings_dirty = false;
                    // A phone's catalog snapshot carries the tax rate and the
                    // cash step, and those live in settings rather than a table.
                    // Table writes bump this by trigger; this one needs a hand.
                    if let Err(err) = crate::db::bump_catalog_version(&self.state.store) {
                        tracing::warn!(error = %err, "could not bump the catalog version");
                    }
                }
                Err(err) => {
                    self.state.settings_dirty = false;
                    tracing::warn!(error = %err, path = %path.display(), "could not save settings");
                }
            }
        }
    }
}

fn status_bar(ui: &mut egui::Ui, state: &mut State) {
    let muted = ui.visuals().weak_text_color();
    let palette = ui_kit::theme::current(ui.ctx());

    // Left cluster: what the terminal knows about itself. A till that syncs still
    // sells alone; this segment says whether it is currently keeping company.
    let sync = &state.sync_status;
    let (sync_icon, sync_text, sync_color) = if !state.settings.sync.enabled {
        (Icon::UNSYNCED, "local only".to_owned(), muted)
    } else if sync.error.is_some() {
        (
            Icon::OFFLINE,
            "sync error".to_owned(),
            egui::Color32::from(palette.danger),
        )
    } else if sync.syncing {
        (Icon::ONLINE, "syncing…".to_owned(), muted)
    } else {
        (
            Icon::ONLINE,
            crate::state::count_label(sync.peers as i64, "till", "tills"),
            muted,
        )
    };
    regions::status_item(ui, sync_icon, &sync_text, sync_color);

    let cart = format!(
        "{} - {}",
        crate::state::count_label(state.cart_count(), "item", "items"),
        state.money(state.cart_total_minor())
    );

    // Shortcut hints live where the eye already is: the bar is always visible,
    // so the keys are learned once instead of being buried in a help screen.
    //
    // They also give way first. The right cluster is drawn last and right
    // aligned, so on a narrow bar it does not push the hints aside — it paints
    // over them. Measuring it first means the hints drop out instead: the
    // takings are why the bar exists, and every shortcut is in the palette.
    let cashier = state
        .session
        .as_ref()
        .map(|session| format!("{} · {}", session.name, session.role.label()))
        .unwrap_or_else(|| "no cashier".to_owned());
    let reserved = segment_width(ui, &cart)
        + segment_width(ui, &cashier)
        + text_width(ui, concat!("v", env!("CARGO_PKG_VERSION")), false)
        + (size::STATUS_ICON + 4.0) * 2.0
        + SPACING.lg * 3.0;

    hint(ui, "Ctrl+P", "commands", muted);
    if hint_fits(ui, "Ctrl+B", "sidebar", reserved) {
        hint(ui, "Ctrl+B", "sidebar", muted);
    }
    if hint_fits(ui, "Ctrl+L", "lock", reserved) {
        hint(ui, "Ctrl+L", "lock", muted);
    }

    regions::status_end(ui, |ui| {
        // Right-to-left layout: register in reverse of the visual order.
        ui.label(
            egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                .size(TYPE.status)
                .weak(),
        );
        theme_toggle(ui, state);
        lock_button(ui, state);
        regions::status_item(ui, Icon::USER, &cashier, muted);
        regions::status_item(ui, Icon::CART, &cart, muted);
    });
}

/// A visible way out, beside the appearance switch. The shortcut stays, but a
/// cashier should not have to know it to hand the till to the next person.
fn lock_button(ui: &mut egui::Ui, state: &mut State) {
    let icon = Icon::named("lock").unwrap_or(Icon::USER);
    if components::icon_button(ui, icon, size::STATUS_ICON + 4.0)
        .on_hover_text("Lock the till (Ctrl+L)")
        .clicked()
    {
        state.lock();
    }
}

/// Width of a label at status size. The bar measures before it draws so a hint
/// can step aside instead of being painted over.
fn text_width(ui: &egui::Ui, text: &str, mono: bool) -> f32 {
    let family = if mono {
        egui::FontFamily::Monospace
    } else {
        egui::FontFamily::Proportional
    };
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::FontId::new(TYPE.status, family),
            egui::Color32::WHITE,
        )
        .size()
        .x
}

/// One status segment: icon, gap, label.
fn segment_width(ui: &egui::Ui, text: &str) -> f32 {
    size::STATUS_ICON + SPACING.sm + text_width(ui, text, false)
}

/// Whether one more hint still leaves room for the right cluster.
fn hint_fits(ui: &egui::Ui, key: &str, action: &str, reserved: f32) -> bool {
    let width = text_width(ui, key, true) + text_width(ui, action, false) + SPACING.lg * 2.0;
    ui.available_width() - width > reserved
}

/// A key and what it does, in one muted segment.
fn hint(ui: &mut egui::Ui, key: &str, action: &str, muted: egui::Color32) {
    ui.horizontal_centered(|ui| {
        ui.label(
            egui::RichText::new(key)
                .size(TYPE.status)
                .monospace()
                .color(ui.visuals().strong_text_color()),
        );
        ui.label(egui::RichText::new(action).size(TYPE.status).color(muted));
    });
}

/// Appearance toggle. Settings still exists for the people who look there, but
/// flipping the lights should not cost a screen change.
fn theme_toggle(ui: &mut egui::Ui, state: &mut State) {
    let dark = state.theme == Theme::Dark;
    let icon = if dark { Icon::SUN } else { Icon::MOON };
    let tip = if dark {
        "Switch to light (Ctrl+T)"
    } else {
        "Switch to dark (Ctrl+T)"
    };

    if components::icon_button(ui, icon, size::STATUS_ICON + 4.0)
        .on_hover_text(tip)
        .clicked()
    {
        state.toggle_theme();
    }
}

/// One titled block of country rows.
///
/// `chosen` is an out-parameter because the modal's closure borrows the state
/// immutably; the write happens once the modal has closed.
fn currency_group(
    ui: &mut egui::Ui,
    title: &str,
    choices: &[currencies::Choice],
    current: Currency,
    chosen: &mut Option<Currency>,
) {
    components::section_title(ui, title);
    for choice in choices {
        // A country ISO lists no regular currency for is skipped rather than
        // shown as a row that cannot be picked.
        let Some(currency) = choice.currency() else {
            continue;
        };
        let row = format!("{}  -  {}", choice.label, currency.code());
        if regions::nav_item(ui, currency == current, &row).clicked() {
            *chosen = Some(currency);
        }
    }
    ui.add_space(SPACING.sm);
}

/// The tabs of the current view, as one flat row.
///
/// A tab is a page of the same job, so it sits where a page title would: a
/// single row of words, the active one tinted and underlined. Nothing is hidden
/// behind a tab and nothing behind it hides another one — that is the whole
/// point of collapsing eight rail rows into three views.
///
/// Returns the tab that was clicked, if any. The caller opens it before drawing
/// the page, so the switch lands in the same frame: the only thing left over
/// from the old page is the sidebar, which the next repaint corrects.
///
/// The selected cell is `accent_soft`: the same "selected" idiom the rail and
/// the sidebars use. The page no longer repeats the tab name as a heading, so
/// the active tab has to carry that identity on its own.
pub fn underline_tabs(
    ui: &mut egui::Ui,
    id: egui::Id,
    tabs: &[usize],
    selected: usize,
) -> Option<usize> {
    const HEIGHT: f32 = 40.0;
    const TAB_PADDING_X: f32 = 16.0;
    const ICON_SIZE: f32 = 16.0;
    const ICON_GAP: f32 = 6.0;
    // A step up from `TYPE.body` (15.0): tabs are navigation, not body copy,
    // and the extra point keeps them from reading as just another line of text
    // now that the page no longer repeats them as a heading.
    const TAB_FONT: f32 = 16.0;

    let palette = ui_kit::theme::current(ui.ctx());
    let full = ui.available_rect_before_wrap();
    let bar_rect = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), HEIGHT));

    // Top corners only: a square bottom edge is what makes the cell read as a
    // tab sitting on the rule rather than a chip floating above it.
    let cell_radius = egui::CornerRadius {
        nw: RADII.sm as u8,
        ne: RADII.sm as u8,
        sw: 0,
        se: 0,
    };

    // Full-width baseline divider along the bottom edge of the tab bar.
    let baseline_y = bar_rect.bottom();
    ui.painter().hline(
        bar_rect.x_range(),
        baseline_y,
        egui::Stroke::new(1.0, palette.border),
    );

    let mut clicked = None;
    let mut selected_rect = None;

    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bar_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row_ui.spacing_mut().item_spacing.x = SPACING.xs;

    for &index in tabs {
        let is_selected = index == selected;
        let label = modules::tab_label(index);
        let icon = modules::tab_icon(index);

        let font_id = if is_selected {
            egui::FontId::new(TAB_FONT, ui_kit::theme::semibold())
        } else {
            egui::FontId::proportional(TAB_FONT)
        };

        // Measure galley to determine exact content width + icon + generous padding
        let text_color = if is_selected {
            egui::Color32::from(palette.accent_ink())
        } else {
            egui::Color32::from(palette.text_muted)
        };

        let temp_galley =
            row_ui
                .painter()
                .layout_no_wrap(label.to_owned(), font_id.clone(), text_color);

        let content_width = ICON_SIZE + ICON_GAP + temp_galley.size().x;
        let tab_width = content_width + TAB_PADDING_X * 2.0;
        let (tab_rect, response) =
            row_ui.allocate_exact_size(egui::vec2(tab_width, HEIGHT), egui::Sense::click());

        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);

        if is_selected {
            selected_rect = Some(tab_rect);
        }

        if row_ui.is_rect_visible(tab_rect) {
            let painter = row_ui.painter();

            // Hover is the neutral surface, not the accent wash: the theme uses
            // `accent_soft` for both hover and selection, so an accent hover
            // would be indistinguishable from the selected tab.
            let (bg_fill, draw_color) = if is_selected {
                (
                    egui::Color32::from(palette.accent_soft),
                    egui::Color32::from(palette.accent_ink()),
                )
            } else if response.hovered() {
                (
                    row_ui.visuals().widgets.hovered.bg_fill,
                    egui::Color32::from(palette.text),
                )
            } else {
                (
                    egui::Color32::TRANSPARENT,
                    egui::Color32::from(palette.text_muted),
                )
            };

            // Stop one pixel short of the baseline so the rule still runs under
            // the cell; the accent indicator covers that gap when selected.
            let cell = egui::Rect::from_min_max(
                tab_rect.min,
                egui::pos2(tab_rect.right(), baseline_y - 1.0),
            );

            if bg_fill != egui::Color32::TRANSPARENT {
                painter.rect_filled(cell, cell_radius, bg_fill);
            }

            // The tab has no frame, so this ring is the only thing that shows
            // focus: without it the Tab key would move through the strip
            // invisibly. Accent ink clears 4.5:1 on both the canvas and the
            // selected cell's wash, which is well past the 3:1 floor.
            if response.has_focus() {
                painter.rect_stroke(
                    cell,
                    cell_radius,
                    egui::Stroke::new(2.0, egui::Color32::from(palette.accent_ink())),
                    egui::StrokeKind::Inside,
                );
            }

            let galley = painter.layout_no_wrap(label.to_owned(), font_id, draw_color);
            let start_x = tab_rect.center().x - content_width * 0.5;

            // Draw icon
            let icon_rect = egui::Rect::from_min_size(
                egui::pos2(start_x, tab_rect.center().y - ICON_SIZE * 0.5),
                egui::vec2(ICON_SIZE, ICON_SIZE),
            );
            icon.image(ICON_SIZE, draw_color)
                .paint_at(&row_ui, icon_rect);

            // Draw label
            let text_pos = egui::pos2(
                start_x + ICON_SIZE + ICON_GAP,
                tab_rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(text_pos, galley, draw_color);
        }

        if response.clicked() {
            clicked = Some(index);
        }
    }

    // Active indicator bar: 2.5px solid accent bar drawn flush over baseline
    if let Some(target) = selected_rect {
        let anim_min_x =
            ui.ctx()
                .animate_value_with_time(id.with("tab_min_x"), target.left(), 0.12);
        let anim_max_x =
            ui.ctx()
                .animate_value_with_time(id.with("tab_max_x"), target.right(), 0.12);

        let indicator = egui::Rect::from_min_max(
            egui::pos2(anim_min_x, baseline_y - 2.0),
            egui::pos2(anim_max_x, baseline_y + 0.5),
        );
        ui.painter().rect_filled(
            indicator,
            egui::CornerRadius::same(1),
            egui::Color32::from(palette.accent_ink()),
        );
    }

    ui.advance_cursor_after_rect(bar_rect);
    clicked
}

/// The tabs of the current view, as one flat row.
///
/// Returns the tab that was clicked, if any.
fn tab_strip(ui: &mut egui::Ui, tabs: &[usize], active: usize) -> Option<usize> {
    underline_tabs(ui, egui::Id::new("view_tabs"), tabs, active)
}

//! UI preferences that survive a restart.
//!
//! Deliberately separate from `settings.json`: settings are the terminal's
//! configuration (theme, printer, tax), preferences are one person's habits.
//! Mixing them means a shared till rewrites the shop's configuration every time
//! someone collapses a sidebar.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Layout version. Bumped when a module index changes meaning, so a file
    /// written by an older build can be moved across the change instead of
    /// landing on the wrong screen.
    pub version: u32,

    /// Per-module sidebar visibility.
    ///
    /// A `Vec` rather than a fixed array: adding a module must not invalidate an
    /// older file, and an unknown index simply defaults to open.
    pub sidebar: Vec<bool>,
}

impl Prefs {
    /// The current layout version.
    pub const CURRENT: u32 = 1;

    /// Move a file written by an older build onto the current module list.
    ///
    /// Stock used to be its own module at index 6; it now lives in Catalog, so
    /// the old sidebar row has to be dropped for the modules after it to keep
    /// their own open/closed habit. Which screen opens at boot is not a habit:
    /// the till always starts on Sell.
    pub fn normalize(&mut self) {
        if self.version >= Self::CURRENT {
            return;
        }

        if self.sidebar.len() > 6 {
            self.sidebar.remove(6);
        }
        self.version = Self::CURRENT;
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            version: Self::CURRENT,
            sidebar: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_stock_sidebar_row_is_dropped() {
        let mut prefs = Prefs {
            version: 0,
            sidebar: vec![false; 8],
        };

        prefs.normalize();

        assert_eq!(prefs.sidebar.len(), 7);
        assert_eq!(prefs.version, Prefs::CURRENT);
    }

    #[test]
    fn a_current_file_is_left_alone() {
        let mut prefs = Prefs {
            version: Prefs::CURRENT,
            sidebar: vec![true; 7],
        };

        prefs.normalize();

        assert_eq!(prefs.sidebar.len(), 7);
    }

    #[test]
    fn a_file_with_a_saved_module_still_loads() {
        // Files written before this field was removed carry `module`. Serde
        // ignores it, so the till still opens and starts on Sell.
        let prefs: Prefs =
            serde_json::from_str(r#"{"version":1,"module":5,"sidebar":[]}"#).expect("load");

        assert_eq!(prefs.version, Prefs::CURRENT);
        assert!(prefs.sidebar.is_empty());
    }

    #[test]
    fn a_fresh_file_is_current() {
        assert_eq!(Prefs::default().version, Prefs::CURRENT);
    }
}

//! Zedko POS palettes — the app owns its own brand colors.
//!
//! `ui-kit` provides the mechanism (`Theme`, `Palette`, `install`); this
//! module provides the values. A school till, a clinic desk, and this coffee
//! & boutique POS all look different, and none of that belongs in the shared
//! lib.

use ui_kit::tokens::{Palette, Rgb};

/// Dark theme — neutral graphite.
///
/// Slate-obsidian chrome, tonal slate surfaces, one confident blue for the
/// actions that matter. Cool and calm for low-light hours; the brand accent is
/// still available as an override, but the system itself stays neutral so a
/// status colour is never mistaken for a shop colour.
pub const DARK: Palette = Palette {
    bg: Rgb::hex(0x0b_12_20),
    surface: Rgb::hex(0x13_1c_2b),
    surface_alt: Rgb::hex(0x1d_29_39),
    text: Rgb::hex(0xf9_fa_fb),
    text_muted: Rgb::hex(0x98_a2_b3),
    accent: Rgb::hex(0x25_63_eb),
    accent_text: Rgb::hex(0xff_ff_ff),
    accent_soft: Rgb::hex(0x1e_3a_63),
    border: Rgb::hex(0x2d_3a_4b),
    border_strong: Rgb::hex(0x66_70_85),
    danger: Rgb::hex(0xf9_70_66),
    success: Rgb::hex(0x32_d5_83),
    warning: Rgb::hex(0xfd_b0_22),
};

/// Light theme — neutral paper, the till's default.
///
/// Grey-white canvas, white surfaces, hairline borders, one accent. A till
/// sits under shop lighting; next to a window a dark screen reads as a dead
/// terminal to a customer. Warm brand colours live in the accent override,
/// not in the chrome, so every status means the same thing on every screen.
pub const LIGHT: Palette = Palette {
    bg: Rgb::hex(0xf4_f5_f7),
    surface: Rgb::hex(0xff_ff_ff),
    surface_alt: Rgb::hex(0xee_f0_f3),
    text: Rgb::hex(0x10_18_28),
    text_muted: Rgb::hex(0x66_70_85),
    accent: Rgb::hex(0x25_63_eb),
    accent_text: Rgb::hex(0xff_ff_ff),
    accent_soft: Rgb::hex(0xe8_ef_fe),
    border: Rgb::hex(0xe4_e7_ec),
    border_strong: Rgb::hex(0x66_70_85),
    danger: Rgb::hex(0xb4_23_18),
    success: Rgb::hex(0x06_76_47),
    warning: Rgb::hex(0xb5_47_08),
};

/// High-contrast dark palette.
///
/// Black canvas, white text, yellow accent. This is a separate destination,
/// not a flag on `Dark`: the contrast choice is stored as its own theme so two
/// settings can never disagree about what the till is doing.
pub const CONTRAST: Palette = Palette {
    bg: Rgb::hex(0x00_00_00),
    surface: Rgb::hex(0x0a_0a_0a),
    surface_alt: Rgb::hex(0x1a_1a_1a),
    text: Rgb::hex(0xff_ff_ff),
    text_muted: Rgb::hex(0xd9_d9_d9),
    accent: Rgb::hex(0xff_d4_00),
    accent_text: Rgb::hex(0x00_00_00),
    accent_soft: Rgb::hex(0x3d_33_00),
    border: Rgb::hex(0x59_59_59),
    border_strong: Rgb::hex(0xb3_b3_b3),
    danger: Rgb::hex(0xff_6b_6b),
    success: Rgb::hex(0x66_e0_a3),
    warning: Rgb::hex(0xff_b0_00),
};

/// The palette for the given appearance choice.
pub fn palette_for(theme: ui_kit::theme::Theme) -> (&'static Palette, bool) {
    match theme {
        ui_kit::theme::Theme::Light => (&LIGHT, false),
        ui_kit::theme::Theme::Dark => (&DARK, true),
        ui_kit::theme::Theme::Contrast => (&CONTRAST, true),
    }
}

/// Chart bars carry no state, so they are deliberately not the accent: in this
/// app blue is the colour of things you can press, and a bar is a recorded
/// fact. Violet also stays clear of the green "paid" and red "wrong" roles.
/// Kept here, not in the chart module, so every raw colour has one home.
pub fn chart_hue(dark: bool) -> ui_kit::tokens::Rgb {
    if dark {
        Rgb::hex(0xa5_96_ff)
    } else {
        Rgb::hex(0x6a_5c_e8)
    }
}

// ---------------------------------------------------------------------------
// Staff avatars
// ---------------------------------------------------------------------------

/// Muted avatar fills, all tonal washes of the neutral system rather than four
/// unrelated brand colours. A person's tint is derived from their name so it
/// stays the same every time they sign in — no photo, no file, no extra field.
///
/// These are decorative: the initials carry the identity and the selected tile
/// carries the state. The tests below still hold them to AA text contrast.
pub const AVATAR_TINTS_LIGHT: [Rgb; 4] = [
    Rgb::hex(0xe8_ee_fc), // accent wash
    Rgb::hex(0xee_f1_f5), // slate wash
    Rgb::hex(0xec_f3_ef), // success wash
    Rgb::hex(0xf4_eef0),  // neutral warm wash
];

pub const AVATAR_TINTS_DARK: [Rgb; 4] = [
    Rgb::hex(0x1e_3a_63),
    Rgb::hex(0x22_30_47),
    Rgb::hex(0x1d_35_2c),
    Rgb::hex(0x34_23_2a),
];

pub const AVATAR_INK_LIGHT: Rgb = LIGHT.text;
pub const AVATAR_INK_DARK: Rgb = DARK.text;

/// A stable tint for a name. FNV-1a is enough here: this is a visual index,
/// not a hash table, and collisions are harmless.
fn name_hash(name: &str) -> u32 {
    let mut hash = 2_166_136_261_u32;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

pub fn avatar_tint(name: &str, dark: bool) -> Rgb {
    let tints = if dark {
        AVATAR_TINTS_DARK
    } else {
        AVATAR_TINTS_LIGHT
    };
    tints[(name_hash(name) % tints.len() as u32) as usize]
}

pub fn avatar_ink(dark: bool) -> Rgb {
    if dark {
        AVATAR_INK_DARK
    } else {
        AVATAR_INK_LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_kit::tokens::BRANDS;

    /// Status and body text sit on the canvas or a card. Both are checked so a
    /// vivid role cannot pass on the page and disappear inside a card.
    #[test]
    fn static_text_roles_clear_aa_on_canvas_and_surface() {
        for (name, palette) in [("light", LIGHT), ("dark", DARK), ("contrast", CONTRAST)] {
            for (role, color) in [
                ("text", palette.text),
                ("muted", palette.text_muted),
                ("danger", palette.danger),
                ("success", palette.success),
                ("warning", palette.warning),
            ] {
                for (surface, background) in [("canvas", palette.bg), ("surface", palette.surface)]
                {
                    assert!(
                        color.contrast_ratio(background) >= 4.5,
                        "{name} {role} on {surface} is below 4.5:1"
                    );
                }
            }
        }
    }

    /// `border_strong` is the visible edge of inputs and focusable controls.
    /// WCAG treats it as a non-text boundary, so 3:1 is the bar.
    #[test]
    fn the_strong_border_is_visible_on_both_surfaces() {
        for (name, palette) in [("light", LIGHT), ("dark", DARK), ("contrast", CONTRAST)] {
            for (surface, background) in [("canvas", palette.bg), ("surface", palette.surface)] {
                assert!(
                    palette.border_strong.contrast_ratio(background) >= 3.0,
                    "{name} strong border on {surface} is below 3:1"
                );
            }
        }
    }

    /// The shipped palette, and every brand override derived from it, must keep
    /// a selected row and a primary button readable.
    #[test]
    fn every_accent_keeps_text_readable() {
        for (name, palette, dark) in [
            ("light", LIGHT, false),
            ("dark", DARK, true),
            ("contrast", CONTRAST, true),
        ] {
            let mut palettes = vec![palette, palette.with_accent(palette.accent, dark)];
            palettes.extend(
                BRANDS
                    .iter()
                    .map(|brand| palette.with_accent(brand.accent, dark)),
            );

            for palette in palettes {
                assert!(
                    palette.accent_text.contrast_ratio(palette.accent) >= 4.49,
                    "{name} accent text on the brand fill is below 4.5:1"
                );
                for background in [
                    palette.bg,
                    palette.surface,
                    palette.surface_alt,
                    palette.accent_soft,
                ] {
                    assert!(
                        palette.accent_ink().contrast_ratio(background) >= 4.49,
                        "{name} accent ink is below 4.5:1"
                    );
                }
            }
        }
    }

    /// `Default` has to mean something more than "the first swatch". If the
    /// product accent duplicates a brand, the reset action and that swatch
    /// produce the same screen and the control lies about what was chosen.
    #[test]
    fn the_default_accent_is_not_a_brand_swatch() {
        for (name, palette) in [("light", LIGHT), ("dark", DARK), ("contrast", CONTRAST)] {
            assert!(
                BRANDS.iter().all(|brand| brand.accent != palette.accent),
                "{name} default accent duplicates a brand swatch"
            );
        }
    }

    #[test]
    fn avatar_inks_clear_aa_on_every_tint() {
        for (theme, tints, ink) in [
            ("light", AVATAR_TINTS_LIGHT, AVATAR_INK_LIGHT),
            ("dark", AVATAR_TINTS_DARK, AVATAR_INK_DARK),
        ] {
            for tint in tints {
                assert!(
                    ink.contrast_ratio(tint) >= 4.5,
                    "{theme} avatar ink on {tint:?} is below 4.5:1"
                );
            }
        }
    }

    #[test]
    fn an_avatar_tint_is_stable_and_in_range() {
        for name in ["Amina", "Brian Kato", "Joy", ""] {
            let light = avatar_tint(name, false);
            assert_eq!(light, avatar_tint(name, false), "{name} changed tint");
            assert!(AVATAR_TINTS_LIGHT.contains(&light));
            assert!(AVATAR_TINTS_DARK.contains(&avatar_tint(name, true)));
        }
    }
}

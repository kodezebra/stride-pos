#!/bin/sh
# Guard the rules in zedko-shared/docs/DESIGN_SYSTEM.md.
#
# A screen that needs a new colour, type size or dialog should add a named token
# or go through the shared helper. This check runs in CI so the rule is not
# something a reviewer has to remember on every pull request.
set -eu

cd "$(dirname "$0")/.."
src=apps/desktop/src
status=0

fail() {
    printf 'design-system: %s\n' "$1" >&2
    status=1
}

# Raw colours in a screen are untraceable. Named roles live in theme.rs.
if grep -REn --include='*.rs' 'Color32::from_rgb[(]' "$src"; then
    fail 'raw colour literal in a product screen (use a named value in theme.rs)'
fi

# A size literal is an invisible seventh step in the type scale.
if grep -REn --include='*.rs' 'FontId::(proportional|new)[(][[:space:]]*[0-9]' "$src"; then
    fail 'literal font size in a product screen (use a TYPE step)'
fi

# Every dialog shares one frame. Grep the whole tree except the helper itself.
if grep -REn --include='*.rs' --exclude='widgets.rs' 'Modal::new[(]' "$src"; then
    fail 'dialog built outside the shared modal helper'
fi

# Counts are written in words, never as "(s)" shorthand.
if grep -REn --include='*.rs' '"[^"]*\([s]\)' "$src"; then
    fail 'count shorthand in a UI string (use state::count_label)'
fi

# Retired action labels. Each has one canonical name in actions::labels.
if grep -REn --include='*.rs' '"Need help signing in[?]"|"Save a template…"|"Clear entire cart"' "$src"; then
    fail 'retired action label (use actions::labels)'
fi

# The companion is a CSS port of the same tokens. Its palette lives only in
# theme/tokens.css; a literal elsewhere cannot be traced back to the desktop.
companion=apps/companion/src
if grep -REn --include='*.css' --include='*.svelte' --exclude='tokens.css' \
    '#[0-9a-fA-F]{6}\b|#[0-9a-fA-F]{3}\b|rgba?[(]|hsla?[(]' "$companion"; then
    fail 'raw colour in companion UI (use a token from theme/tokens.css)'
fi
if grep -REn --include='*.css' --include='*.svelte' 'box-shadow|drop-shadow' "$companion"; then
    fail 'shadow in companion UI (design system uses hairline borders)'
fi

if [ "$status" -ne 0 ]; then
    exit 1
fi
printf 'design-system: token rules satisfied\n'

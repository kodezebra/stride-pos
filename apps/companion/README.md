# Zedko Companion

A Tauri 2 + SvelteKit companion till. It keeps selling when the main till is off or the LAN is
down: scan barcodes, build a cart, take cash or record a mobile-money reference, put a sale on a
customer's account, deduct stock, and queue everything for reconciliation.

**Scope:** cashier-only. There is no manager role, no approvals, no product/customer editing,
no refunds and no reports on this device. Limits are set on the main till and delivered in the
catalog snapshot.

## Layout

```
src/                       SvelteKit SPA (one codebase, three breakpoints)
  routes/+page.svelte      Ready screen
  routes/sell/             Camera-first scan + cart sheet
  routes/checkout/         Cash / mobile money / credit
  routes/queue/            Pending sales + sync
  lib/api.ts               Tauri invoke adapter + browser mock
  lib/stores/              Cart and session (Svelte 5 runes)
  lib/theme/tokens.css     Ported desktop tokens
  lib/components/          Status strip, bottom nav, cart sheet
src-tauri/                 Tauri shell + Rust core (SQLite, LAN protocol)
  src/db.rs                Own application_id, migrations, local sales outbox
  src/protocol.rs          Desktop wire shapes (catalog, ping, push)
  src/commands.rs          get_status/get_catalog/get_sales/record_sale/pair/sync_now
  migrations/001_init.sql  Companion schema (catalog cache + sales + lines)
  Cargo.lock               Committed; CI builds --locked
static/fonts/              Desktop font files + OFL licences
```

## Rust core

The Tauri backend owns all persistence and network access. It uses `storage` and `lan-http`
from `zedko-shared` at the same pinned rev as the desktop. Sales are stored locally first with a
UUIDv7 id and origin device, so a dead desktop or OS kill cannot lose them.

`sync_now` pushes only what the till's ingest accepts: single-cash-tender offline sales.
Mobile-money and credit sales are **held** locally with a reason, never silently dropped and
never sent to an endpoint that would reject them. Held sales are shown on the Queue screen for
confirmation on the main till.

## Camera and lifecycle

On mobile Tauri builds the barcode-scanner plugin opens the native camera from the Sell screen;
it decodes EAN-13/8, UPC-A/E and Code 39/93/128 on device. Pairing can scan the till's QR code
the same way. Desktop builds keep the keyboard-wedge path, and the browser mock uses the
**Simulate scan** button. A screen wake lock is held while the Sell screen is open.

The plugin is registered only under `cfg(mobile)`; its capability lives in
`src-tauri/capabilities/mobile.json`. Android init/build is still a manual step:

```sh
bun run tauri android init
bun run tauri android build --apk
```

That release build leaves the APK **unsigned**, and Android refuses to install
an unsigned APK. For a local install, build in debug mode so Gradle signs it
with the debug key:

```sh
bun run tauri android build --apk --debug
```

CI signs the release build with the repository's `APK_*` secrets, verifies the
signature with `apksigner`, and publishes `zedko-companion-<version>.apk`.
The debug build is only for local testing; released builds come from CI.

Verify the core:

```sh
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

The `companion` job in the repository's `ci.yml` runs all four frontend commands and these three
Rust checks on every push to `main`. GitHub only reads workflows from the repository root, so
that YAML is the one file that cannot live in this directory.

## Scanner mode (when paired)

Pair with a till, then open **Scanner** in the bottom nav. Barcodes scanned
there are posted to the till's `/v1/scan` listener with the pairing token and
land in the till's cart; they never enter the companion's own sales. **Sell**
keeps working offline on the cached catalog.

The camera permission is asked for on first use. The plugin's native `scan()`
needs the OS permission granted already, so the app checks it, requests it once,
and offers **Open camera settings** if it was denied. The barcode-scanner plugin
declares `CAMERA` in the Android manifest; the Tauri capability only authorises
the scan/permission commands, it does not grant the OS permission itself.

## Test in a browser first (fastest)

The frontend runs standalone. `isTauri()` is false in a browser, so `lib/api.ts` serves an
in-memory till. It starts empty and unpaired, just like the installed app: tap
**Connect to till** and enter any 10-character code to pair with the mock till,
which then supplies 10 products, 3 customers, 2 staff and spending caps.

```sh
cd apps/companion
bun run dev
# open http://localhost:1420
```

Use the browser's device toolbar (e.g. 390 × 844) to check the phone layout. In browser:

- `Sell` → type `9876543210001` and Enter, or press **Simulate scan**.
- Drag/expand the cart, then **Take payment**.
- `Checkout` → enter a cash tender on the keypad, or switch to mobile money and add a reference.
- `Queue` → the sale is `● Queued`; press **Sync now** → it becomes `✓ Synced`.
- Record a mobile-money or credit sale, then **Sync now** → it becomes `⚠ Held` with the reason.
- `/pair` demonstrates the pairing form (the browser mock accepts any 10-character code).

The camera area is a placeholder in the browser; real barcode decoding arrives with the Tauri
Android build.

```sh
bun run check    # svelte-check
bun run build    # static SPA into build/
```

## Test in Waydroid later

Waydroid needs a real APK — it cannot open the Vite dev server. It is useful for touch layout
and lifecycle checks, but the camera and real-device performance need a phone.

Prerequisites: Android SDK + NDK, JDK 17, `ANDROID_HOME`, `NDK_HOME`, and the four Rust targets:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
bun run tauri android init
bun run tauri android build --apk --debug
waydroid app install <path-to-the-apk-the-build-prints>
```

A release APK from GitHub Actions is signed and can be installed directly. A
local release build is unsigned and cannot be installed.

Until the Tauri commands exist, the APK will show the mock catalog — same screens, real WebView.

## Appearance

The companion starts with the same neutral palette as the till. Pairing also
passes the shop's brand accent to the phone, and buttons, links and selected
rows take that accent. If the accent changes on the till, pair again to pick it
up.

## Parity

See `PARITY.md` for the mapping from Svelte styles to the desktop's `ui-kit` tokens.

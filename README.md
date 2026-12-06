# SupBoost Android

Android port of SupBoost. The shared Rust core lives in `core/`, the Android
shell (JNI service + egui UI) in `android/`, and the Gradle application in
`app/`.

The app is a sideloaded release APK (`com.supreaxd.supbooster`) for
`arm64-v8a` / Android 8.0+ (tested on Android 14). The real Steam worker runs
inside a foreground service, so boosting continues with the screen off.

## Features

Nine tabs mirror the desktop app (the bottom bar auto-collapses to the four
most-used tabs — Panel, Drops, Items, Accounts — plus an **All** button; tap it
to expand the full 3x3 grid and **Hide tabs** to collapse again):

| Tab | What it does |
| --- | --- |
| **Panel** | Live status, stat cards, free-game/discovery actions, earnings, multi-account boost graph, quick filter |
| **Drops** | Per-account drop scanner, account selector, add-all-drops, Queued/Pending filters, recent drops |
| **Items** | Inventory with search/game/sort filters, multi-select, bulk sell (undercut, quick, market, custom offset, highest buy order), smart auto-sell, lock/whitelist context menu, market listings + undercut reprice |
| **Trade** | Consolidate and Balance sub-tabs: main account/trade URL, chunked offers, gifts, friend requests, badge/gem advisor, duplicate catcher, history, CSV export |
| **Accounts** | QR or username/password login, Steam Guard, per-account detail (games, preset, proxy, AFK reply, shared/identity secret), ban check, delete confirmation. The game editor has **Add all games** / **Clear all** shortcuts plus an unsaved-changes indicator |
| **Logs** | Live backend + UI logs, level filters, search, CSV/TXT export, copy, clear |
| **Bot** | Telegram and Discord notifications, per-event toggles, custom card templates, test message |
| **PC** | Connect to a SupBoost desktop running the PC Connection server: probe the certificate, pair once, then mirror status/accounts/settings/logs, run actions and **import the desktop's accounts with their Steam session tokens** (no password needed) |
| **Settings** | Dark/Light/System theme, presets, custom colors, EN/TR/RU, UI scale, inventory/pricing, proxy pool, AFK auto-reply, scheduler, auto-sell rules, automation & sync, data export, diagnostics |

Also included:

- Adaptive launcher icon (vector, monochrome layer for themed icons) and a
  dedicated notification icon.
- **Device notifications:** native Android alerts for card drops (account,
  card and price), login/boost errors and optional status changes. Toggles and
  a test button live in **Settings → Device notifications**. Notification text
  and the channel name follow the in-app EN/TR/RU language. Off-screen drops
  still notify because the foreground service holds the process awake.
- Battery-optimization exemption, partial wake lock, high-performance Wi-Fi
  lock, `specialUse` foreground service and boot autostart.
- Credentials are encrypted at rest with an app-local ChaCha20-Poly1305 key
  (`files/config/secret.key`).
- Fully localized UI (EN/TR/RU), including service status text, remote schema
  labels and enum options, so the English UI no longer shows stray Turkish
  strings.
- SAF import/export for config, logs and CSV reports.
- Optional **Mobile Connection** server: the PC app can mirror and edit every
  setting, list/start/stop accounts, tail logs and import accounts. Off by
  default; see below.

## Mobile Connection (remote control)

The phone can act as the source of truth for the desktop SupBoost app. Enable
**Settings → Mobile Connection → Enable remote control from PC**; the card then
shows the port, LAN/USB/Tailscale addresses, a six-digit pairing code and every
paired PC.

- Transport: TLS 1.2+ over TCP. The phone generates a self-signed certificate
  once and keeps it in `files/config/remote/`; the PC pins its SHA-256
  fingerprint during pairing.
- Pairing: six-digit one-time code (10 min TTL, five wrong attempts lock for
  five minutes). The PC stores a 32-byte token, encrypted with the app-local
  key, in `remote_devices.json`.
- Works over Wi-Fi, USB tethering (`192.168.42.129`), ADB forward
  (`adb forward tcp:8765 tcp:8765`) and Tailscale for internet access. There is
  no Bluetooth transport in v1 because the desktop side has no usable BT path.
- Settings are schema-driven: the phone describes all 90 fields in eight groups,
  so new settings appear on the PC without a PC update. Secret fields
  (`telegram_bot_token`, `discord_webhook_url`, `steam_web_api_key`,
  `auto_send_main_trade_url`) are masked and never sent back.
- Account import is one-way PC → phone (`accounts.add` with merge
  `skip`/`replace`); passwords are write-only and never returned by
  `accounts.list`.
- Destructive actions require `confirm: true`. Each remote action is written to
  the SupBoost audit log.
- Protocol details and the method list: [`docs/remote-protocol.md`](docs/remote-protocol.md).

The reverse direction is also supported since 1.5.8. The desktop app runs a
matching TLS server (**Settings → PC Connection**); open the phone's **PC** tab,
probe the certificate, pair once with the code shown on the PC, and from then on
mirror the desktop's status, accounts, settings and logs and use the same
start/stop/restart, health, inventory, market, trade and free-game actions. It
uses the same protocol, certificate pinning and pairing rules.

**Account transfer (PC → phone, 1.6.0 / desktop 1.5.4):** in the phone's PC tab,
open **Accounts → Import from PC** and confirm. The desktop exports each
account's Steam session token plus Steam Guard secrets and the game list; the
phone imports them and logs in exactly like a QR login, so accounts that were
added to the PC by QR (and have no password) still work. Passwords are never
exported, and the action requires the paired device to hold the `full` scope.
As of **v1.6.1** the phone's own server exposes the same `accounts.transfer`
method, so two phones can transfer accounts to each other (both devices must run
1.6.1 or newer).

**Account transfer (phone → PC, 1.6.2 / desktop 1.5.5):** the PC tab also has
**Export to PC**, which sends this phone's accounts with their Steam session
tokens, Guard secrets and game lists to a paired PC via the new
`accounts.import` method. The PC adopts them and starts boosting without a
password ever being transmitted.

## Architecture

- `core/src/steam.rs` logs in with the stored refresh token
  (`Connection::access`), sends the games-played packet and keeps presence
  alive.
- Server discovery uses `DiscoverOptions::with_web_client` and the shared
  rustls/webpki client. Android has no `rustls-platform-verifier` backend, so
  the default reqwest client must not be used.
- Steam Guard machine tokens are stored in the app data directory instead of
  `FileGuardDataStore::user_cache()` (which panics on Android).
- Config: `files/config/booster_config.json`; credentials are re-encrypted on
  first start with the local key.
- Logs: `files/data/logs/steambooster.log`, mirrored to logcat with the
  `SupBoost` tag.
- `BoosterService` holds the wake/Wi-Fi locks, keeps the notification at
  `N/N boosting` and is restarted after boot by `BootReceiver`.
- The UI is egui/eframe inside a NativeActivity; touch input, soft keyboard
  and wrapped layouts are handled by the Android shell.

## Verified on the physical SM-A245F

- Three real accounts connect through Steam CM over WebSocket/443 and send
  games-played packets (136, 47 and 28 games).
- Steam Community presence reports `in-game` / `In non-Steam game`.
- Inventory tracking returned real counts: `soulfly9997` 56 items (18 cards,
  32 CS2, 6 TF2), `supreaxdrly` 23 items (4 cards, 15 CS2, 4 TF2),
  `supreaxdrly1` 3 items (0 cards, 1 CS2, 2 TF2).
- The notification reports `3/3 boosting`; the service is foreground with the
  `specialUse` type and the wake/Wi-Fi locks are held.
- 40-minute screen-off deep-Doze test (`dumpsys deviceidle force-idle`,
  simulated unplug): the same PID survived, `deep=IDLE` at the 10-minute and
  40-minute checkpoints, and the service stayed foreground with its
  notification. The one-minute tick advanced boosted hours by +0.5 h
  (92.4 h -> 92.9 h) while the screen was off. A dropped Steam CM connection
  reconnected automatically, and playing Deadlock on one account correctly
  auto-paused that account (`2/3 boosting`).
- Earlier 12-minute and 6-minute screen-off runs also passed with no error
  lines.
- Boot autostart was verified: after a reboot `BoosterService` started and
  ticks continued.
- Release build is signed and non-debuggable; updates install with
  `adb install -r` without losing app data.
- Remote server end-to-end test (1.5.7): TLS handshake with the generated
  certificate, pairing with a real code, token reconnect, `status.get`,
  `accounts.list`, `settings.schema` (8 groups / 90 fields), `settings.get` /
  `settings.put` (secret masking and `conflict` on a stale rev), `logs.tail`,
  `accounts.action` stop/start and `system.info` all passed from a PC client.

### Inventory timing

The first inventory check runs 60-89 seconds after login
(`60 + steam_id % 30`) instead of immediately. Steam returns empty inventory
payloads when several accounts hit the endpoint at the same moment right
after login, so the delay and stagger make the first check report real counts.

A context that suddenly reports zero items while `total_inventory_count` is
non-zero (a rate-limited partial payload) is retried once before the result is
cached. Counts use the larger of `assets.len()` and `total_inventory_count`.
A single empty cycle keeps the previous count; only a second consecutive empty
answer is accepted as a real empty inventory. Counts are persisted to
`files/data/inventory_counts.json`.

## Build

Requirements: Rust with the `aarch64-linux-android` target, `cargo-ndk`,
Android SDK 34, NDK 27.2 and JDK 17.

```powershell
$env:ANDROID_HOME = 'C:\Android\Sdk'
$env:ANDROID_NDK_HOME = 'C:\Android\Sdk\ndk\27.2.12479018'
$env:JAVA_HOME = 'C:\Program Files\Microsoft\jdk-17.0.21.102-hotspot'

# Debug
gradle :app:assembleDebug --no-daemon
# Release (signed when keystore.properties exists)
gradle :app:assembleRelease --no-daemon
```

The Gradle tasks call `cargo ndk -t arm64-v8a -o app/src/main/jniLibs build
-p supbooster-android` automatically.

- Debug APK: `app/build/outputs/apk/debug/app-debug.apk`
- Release APK: `app/build/outputs/apk/release/app-release.apk`

### Release signing

Create a keystore outside the repository and a gitignored
`keystore.properties` in the project root:

```properties
storeFile=release/supbooster-release.jks
storePassword=...
keyAlias=supbooster
keyPassword=...
```

Verify with `apksigner verify --print-certs`. Switching from a debug-signed
install to the release key requires one uninstall (and deletes app data, so
export the config first).

### Install and provision a config

```powershell
adb install -r app\build\outputs\apk\release\app-release.apk
adb logcat -s SupBoost:V
```

The app can import a config from the phone storage: open **Settings → Data
export → Import config** and pick an Android-format JSON. The app validates
it, writes `files/config/booster_config.json`, reloads the worker and
re-encrypts plaintext credentials. Never commit a generated config: it
contains account credentials.

### Patched dependency: `egui_glow` shaders

`vendor/egui_glow` is the crates.io `egui_glow` 0.29.1 source with the GLES
shader fix from [emilk/egui#6893](https://github.com/emilk/egui/pull/6893):
`precision mediump float` became a `highp` request when the GPU supports it.
Half-precision glyph UVs distorted text at some font/zoom sizes on Android
(stray strokes on letters, clipped edges, especially at the 0.8x UI scale).
The workspace `Cargo.toml` redirects the crate with `[patch.crates-io]`; drop
the directory once eframe is upgraded past that fix. Details in
`vendor/egui_glow/PATCH.md`.

## Known limitations

- Market actions (list/cancel/bulk sell) and trade offers need a logged-in
  Steam web session and, for mobile confirmation, an `identity_secret`. QR
  login provides the session; without `identity_secret` the UI warns that
  mobile confirmation is required.
- The Telegram module is compiled and wired into the service but idle until
  `telegram_enabled` is set. Only one process may poll a bot token at a time.
- Credentials use an app-local key, not the Android Keystore yet.
- macOS port is not started (requires Mac hardware).

## Proof of concept

The initial eframe/egui proof of concept is still useful for diagnostics. On
the physical SM-A245F it verified NativeActivity rendering, touch input and
the soft keyboard, HTTPS through reqwest + rustls with bundled webpki roots,
and an anonymous Steam CM WebSocket session. Direct TCP to port 27017 is
blocked on the test network; the app uses WebSocket/443, the same transport as
Steam itself.

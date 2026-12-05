# SupBoost Android

Android port of SupBoost. The shared Rust core lives in `core/`, the Android
shell in `android/`, and the Gradle application in `app/`.

## Current status

The app is a sideloaded debug APK (`com.supreaxd.supbooster`) for
`arm64-v8a` / Android 14. The real Steam worker from `supbooster-linux` runs
inside a foreground service:

- `core/src/steam.rs` logs in with the stored refresh token
  (`Connection::access`), sends the games-played packet and keeps presence
  alive.
- Server discovery uses `DiscoverOptions::with_web_client` and the shared
  rustls/webpki client. Android has no `rustls-platform-verifier` backend, so
  the default reqwest client must not be used.
- Steam Guard machine tokens are stored in the app data directory instead of
  `FileGuardDataStore::user_cache()` (which panics on Android).
- The config is loaded from the app-private `filesDir`:
  `files/config/booster_config.json`. Credentials are re-encrypted on first
  start with a local ChaCha20-Poly1305 key (`files/config/secret.key`, `0600`).
- Logs are written to `files/data/logs/steambooster.log` and mirrored to
  logcat with the `SupBoost` tag.
- `BoosterService` holds a partial wake lock and a high-performance Wi-Fi
  lock, requests battery-optimization exemption and is restarted after boot
  by `BootReceiver`.
- The notification shows live status such as `3/3 boosting` and has a
  `Durdur` action.

Ported Linux modules now include `data`, `i18n`, `crypto`, `paths`, `logger`,
`debug_log`, `http_client`, `steam`, `inventory`, `trade_rules`,
`free_games`, `discord`, `qr_auth`, `account_health`, `notifications` and
`telegram`. Inventory tracking, card-drop detection and the sequential
market-price fetch (with 429 backoff) are active; `inventory_tracking` is
enabled in the imported config.

### Verified on the physical SM-A245F

- Three real accounts connect through Steam CM over WebSocket/443 and send
  games-played packets (136, 47 and 28 games).
- Steam Community presence reports `in-game` / `In non-Steam game` for the
  boosted accounts.
- Inventory tracking returned real counts on the first delayed check:
  `soulfly9997` 56 items (18 cards, 32 CS2, 6 TF2), `supreaxdrly` 23 items
  (4 cards, 15 CS2, 4 TF2), `supreaxdrly1` 3 items (0 cards, 1 CS2, 2 TF2).
- The notification reports `3/3 boosting`; the service is foreground with the
  `specialUse` type and the wake/Wi-Fi locks are held.
- Screen-off/Doze survived 12 minutes and then a 6-minute regression run on
  the final build: `mWakefulness=Dozing`, `mState=INACTIVE`, the process
  stayed alive, the notification stayed at `3/3 boosting` and no
  reconnect/error lines appeared.
- Boot autostart was verified: after a reboot `BoosterService` started and
  ticks continued.

### Inventory timing

The first inventory check runs 60-89 seconds after login
(`60 + steam_id % 30`) instead of immediately. Steam returns empty inventory
payloads when several accounts hit the endpoint at the same moment right
after login, so the delay and stagger make the first check report real
counts.

A context that suddenly reports zero items while `total_inventory_count` is
non-zero (a rate-limited partial payload) is retried once before the result
is cached. Counts use the larger of `assets.len()` and
`total_inventory_count`, so a partial page cannot shrink a total. A single
empty cycle keeps the previous count; only a second consecutive empty answer
is accepted as a real empty inventory. Counts are persisted to
`files/data/inventory_counts.json` and loaded on startup, so the dashboard
shows the last known totals immediately after a restart and the retry guard
always has a baseline.

## Dashboard

The NativeActivity UI is a compressed version of the desktop app. A fixed top
bar shows the live status plus Start/Stop/Restart/Import, and a bottom bar
switches between five tabs: Panel, Drops, Items, Trade and Settings. Every row
uses wrapped layout, cards collapse by tapping their header, and long section
titles flow onto a second line instead of clipping. The Panel shows the status
card, wrapped summary chips and per-account cards; Drops and Items show the
cached scanner/inventory data; Trade exposes the inventory tracking and
auto-send settings (auto-send stays disabled, see below).

Settings keeps the desktop theme editor: Dark/Light/System/HyperGlass,
Nord/Dracula/Solarized/Default presets, custom surface/text/accent colors,
EN/TR/RU language, compact mode and a 75-160% UI scale. Light mode darkens the
accent and status colors so labels stay readable on white cards. Changes are
debounced and persisted through the service. Status and action-log text follow
the selected language.

## Known limitations

- Auto-send/trade offers are disabled in the Android config
  (`auto_send_all_items_to_main=false`). Creating a trade offer needs a
  logged-in Steam web session and, for mobile confirmation, an
  `identity_secret`. The imported refresh tokens do not provide that session,
  so the attempt failed with "Steam web session is not logged in". Re-enable
  it after QR login / identity-secret import and confirmation support.
- The Telegram module is compiled and wired into the service, but
  `telegram_enabled=false` in the config. When enabling it, only one process
  may poll a bot token at a time (do not run the Windows/Linux app with the
  same token simultaneously).
- QR login, per-account editing and trade management screens are not built
  yet. The five tabs cover status, drops, inventory, trade settings and the
  theme/settings editor.
- The notification bridge writes to the app log; card/drop alerts are not
  shown as separate Android notifications yet.
- Credentials are encrypted with an app-local key, not the Android Keystore
  yet. SAF import is available; SAF export/backup and CI are next. Release
  signing is wired through an optional `keystore.properties`, but no keystore
  has been generated yet, so `assembleRelease` currently falls back to debug
  signing.

## Build (production APK)

```powershell
$env:ANDROID_HOME = 'C:\Android\Sdk'
$env:ANDROID_NDK_HOME = 'C:\Android\Sdk\ndk\27.2.12479018'
$env:JAVA_HOME = 'C:\Program Files\Microsoft\jdk-17.0.21.102-hotspot'

& 'C:\Users\Acar\.gradle\wrapper\dists\gradle-8.6-bin\afr5mpiioh2wthjmwnkmdsd5w\gradle-8.6\bin\gradle.bat' `
  :app:assembleDebug --no-daemon
```

The APK is written to `app/build/outputs/apk/debug/app-debug.apk`.
Version is `1.5.2` (`versionCode` 10502). It adds the account detail page,
Steam library/store search, the full inventory view and editable presence tags
on top of the desktop 1.5.1 parity release.

### Release build and signing

Generate a keystore once (keep it outside the repository) and create a
gitignored `keystore.properties` in the project root:

```properties
storeFile=release/supbooster-release.jks
storePassword=...
keyAlias=supbooster
keyPassword=...
```

Then run `:app:assembleRelease`. The output is
`app/build/outputs/apk/release/app-release.apk`. Verify it with
`apksigner verify --print-certs`. Switching from the debug-signed install to
the release key requires one uninstall (`adb uninstall
com.supreaxd.supbooster`), which also deletes the app-private config, so
export it first.

### Install and provision a config

```powershell
adb install -r app\build\outputs\apk\debug\app-debug.apk
adb push android_booster_config.json /data/local/tmp/
adb shell run-as com.supreaxd.supbooster mkdir -p files/config
adb shell run-as com.supreaxd.supbooster cp /data/local/tmp/android_booster_config.json files/config/booster_config.json
adb shell rm -f /data/local/tmp/android_booster_config.json
adb shell am force-stop com.supreaxd.supbooster
adb shell am start -n com.supreaxd.supbooster/.MainActivity
adb logcat -s SupBoost:V
```

The first service start re-encrypts plaintext credentials with the Android
key, removes the temporary `.bak` copy and sets the config file to `0600`.
Never commit a generated config: it contains account credentials.

### In-app import

Copy `android_booster_config.json` to the phone's Downloads folder, open the
app and tap `Yapılandırma içe aktar`, then pick the file. The app validates
the JSON, writes it to `files/config/booster_config.json`, reloads the worker
and re-encrypts plaintext credentials with the local key. The file must be an
Android-format config; a Windows DPAPI config has to be decrypted first.

## Verified proof of concept

The initial eframe/egui proof of concept is still useful for diagnostics. On
the physical SM-A245F it verified:

- NativeActivity rendering, touch input and the Android soft keyboard.
- HTTPS through reqwest + rustls with bundled webpki roots
  (`200 OK` from `api.steampowered.com`).
- `steam-vent` server discovery and an anonymous Steam CM WebSocket session
  (100 servers, first `cmp2-vie1.steamserver.net:443`, `cell=124`).
- Direct TCP to Steam CM port 27017 is blocked on the test network; the app
  uses WebSocket/443, the same transport as Steam itself.

The POC APK can still be built with `cargo apk build -p supbooster-android`
and lands in `target/debug/apk/supbooster-poc.apk`. It is a single activity
and cannot carry the foreground service or boot receiver; use the Gradle app
for the real build.

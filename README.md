# SupBoost Android

Android port of SupBoost. The shared Rust core lives in `core/`, the Android
shell in `android/`, and the Gradle application in `app/`.

## Current status

The app is a sideloaded debug APK (`com.supreaxd.supbooster`) for
`arm64-v8a` / Android 14. The real Steam worker from `supbooster-linux` now
runs inside a foreground service:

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

Verified on the physical SM-A245F (Android 14, arm64-v8a):

- Three real accounts connected through Steam CM over WebSocket/443 and sent
  games-played packets (136, 47 and 28 games).
- Steam Community presence reported `in-game` / `In non-Steam game` for the
  boosted accounts.
- The notification reported `3/3 boosting`; the service was foreground with
  the `specialUse` type and the wake/Wi-Fi locks were held.
- Screen-off/Doze: see the next section.

## Screen-off test

Run with the screen off and the battery reported as unplugged. The expected
result is that the process, wake lock, notification and Steam connections all
survive at least 12 minutes in Doze.

## Not ported yet

The following Linux modules are compile-time stubs in `core/` for this
milestone:

- `inventory.rs`: inventory tracking, card-drop detection, market prices,
  auto-sell and trade offers.
- `telegram.rs`: bot commands and notifications.
- QR login, account-health checks and the desktop notification module.

The worker therefore boosts hours but does not fetch or sell card prices yet.
When porting `inventory.rs`, keep the Linux sequential/tempered price fetching
and 429 handling; do not replace it with a naive parallel loop.

## Build (production APK)

```powershell
$env:ANDROID_HOME = 'C:\Android\Sdk'
$env:ANDROID_NDK_HOME = 'C:\Android\Sdk\ndk\27.2.12479018'
$env:JAVA_HOME = 'C:\Program Files\Microsoft\jdk-17.0.21.102-hotspot'

& 'C:\Users\Acar\.gradle\wrapper\dists\gradle-8.6-bin\afr5mpiioh2wthjmwnkmdsd5w\gradle-8.6\bin\gradle.bat' `
  :app:assembleDebug --no-daemon
```

The APK is written to `app/build/outputs/apk/debug/app-debug.apk`.

### Install and provision a config

```powershell
adb install -r app\build\outputs\apk\debug\app-debug.apk
adb push android_booster_config.json /data/local/tmp/
adb shell run-as com.supreaxd.supbooster mkdir -p files/config
adb shell run-as com.supreaxd.supbooster cp /data/local/tmp/android_booster_config.json files/config/booster_config.json
adb shell am force-stop com.supreaxd.supbooster
adb shell am start -n com.supreaxd.supbooster/.MainActivity
adb logcat -s SupBoost:V
```

The first service start re-encrypts plaintext credentials with the Android
key. Never commit a generated config: it contains account credentials.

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

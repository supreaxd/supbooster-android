# SupBoost Android

Android platform project for SupBoost. The shared Rust core lives in
`core/`; the Android shell lives in `android/`.

## Verified proof of concept (SM-A245F, Android 14, arm64-v8a)

The current build is a native eframe/egui proof of concept. On the physical
Samsung Galaxy A24 it has been verified that:

- The app launches and renders through `android.app.NativeActivity`.
- Touch input works.
- The Android soft keyboard opens for an egui text field and typed text is
  delivered to Rust (`onRequestShow` → `onShown` in logcat).
- HTTPS through reqwest + rustls with bundled webpki roots returns a real
  `200 OK` from `api.steampowered.com`.
- `steam-vent` server discovery and an anonymous Steam CM WebSocket session
  succeed: 100 servers returned, first `cmp2-vie1.steamserver.net:443`,
  `cell=124`, non-zero session id.
- Direct TCP to Steam CM port 27017 is blocked on the test network; the app
  uses the same WebSocket/443 transport as Steam itself.

The default reqwest TLS backend (`rustls-platform-verifier`) requires an
Android Kotlin/Maven component and panics without JNI initialization. The core
therefore builds a `rustls::ClientConfig` with `webpki-roots` and passes it to
reqwest, matching `steam-vent`'s WebSocket transport.

## Build (proof of concept)

```powershell
$env:ANDROID_HOME = 'C:\Android\Sdk'
$env:ANDROID_NDK_HOME = 'C:\Android\Sdk\ndk\27.2.12479018'
cargo apk build -p supbooster-android
```

The APK is written to `target/debug/apk/supbooster-poc.apk`.

```powershell
adb install -r target\debug\apk\supbooster-poc.apk
adb shell am start -n com.supreaxd.supbooster.poc/android.app.NativeActivity
adb logcat -s RustStdoutStderr
```

## Production architecture

`cargo-apk` can only package a single activity, so it cannot carry the
foreground service, boot receiver, or notification actions required for
screen-off boosting. The production shell moves to Gradle + `cargo-ndk`:

- `MainActivity` extends `NativeActivity` and hosts the egui surface.
- `BoosterService` is a foreground service with a partial wake lock and a
  high-performance Wi-Fi lock. It owns the long-running Rust worker.
- A boot receiver restarts the service after reboot.
- Battery-optimization exemption is requested on first launch; Samsung's
  "Unrestricted" battery mode is documented as an additional step.
- The Rust worker is independent of the egui event loop so the UI can be
  backgrounded or destroyed while boosting continues.

The next milestone is to validate a screen-off service ticker on the device
before porting the full Steam worker from `supbooster-linux`.

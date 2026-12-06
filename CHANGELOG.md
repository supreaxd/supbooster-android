# Changelog

## v1.6.3 (2026-12-06)
### Dock animation, hour persistence and spacing
- **Soft dock animation:** opening and closing the floating dock now animates
  the height and fades the two layouts over 0.3 s, so the compact row unfolds
  into the 3x3 grid instead of snapping. The collapsed row fades out quickly to
  avoid a double image; taps are ignored for the outgoing layout.
- **Boost hours survive exiting the app:** `hours_boosted` and each game's
  `boosted_hours` are also flushed from `MainActivity.onPause`, and the periodic
  save interval is now 2 minutes. Force-stopping the process after leaving the
  app keeps the exact per-account totals instead of resetting them.
- **Top bar spacing:** the status bar inset gained 6 dp, so the clock and
  battery icons no longer touch the SupBoost header on devices with taller
  status bars.

## v1.6.2 (2026-12-06)
### UI, reliability and PC export
- **Cold start fixed:** the status bar height is pushed from `MainActivity`
  during `onCreate` instead of calling into Java while `App::new` builds the
  first frame. Launch no longer times out on a black screen (~200 ms measured).
- **Floating dock:** rounded card hovering above the content, 48 dp touch
  targets, 3x3 expanded grid that does not squeeze labels, and a **Hide tabs**
  action to collapse it.
- **Status bar:** the top bar reserves the system inset, so the clock and
  battery icons stay visible and never overlap the header.
- **Persistent hours:** `hours_boosted` and per-game `boosted_hours` are saved
  every 5 minutes and when the service stops. Sub-hour totals render as
  `N min`, so active accounts no longer show `0 hours` after a restart.
- **Localized notifications:** channel name, title, starting text and the
  Stop/Durdur/Стоп action follow EN/TR/RU. `nativeStart` runs off the service
  main thread so the foreground notification appears immediately.
- **Drop scan and values:** the badges request now sends the account's
  `steamLoginSecure` session, and the parser matches the full `badge_title`
  class and collapses `&nbsp;`/tabs. Drop rows show an estimated USD value and
  the section header shows the total.
- **Export to PC:** new button beside **Import from PC** sends this phone's
  accounts (session tokens, Guard secrets, games) via `accounts.import`.
  Passwords are never sent; a PC running 1.5.5+ is required.

## v1.6.1 (2026-12-06)
### Phone ⇄ phone account transfer
- **`accounts.transfer` on the phone server:** a paired device can now pull
  this phone's accounts with their Steam **session tokens** and Guard secrets,
  exactly like the desktop export. Passwords are never exported.
- Fixes **"Unknown method 'accounts.transfer'"** when importing from another
  phone that runs an older build; both devices need 1.6.1.
- The method requires the `full` scope and every transfer is written to the
  device audit log.

## v1.6.0 (2026-12-05)
### Device notifications
- **Native card-drop alerts:** a real Android notification is posted for every
  new drop with the account, game, card name and market price, even with the
  screen off or the app in the background.
- **Error alerts:** fatal login/boost errors post a notification with the
  account name and a friendly reason.
- **Optional status alerts:** "boosting active" style notifications behind an
  opt-in toggle (off by default because it is chatty).
- **Settings → Device notifications:** three toggles and a **Send test
  notification** button. The remote settings schema exposes the new fields to
  the desktop app under *Notifications*.
- Notifications use a dedicated `supboost_events` channel
  (`IMPORTANCE_DEFAULT`, vibration) with a deep link back to the app; the
  existing low-importance foreground-service notification is unchanged.
- **Language-aware:** notification titles, bodies and the channel name follow
  the in-app English/Turkish/Russian language, including localized login errors.

### Account transfer (PC → phone)
- **Import from PC** in the **PC → Accounts** section copies the desktop's
  accounts with their Steam **session tokens** and Guard secrets, so accounts
  that were added to the PC by QR code (no password) log in on the phone
  immediately.
- Passwords are never exported. Existing accounts are updated in place; the
  PC's game list is copied when the phone account has none. Requires the
  `full` remote scope and an explicit confirmation.

### Internals
- Core notification bridge (`core::notifications`) with a platform sink; the
  Android JNI bridge pins the `BoosterService` class so worker threads can post
  notifications without the UI.
- Card-drop event wiring moved from the log-only toast to the new bridge.

---

## v1.5.9 (2026-12-05)
### UI
- **Compact bottom navigation:** defaults to Panel, Drops, Items and Accounts
  plus an **All** button; expands to a 3×3 grid and collapses again with
  **Hide tabs**. The chosen state is kept for the session.
- **Bulk game editing:** **Add all games** and **Clear all** in the account game
  editor, with an unsaved-changes indicator.
- **PC tab layout:** fits narrow screens; stale PC tokens are cleared after an
  auth failure so pairing can be retried cleanly.
- Vector icons throughout; glyphs missing from the bundled font were replaced
  with ASCII/vector equivalents.

### Fixes
- Service status text, remote schema labels/groups and enum options now follow
  the selected language (EN/TR/RU); no more Turkish strings in the English UI.

---

## v1.5.8 (2026-12-05)
- Added the **PC** tab: a TLS client for the desktop PC Connection server with
  certificate probe/pinning, six-digit pairing, status, accounts, settings,
  logs, actions, Steam Guard and trade-URL polling.
- 3×3 bottom navigation with the new PC tab.
- Clears a stale PC token on auth failure and tightens the PC tab layout.

## v1.5.7
- Remote-control server polish, pairing/trust fixes and schema localization.

## v1.5.6
- Mobile Connection: 90-field schema-driven settings, account import, log
  tailing, TLS 1.2+ with SHA-256 certificate pinning.

## v1.5.5
- Foreground service keeps boosting and the remote connection alive with the
  screen off; battery-optimization exemption and wake lock.

## v1.5.4
- First public Android release: multi-account boosting, drops, inventory,
  trade, accounts, logs, bot notifications and settings.

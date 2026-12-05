# Changelog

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

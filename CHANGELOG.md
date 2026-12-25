# Changelog

Notable changes to the m-dash desktop app. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.7.0-rc.4] - 2026-12-25

Fourth release candidate for 0.7.0.

### Fixed
- The dashboard window no longer freezes ("Not responding") while a refresh is
  saving results. Window requests now run off the window's own thread.

### Added
- m-dash notes slow startup steps and long refresh waits in `timing.log` in its
  data folder (step names and durations only), so a slow launch can be traced.

## [0.7.0-rc.3] - 2026-12-08

Third release candidate for 0.7.0.

### Fixed
- Updated serde_json to 1.0.157, which patches two RustSec advisories
  (RUSTSEC-2026-0649 and RUSTSEC-2026-0650) that failed the dependency check.

## [0.7.0-rc.2] - 2026-12-05

Second release candidate for 0.7.0.

### Added
- Claude per-model weekly limits (such as the weekly Fable limit that Claude's
  `/usage` shows) now appear beside the 5-hour and 7-day allowances.

### Changed
- Remaining and used allowance percentages are whole numbers for every
  provider on the dashboard, the compact strip and the tray tooltip. Antigravity
  showed two decimals and the tray one.

### Fixed
- When Claude Code's sign-in ends (Claude now ends a subscription sign-in after
  about 30 days), the Claude card says it is signed out and to run
  `claude auth login`, instead of a vague error beside old figures.
- **Refresh** now retries Claude straight away after a failed read, so a fresh
  reading appears as soon as you sign in again rather than up to 15 minutes later.

## [0.7.0-rc.1] - 2026-12-01

First release candidate for 0.7.0. 0.6.0 was never published, so 0.7.0 also
ships everything listed under 0.6.0-rc.1 and 0.6.0-rc.2 below.

### Added
- An **expiring-credit pacing planner**, configurable **alert thresholds**, and
  7- and 30-day **model and project breakdowns** on the Usage log.
- Antigravity local session logs are read incrementally, with Gemini model and
  project breakdowns. Antigravity rows stay off usage channels and the phone.

### Changed
- Cloud sessions: the forwarder installed by the setup script keeps only the
  accounting fields of each model request before anything leaves the cloud VM.
  Earlier forwarders sent the whole telemetry payload and left the filtering to
  the relay. **Copy the setup script from Settings again** and replace the one
  in your Claude cloud environment.
- When a different account signs in, local session log lines that were not yet
  read are skipped rather than credited to the new account, because they could
  belong to either one.
- Grok and OpenRouter prepaid balances no longer suggest a daily spend to use
  them up by the end of the usage period, since prepaid credit doesn't expire
  then.
- Hashes of pruned request keys now expire after 120 days, so the database
  stays bounded. After that, a day accepts no further late requests.
- The Usage log updates once each refresh finishes and keeps its rows on screen
  instead of blanking while Claude Code is active.
- Hardening across collectors, the relay, SQLite durability, accessibility and
  the macOS release scripts. The Mac build now staples the app, with retries,
  before building the DMG around it.

### Fixed
- With Antigravity and local session logs both on, a refresh launched `agy` up
  to four times. It now confirms the account once.
- On Windows, a hidden `agy` process could be left running when Antigravity
  didn't report its quota.
- Usage shared by other computers is refused if its time is more than a day
  ahead or its amounts are implausibly large. At most 32 announced computers
  are kept, and computers silent for 30 days are forgotten.
- Copy CSV prefixes cells that a spreadsheet would read as formulas.
- Automatic Claude pings are sent only when the signed-in CLI account is the
  one that consented.
- Patched the RustSec advisories that failed the dependency check.

## [0.6.0-rc.2] - 2026-11-24

Second release candidate for 0.6.0: adds Antigravity quota and local transcript
tracking alongside the "While you were away" period review.

### Added
- **Antigravity** provider support: reads live quota windows (Gemini 5-hour/weekly and 3rd-party 5-hour/weekly) and optional AI credit balances via a session-only `agy --settings` statusLine capture without editing user configuration or sending prompts, and scans local Antigravity CLI, desktop app, and IDE `transcript.jsonl` logs for per-request token burn, Usage log, Allowance vs tokens, and compact strip display.
- **While you were away** reviews a chosen period for connected Codex, Claude, and Antigravity accounts, showing observed allowance increases, estimated contributions from recorded sources, and unexplained movement.

## [0.6.0-rc.1] - 2026-11-08

First release candidate for 0.6.0, which turns m-dash from a per-computer
monitor into an account ledger: how much allowance your tokens use, where they
ran, and how far to trust the estimate.

### Added
- A step-by-step guide, [Cloud sessions and other computers](docs/CLOUD_USAGE.md),
  for deploying your own relay, creating and joining a usage channel, and
  setting up a Claude cloud environment, with checks and how to undo it.
- Allowance vs tokens has a **7 / 28 / 90 days** range. The choice is remembered.
- **Plan changes and notes** on Allowance vs tokens. m-dash records when an
  account's plan changes (and recovers the last 30 days of Codex plan history),
  and you can add plan changes it can't see, such as moving between price tiers
  that report the same plan name, or plain notes. Each plan period gets its own
  baseline rate, and a rate shift near a plan change or note says so instead of
  showing a warning. Notes appear as marks on the daily chart.
- Each learned rate on Allowance vs tokens says how far to trust it (good, fair
  or rough estimate, from the days it rests on and how much the efficient days
  vary). Codex and Claude allowance bars on the Overview also say what the
  allowance left is worth at that rate, such as "≈ 4.5M weighted tokens (about
  $56 of API-priced usage) left at your learned rate".
- A **Usage log** tab lists every request m-dash recorded for an account, newest
  first, 100 to a page, filtered by range or day, where it ran, model and
  purpose, with allowance steps (▲ 41% → 42%) shown between the requests. Click a
  day on the Allowance vs tokens chart or a row of Observed usage to open the
  matching requests. **Copy CSV** copies the filtered rows (up to 20,000).
- **Computers and coverage** on Allowance vs tokens lists this computer and the
  others on your usage channel by name, with when each last reported usage and
  whether its local session logs and Claude feed are on, plus when a Claude
  cloud session last reported and what m-dash can't see. Name this computer
  there; it tells the others once a day. Observed usage shows that name, such as
  "Studio Mac · Terminal", instead of "Other computer". No relay update needed;
  computers on older m-dash versions stay "Other computer".

### Changed
- Allowance vs tokens now says "explained by observed usage" and names where
  that usage came from (this computer, your other computers, cloud sessions),
  since usage shared over the usage channel already counted. Before, it said
  "tokens on this computer" even when it wasn't only this computer.
- Allowance vs tokens weighs Claude usage by each model's API price, so an Opus
  token counts more than a Sonnet or Haiku token. Before, every Claude model
  counted the same, which made days heavy in subagents or Haiku look like
  unexplained burn. Codex models are still counted alike.
- Relays no longer have to be on Cloudflare `workers.dev`. m-dash accepts any
  public HTTPS relay address (still no path, port, IP address or localhost), and
  the guide lists the relay's contract for hosting it elsewhere. A relay is never
  needed for normal use.
- Usage shared by your other computers is labeled **Other computer** in the
  **Where** column of Observed usage, such as "Other computer · Terminal", and
  is always listed, like cloud sessions. Before, it was merged into this
  computer's rows.

### Fixed
- The **API price** column on Allowance vs tokens shows "—" for usage whose
  source reports no price, such as terminal sessions read from session logs,
  and marks partly priced rows with "+". Before, those rows showed $0.00, which
  read as free.

## [0.5.4-rc.2] - 2026-11-08

### Fixed
- Claude Code cloud sessions now actually report their usage. Cloud environments
  drop variables named `OTEL_…`, so the four variables that **Cloud sessions and
  other computers** used to give were never seen by cloud sessions. Settings now
  gives a **setup script** to paste into the cloud environment instead; it writes
  the same settings into Claude Code's own settings before each session starts.
  The relay host still has to be in the environment's allowed domains.
- The **Observed usage** table on Allowance vs tokens always lists cloud-session
  rows. Before, it showed only the 12 largest groups, so cloud usage that had
  arrived could be hidden behind 28 days of local usage.

## [0.5.4-rc.1] - 2026-11-07

Release candidate for 0.5.4. Version 0.5.3 was prepared but never published, so
its changes are included here.

### Added
- A new **Allowance vs tokens** page compares how far each Codex and Claude
  allowance moved with the tokens seen on this computer over the last 28 days.
  It learns the account's own points-per-token rate from its most efficient
  days, shows the rest as unattributed usage (cloud sessions, chat and mobile
  apps, background agents, other computers), dates any sustained rate shift,
  and breaks observed usage down by where it ran, its purpose and its model.
  For Codex it also compares account-wide daily tokens with this computer's.
  Copy the daily figures as CSV.
- Optional **Local session logs** setting (off by default) reads the session
  logs Codex and Claude Code already keep on this computer, keeping only
  per-request accounting fields.
- The Claude local feed now keeps each request's model, token types, API-priced
  cost, purpose (main, subagent, compaction), effort, speed and whether it ran
  in a cloud session, and records requests refused for a reached limit.
  Allowance readings are kept for 400 days.
- Optional **Cloud sessions and other computers** setting shares per-request
  token counts between your own computers and receives usage from Claude Code
  cloud sessions through your own relay, so the Allowance vs tokens page can
  attribute usage this computer never sees. Requires a relay update.
- Each Codex and Claude allowance bar shows how long the allowance lasts at this
  window's average pace, such as "About 3 hours left at this pace", or "Lasts to
  reset at this pace". It uses the same pace as the amber and red alerts, so the
  two always agree, and appears once a tenth of the window has passed. After an
  idle stretch it lags behind; the ⚡ surge alert still covers a sudden burst.

### Changed
- The Allowance vs tokens rate-shift note now says how many days of data it rests
  on and that a plan change, a provider change or more usage elsewhere can cause
  it, instead of presenting the shift as a provider rate change.

### Fixed
- Claude allowance readings keep working with the newer usage format saved by
  recent Claude Code versions, which can leave a window's percentage empty or
  list per-model limits.
- The Claude local feed also recovers when an earlier version already started
  after its data folder was deleted. That start saved a new key while Claude kept
  sending token history with the old one, so the Daily history stayed empty and
  turning the feed off failed. 0.5.2 only reclaimed the feed when the folder was
  still missing; m-dash now reclaims its own entries whenever Claude holds an
  older key of the same shape, and issues a new one.
- Results of Settings actions, including errors, now appear beside the button
  that produced them. Before, they appeared at the top of the page, so an error
  from **Disable local feed** could be out of view and the click looked ignored.
- **Settings saved** and other Settings messages clear when you leave Settings,
  instead of staying on every page.
- The ! and ⚡ marks beside large Codex allowance values are readable again.
  They had picked up the muted color of the "% left" text.

## [0.5.2] - 2026-10-27

### Fixed
- The Claude local feed recovers after its data folder is deleted, for example by
  the Windows uninstaller's **Delete the application data** option. Before, Claude
  kept sending token history with the old key, so m-dash showed the feed as on but
  recorded nothing, and turning it off failed. m-dash now reclaims its own entries
  in Claude's settings at startup and issues a new key.

### Changed
- The user guide's Windows upgrade steps now say to choose **Do not uninstall**,
  and warn that **Delete the application data** permanently removes settings and
  history.

## [0.5.1] - 2026-10-26

### Added
- Allowance bars now warn about pace, not only what is left. A bar turns amber
  when the window's average pace would use it up before the reset, and red when
  it would run out well before it. Under 20% and under 5% left still turn amber
  and red.
- A ⚡ marker on an otherwise healthy bar when recent use runs at least twice the
  window's average and would empty it before the reset.
- Every amber, red and ⚡ bar also shows a symbol (?, ! or ⚡) and says why in
  words, so the warnings don't depend on telling colors apart. The dashboard's
  Codex bars now use the same colors as the strip and tray.

### Security
- Patched GLib's iterator soundness issue (RUSTSEC-2024-0429) in the Linux build.

## [0.5.0] - 2026-10-22

First public release. Targets Windows x64 and Apple Silicon macOS.

### Added
- Choose Codex, Claude, Grok and OpenRouter independently, retaining history when
  disabling a provider.
- See reported allowances, resets, credits and numeric usage history, with explicit
  stale/unavailable states and conditional capacity estimates.
- Monitor up to four allowance windows in the compact strip and tray/menu bar.
- Store OpenRouter credentials in Windows Credential Manager, macOS Keychain or the
  Linux Secret Service.
- Optionally collect local Claude token history through Claude Code's statusline
  and telemetry exporter.
- Optional Claude ping, off by default, which requires separate consent for its
  model request and account usage.
- CND Hybrid identity, display font and monogram in the dashboard and strip.

### Changed
- Long-running installs stay small: raw allowance readings and idle Claude
  sessions are removed after 30 days, and Claude request identifiers older than
  35 days are folded into daily totals.

### Notes
- Windows installers are not Authenticode-signed. Releases include SHA-256
  checksums and GitHub build attestations instead.
- No automatic updater or login startup. Quit from the tray/menu bar before
  installing a newer version; keep the data directory to retain history.
- Android, encrypted mobile sync and the relay are experimental and are not part
  of this release.

[Unreleased]: https://github.com/chuck-quypto/m-dash/compare/v0.7.0-rc.4...HEAD
[0.7.0-rc.4]: https://github.com/chuck-quypto/m-dash/compare/v0.7.0-rc.3...v0.7.0-rc.4
[0.7.0-rc.3]: https://github.com/chuck-quypto/m-dash/compare/v0.7.0-rc.2...v0.7.0-rc.3
[0.7.0-rc.2]: https://github.com/chuck-quypto/m-dash/compare/v0.5.2...v0.7.0-rc.2
[0.7.0-rc.1]: https://github.com/chuck-quypto/m-dash/compare/v0.5.2...v0.7.0-rc.1
[0.6.0-rc.2]: https://github.com/chuck-quypto/m-dash/compare/v0.6.0-rc.1...v0.6.0-rc.2
[0.6.0-rc.1]: https://github.com/chuck-quypto/m-dash/compare/v0.5.4-rc.2...v0.6.0-rc.1
[0.5.4-rc.2]: https://github.com/chuck-quypto/m-dash/compare/v0.5.4-rc.1...v0.5.4-rc.2
[0.5.4-rc.1]: https://github.com/chuck-quypto/m-dash/compare/v0.5.2...v0.5.4-rc.1
[0.5.2]: https://github.com/chuck-quypto/m-dash/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/chuck-quypto/m-dash/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/chuck-quypto/m-dash/releases/tag/v0.5.0

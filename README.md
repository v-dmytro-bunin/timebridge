<p align="center"><img src="docs/screenshots/icon.png" width="128" alt="Timebridge icon"></p>

# Timebridge

A native app built with [Rune](https://github.com/anomalyco/rune) that copies your Odoo hours into
MediaOcean (Aura Time). You pick how many of each day's hours were "other" time (meetings and
similar); those go to one MediaOcean work code (by default `HJ`, APP DEV-OTHER), and the rest go
to another (`HE`, APP DEV-CODING), on the timesheet rows you choose.

![A month of weeks: Odoo hours, meetings, Other and Coding per day, and what MediaOcean has now](docs/screenshots/weeks.png)

## Screenshots

| Sign in to both systems | Meetings from your Outlook calendar |
| --- | --- |
| ![Two-step sign-in screen](docs/screenshots/sign-in.png) | ![Meetings settings and the Meetings row in each week](docs/screenshots/meetings.png) |
| **Publish the calendar in one click** | **Drag-to-install disk image** |
| ![Calendar setup with the Open Outlook button](docs/screenshots/calendar-setup.png) | ![Installer window with the app and the Applications folder](docs/screenshots/installer.png) |

Screenshots use the built-in sample data (`--scene demo`, `calendar`, `calendar-setup`).

## Run

```sh
cargo run --release          # builds both binaries; keep them in the same folder
```

1. **Sign in.** Each *Sign in* button opens a small browser window, using the system webview:
   WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux. Log in as usual; SSO and 2FA
   work. The window closes by itself once you're in. Session cookies are saved in the OS keychain,
   so later launches start signed in.
2. **Choose your MediaOcean rows.** The timesheet row (client · product · job · work code) for
   Coding and the one for Other; they can be on different products or jobs. If your timesheets
   have exactly one row with each work code (`HE` and `HJ` by default), they're picked for you.
   Otherwise *Choose rows* lists the rows on your timesheets, or you type the codes. Saving stays
   off until both are chosen, so hours never land on someone else's job. Change them any time
   from *MediaOcean rows* in the toolbar.
3. **Pick a month.** Each MediaOcean period shows four rows:
   - **Odoo:** hours per day from your Odoo timesheet lines. Editable: changing a day updates
     (or creates, or at 0 deletes) its Odoo entry. Invoiced or validated days are locked.
   - **Meetings:** with a calendar connected, each day's meeting time (see below).
   - **Other (HJ):** an editable field for each day. It starts with your earlier choice, or with
     what MediaOcean already has, or with the day's meetings, or with the *Default other* value
     when no calendar is connected (only on days with at least 4 hours).
   - **Coding (HE):** Odoo hours minus Other.
   - **In MediaOcean:** what MediaOcean has now. Days that differ show in amber.
4. **Push.** *Save* stores the week without submitting it. *Submit* asks for a second click, then
   sends the week for approval. *Save N weeks* saves every week that has changes. Submitted and
   approved weeks are locked and never touched.

## Meetings from Outlook

*Meetings → Set up → Open Outlook* opens Outlook's sharing settings with step-by-step help. Publish
your calendar ("Can view titles and locations"); the window picks up the `.ics` link, closes, and
Timebridge keeps the link in the keychain. Each day's busy and tentative meetings (overlaps counted
once, all-day and free events skipped, optional ignore words) fill that day's Other hours.
*Fill from calendar* re-applies them to every editable week.

## Install

With the GitHub CLI signed in (`gh auth login`), run:

```sh
scripts/install.sh          # latest release, or: scripts/install.sh v0.1.1
```

It downloads the DMG, checks its SHA-256, copies Timebridge to Applications and opens it. Files
downloaded from the command line don't get macOS's quarantine flag, so there's no Gatekeeper prompt.

Or download `Timebridge-<version>.dmg` from
[Releases](https://github.com/v-dmytro-bunin/timebridge/releases), open it and drag Timebridge onto
Applications. The app is ad-hoc signed, not notarized, so the first time right-click it and choose
*Open* (or *System Settings → Privacy & Security → Open Anyway*).

### Release

Push a tag: `git tag v0.2.0 && git push origin v0.2.0`. The `Release` workflow
(`.github/workflows/release.yml`) tests, builds the app and the DMG on macOS, and publishes the
release with the DMG and its SHA-256. *Run workflow* by hand to get a DMG artifact without a release.

### Build locally

```sh
./scripts/bundle-macos.sh   # dist/Timebridge.app
./scripts/make-dmg.sh       # dist/Timebridge.dmg with the drag-to-install window
```


## How it works

| Part | File |
| --- | --- |
| UI (Rune + rune-kit) | `src/view.rs` |
| State and background actions | `src/app.rs` |
| Odoo JSON-RPC and MediaOcean `/rodick-services/timesheet/{initial,display,upload}` | `src/api.rs` |
| Hours split and upload payload (unit-tested) | `src/model.rs`, `src/model_tests.rs` |
| Settings file and keychain | `src/store.rs` |
| Sign-in and Outlook windows (wry + tao, runs as a separate process) | `src/bin/login.rs` |
| Calendar feed: recurrence, overrides, meeting hours per day | `src/calendar.rs`, `src/calendar_tests.rs` |
| App icon and installer background | `assets/icon.svg`, `scripts/dmg-background.py` |

- Settings are saved in `~/Library/Application Support/timebridge/settings.json` on macOS (the
  matching config folder on other systems). They hold your per-day "other" values, the default,
  and the MediaOcean line codes (client `6CD`, product `18`, job `Y001`, work codes `HE`/`HJ`).
- MediaOcean has no public timesheet API. Timebridge sends the same requests the Aura Time page
  sends, so a MediaOcean update can break it.

## Develop

```sh
cargo test --bin timebridge                                      # payload and split logic
cargo run -- --snap shot.png --scene demo --settle --scale 2     # headless render with sample data
                                                                 # scenes: demo, calendar, calendar-setup
```

# Timebridge

A native app built with [Rune](https://github.com/anomalyco/rune) that copies your Odoo hours into
MediaOcean (Aura Time). You pick how many of each day's hours were "other" time (meetings and
similar); those go to MediaOcean work code `HJ` (APP DEV-OTHER), and the rest go to `HE`
(APP DEV-CODING).

## Run

```sh
cargo run --release          # builds both binaries; keep them in the same folder
```

1. **Sign in.** Each *Sign in* button opens a small browser window, using the system webview:
   WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux. Log in as usual; SSO and 2FA
   work. The window closes by itself once you're in. Session cookies are saved in the OS keychain,
   so later launches start signed in.
2. **Pick a month.** Each MediaOcean period shows four rows:
   - **Odoo:** hours per day from your Odoo timesheet lines.
   - **Other (HJ):** an editable field for each day. It starts with your earlier choice, or with
     what MediaOcean already has, or with the *Default other / day* value. The default only
     applies to days with at least 4 hours.
   - **Coding (HE):** Odoo hours minus Other.
   - **In MediaOcean:** what MediaOcean has now. Days that differ show in amber.
3. **Push.** *Save* stores the week without submitting it. *Submit* asks for a second click, then
   sends the week for approval. *Save N weeks* saves every week that has changes. Submitted and
   approved weeks are locked and never touched.

## How it works

| Part | File |
| --- | --- |
| UI (Rune + rune-kit) | `src/view.rs` |
| State and background actions | `src/app.rs` |
| Odoo JSON-RPC and MediaOcean `/rodick-services/timesheet/{initial,display,upload}` | `src/api.rs` |
| Hours split and upload payload (unit-tested) | `src/model.rs`, `src/model_tests.rs` |
| Settings file and keychain | `src/store.rs` |
| Sign-in window (wry + tao, runs as a separate process) | `src/bin/login.rs` |

- Settings are saved in `~/Library/Application Support/timebridge/settings.json` on macOS (the
  matching config folder on other systems). They hold your per-day "other" values, the default,
  and the MediaOcean line codes (client `6CD`, product `18`, job `Y001`, work codes `HE`/`HJ`).
- MediaOcean has no public timesheet API. Timebridge sends the same requests the Aura Time page
  sends, so a MediaOcean update can break it.

## Develop

```sh
cargo test --bin timebridge                                      # payload and split logic
cargo run -- --snap shot.png --scene demo --settle --scale 2     # headless render with sample data
```

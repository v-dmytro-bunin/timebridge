//! The window: sign-in status for both systems, a month of MediaOcean periods, and per-day
//! "other" hours you can edit before saving or submitting each week.

use chrono::{Datelike, NaiveDate};
use rune::{Align, Color, Cx, El, ScrollSpec, TextStyle, col, el, row, text, text_input};
use rune_kit::headless::number_field::NumberField as HeadlessNumberField;
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, Callout, Checkbox, ControlSize, Kit, NumberField, TextInput};

use crate::app::{Cal, Conn, Load, Note, Slot, State};
use crate::model::{Period, Status};
use crate::store::Site;

const LABEL_W: f32 = 132.0;
const DAY_W: f32 = 66.0;
const TOTAL_W: f32 = 64.0;
const TITLEBAR_H: f32 = 52.0;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = Kit::neutral(cx.system_dark());
    let k = &k;
    let inset = cx.titlebar_inset();
    let body = col()
        .key("periods")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(content(s, k));
    let mut page = col().w_full().h_full().fill(k.c.page).child(titlebar(s, inset, k));
    for (site, conn) in [(Site::Odoo, &s.odoo), (Site::MediaOcean, &s.mo)] {
        if let Conn::Failed(msg) = conn {
            page = page.child(
                el().w_full().px(20.0).pt(12.0).child(
                    Callout::danger()
                        .title(format!("{} sign-in didn't work", site.name()))
                        .description(msg.clone())
                        .action(
                            Button::new("Sign in again")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(move |s: &mut State| s.sign_in(site))
                                .build(k),
                        )
                        .build(k),
                ),
            );
        }
    }
    if s.calendar_open {
        page = page.child(calendar_panel(s, k));
    }
    if s.line_open {
        page = page.child(line_panel(s, k));
    } else if s.connected() && !s.settings.line_confirmed && s.load == Load::Ready {
        page = page.child(
            el().w_full().px(20.0).pt(12.0).child(
                Callout::warning()
                    .title("Choose your MediaOcean rows")
                    .description("Pick the timesheet rows your Coding and Other hours go to. Saving is off until you do, so nothing lands on the wrong job.")
                    .action(
                        Button::new("Choose rows")
                            .variant(ButtonVariant::Contrast)
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut State| s.toggle_line_panel())
                            .build(k),
                    )
                    .build(k),
            ),
        );
    }
    if s.connected() {
        page = page.child(toolbar(s, k));
    }
    page.child(body)
}

thread_local! {
    /// The app icon's tile, 96 px square RGBA (`assets/logo-96.rgba`, cut from `assets/icon.svg`).
    static LOGO: rune::Pixels = rune::Pixels::from_rgba(96, 96, include_bytes!("../assets/logo-96.rgba").to_vec());
}

/// The window's title band: drags the window, leaves room for the traffic lights, and shows
/// both connections on the right.
fn titlebar(s: &State, inset: f32, k: &Kit) -> El {
    let logo = LOGO.with(|px| el().w(28.0).h(28.0).radius(7.0).pixels(px));
    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pl(if inset > 0.0 { inset + 12.0 } else { 20.0 })
        .pr(14.0)
        .gap(10.0)
        .center_y()
        .window_drag()
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
        .child(logo)
        .child(
            col()
                .shrink()
                .min_w(0.0)
                .child(text("Timebridge").font(k.ty.ui_medium).color(k.c.text_base))
                .child(text("Odoo → MediaOcean").font(k.ty.small).color(k.c.text_faint)),
        )
        .child(el().grow(1.0))
        .child(connection(Site::Odoo, &s.odoo, k))
        .child(connection(Site::MediaOcean, &s.mo, k))
        .child(calendar_pill(s, k))
}

fn calendar_pill(s: &State, k: &Kit) -> El {
    let (color, detail) = match &s.calendar {
        Cal::Off => (k.c.text_faint, "Not connected"),
        Cal::Loading => (k.c.text_faint, "Loading…"),
        Cal::Ready => (k.c.success.fg, "Outlook"),
        Cal::Failed(_) => (k.c.danger.fg, "Error"),
    };
    let mut pill = row()
        .gap(8.0)
        .center_y()
        .pl(10.0)
        .pr(3.0)
        .py(3.0)
        .min_h(32.0)
        .radius(999.0)
        .fill(k.c.bg_base)
        .border(1.0, if s.calendar_open { k.c.border_strong } else { k.c.border_muted })
        .child(dot(color, 7.0))
        .child(text("Meetings").font(k.ty.small_medium).color(k.c.text_base))
        .child(
            Button::new(if s.calendar == Cal::Off { "Set up" } else { "Settings" })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.toggle_calendar_panel())
                .build(k),
        );
    pill = match &s.calendar {
        Cal::Failed(m) => pill.help(m.clone()),
        Cal::Ready => pill.help("Meetings from your Outlook calendar"),
        _ => pill.help(detail),
    };
    pill
}

/// Settings for the meetings calendar: the published link, and which events count.
fn calendar_panel(s: &State, k: &Kit) -> El {
    let link = if s.calendar == Cal::Off || (matches!(s.calendar, Cal::Failed(_)) && s.calendar_url_missing()) {
        let publish = row()
            .w_full()
            .gap(12.0)
            .center_y()
            .padding(12.0)
            .radius(k.radius.md)
            .fill(k.c.bg_deep)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("Publish your Outlook calendar").font(k.ty.small_medium).color(k.c.text_base))
                    .child(
                        text(if s.calendar_finding {
                            "Follow the steps in the Outlook window. It closes by itself once the link shows."
                        } else {
                            "Opens Outlook's sharing settings with step-by-step help, then connects the link for you."
                        })
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .w_full()
                        .wrap(),
                    ),
            )
            .child(
                Button::new(if s.calendar_finding { "Waiting for Outlook…" } else { "Open Outlook" })
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Small)
                    .disabled(s.calendar_finding || s.calendar == Cal::Loading)
                    .on_press(|s: &mut State| s.publish_calendar())
                    .build(k),
            );
        let paste = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(text("or paste a link").font(k.ty.small).color(k.c.text_faint))
            .child(
                el().grow(1.0).shrink().min_w(0.0).child(
                    TextInput::new(&s.calendar_link)
                        .label("Published calendar link")
                        .placeholder("https://outlook.office365.com/owa/calendar/…/calendar.ics")
                        .width(None)
                        .on_edit(|s: &mut State| &mut s.calendar_link)
                        .on_submit(|s: &mut State, _| s.connect_calendar())
                        .build(k),
                ),
            )
            .child(
                Button::new("Connect")
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Small)
                    .disabled(s.calendar_link.text.trim().is_empty() || s.calendar == Cal::Loading)
                    .on_press(|s: &mut State| s.connect_calendar())
                    .build(k),
            );
        let mut col_ = col().w_full().gap(10.0).child(publish).child(paste);
        if let Cal::Failed(m) = &s.calendar {
            col_ = col_.child(text(m.clone()).font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
        }
        col_
    } else {
        let status = match &s.calendar {
            Cal::Loading => "Loading the calendar…".to_owned(),
            Cal::Failed(m) => m.clone(),
            _ => format!("Connected · {} days with meetings in these weeks · link kept in your keychain", s.meetings.len()),
        };
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(dot(if matches!(s.calendar, Cal::Failed(_)) { k.c.danger.fg } else { k.c.success.fg }, 7.0))
            .child(text(status).font(k.ty.small).color(k.c.text_muted).grow(1.0).shrink().wrap())
            .child(
                Button::new("Disconnect")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.disconnect_calendar())
                    .build(k),
            )
    };
    let card = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(2.0)
                        .child(text("Meetings → Other").font(k.ty.body_medium).color(k.c.text_base))
                        .child(
                            text("Each day's meeting time from your calendar becomes its Other hours, unless you've set the day yourself or MediaOcean already has it. Overlapping meetings count once; all-day and free events don't count.")
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                                .w_full()
                                .wrap(),
                        ),
                )
                .child(
                    Button::new("Done")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State| s.toggle_calendar_panel())
                        .build(k),
                ),
        )
        .child(link)
        .child(
            Checkbox::new(s.settings.meetings.count_tentative)
                .label("Count meetings I haven't answered (tentative)")
                .on_toggle(|s: &mut State| s.toggle_tentative())
                .build(k),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text("Ignore events containing").font(k.ty.small).color(k.c.text_muted))
                .child(
                    el().grow(1.0).shrink().min_w(0.0).child(
                        TextInput::new(&s.calendar_ignore)
                            .label("Ignore events containing")
                            .placeholder("lunch, coffee, focus")
                            .width(None)
                            .on_edit(|s: &mut State| &mut s.calendar_ignore)
                            .on_submit(|s: &mut State, _| s.ignore_changed())
                            .build(k),
                    ),
                )
                .child(
                    Button::new("Apply")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State| s.ignore_changed())
                        .build(k),
                ),
        );
    el().w_full().px(20.0).pt(12.0).child(k.elevate(card, &k.elevation.raised))
}

/// Which MediaOcean rows hours go to: pick rows found on your timesheets, or type the codes.
fn line_panel(s: &State, k: &Kit) -> El {
    let draft = s.line_form.line(&s.settings.line);
    let found = s.found_rows();
    let list = if found.is_empty() {
        col().w_full().child(
            text("No client rows on this month's timesheets. Switch to a month you've booked time in, or type the codes from MediaOcean.")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .w_full()
                .wrap(),
        )
    } else {
        found.iter().take(8).enumerate().fold(col().w_full().gap(6.0), |list, (i, f)| {
            let is_main = draft.main.same(&f.booking);
            let is_other = draft.other.same(&f.booking);
            let names: Vec<&str> = [f.client_name.as_deref(), f.job_name.as_deref(), f.work_code_name.as_deref()].into_iter().flatten().collect();
            let choose = |label: &'static str, chosen: bool, slot: Slot| {
                Button::new(label)
                    .variant(if chosen { ButtonVariant::Contrast } else { ButtonVariant::Outline })
                    .control_size(ControlSize::Small)
                    .help(if chosen { "Hours go here" } else { "Send these hours to this row" })
                    .on_press(move |s: &mut State| s.pick_row(i, slot))
                    .build(k)
            };
            let mut info = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(f.booking.label()).font(tnum(k.ty.small_medium)).color(k.c.text_base));
            if !names.is_empty() {
                info = info.child(text(names.join(" · ")).font(k.ty.small).color(k.c.text_muted).truncate());
            }
            list.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .px(12.0)
                    .py(8.0)
                    .radius(k.radius.md)
                    .fill(if is_main || is_other { k.c.bg_deep } else { k.c.bg_base })
                    .border(1.0, if is_main || is_other { k.c.border_strong } else { k.c.border_muted })
                    .child(info)
                    .child(text(format!("{}h this month", fmt_h(f.total))).font(tnum(k.ty.small)).color(k.c.text_faint))
                    .child(row().gap(6.0).child(choose("Coding", is_main, Slot::Main)).child(choose("Other", is_other, Slot::Other))),
            )
        })
    };
    let input = |label: &'static str, hint: &'static str, width: f32, value: &rune::TextEdit, pick: fn(&mut State) -> &mut rune::TextEdit| {
        TextInput::new(value).label(label).placeholder(hint).width(Some(width)).on_edit(pick).on_submit(|s: &mut State, _| s.apply_line()).build(k)
    };
    let heading = |t: &'static str, w: f32| text(t).font(k.ty.small).color(k.c.text_faint).w(w);
    let f = &s.line_form;
    let form = col()
        .gap(6.0)
        .child(
            row()
                .gap(10.0)
                .child(el().w(64.0))
                .child(heading("Client", 92.0))
                .child(heading("Product", 92.0))
                .child(heading("Job", 92.0))
                .child(heading("Work code", 92.0)),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(text(s.settings.line.main_label.clone()).font(k.ty.small_medium).color(k.c.text_base).w(64.0))
                .child(input("Coding client", "ABC", 92.0, &f.main.client, |s| &mut s.line_form.main.client))
                .child(input("Coding product", "01", 92.0, &f.main.product, |s| &mut s.line_form.main.product))
                .child(input("Coding job", "J001", 92.0, &f.main.job, |s| &mut s.line_form.main.job))
                .child(input("Coding work code", "HE", 92.0, &f.main.work, |s| &mut s.line_form.main.work)),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(text(s.settings.line.other_label.clone()).font(k.ty.small_medium).color(k.c.text_base).w(64.0))
                .child(input("Other client", "ABC", 92.0, &f.other.client, |s| &mut s.line_form.other.client))
                .child(input("Other product", "01", 92.0, &f.other.product, |s| &mut s.line_form.other.product))
                .child(input("Other job", "J001", 92.0, &f.other.job, |s| &mut s.line_form.other.job))
                .child(input("Other work code", "HJ", 92.0, &f.other.work, |s| &mut s.line_form.other.work)),
        );
    let mut footer = row().w_full().gap(8.0).center_y();
    footer = match s.line_error {
        Some(e) => footer.child(text(e).font(k.ty.small).color(k.c.danger.fg).grow(1.0).shrink().wrap()),
        None => footer.child(el().grow(1.0)),
    };
    footer = footer
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.toggle_line_panel())
                .build(k),
        )
        .child(
            Button::new("Use these rows")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.apply_line())
                .build(k),
        );
    let card = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(text("MediaOcean rows").font(k.ty.body_medium).color(k.c.text_base))
                .child(
                    text("Each day's Other hours go to the Other row and the rest of its Odoo hours to the Coding row. The two can be on different products or jobs.")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(text("On your timesheets").font(k.ty.small_medium).color(k.c.text_base))
        .child(list)
        .child(form)
        .child(footer);
    el().w_full().px(20.0).pt(12.0).child(k.elevate(card, &k.elevation.raised))
}

fn conn_color(conn: &Conn, k: &Kit) -> Color {
    match conn {
        Conn::Connected(_) => k.c.success.fg,
        Conn::Failed(_) => k.c.danger.fg,
        Conn::SignedOut => k.c.warning.fg,
        Conn::Checking | Conn::SigningIn => k.c.text_faint,
    }
}

fn dot(color: Color, size: f32) -> El { el().w(size).h(size).radius(size / 2.0).fill(color) }

/// A compact pill in the title band: status dot, system, who you are, and sign in/out.
fn connection(site: Site, conn: &Conn, k: &Kit) -> El {
    let detail = match conn {
        Conn::Checking => "Checking…".to_owned(),
        Conn::SignedOut => "Signed out".to_owned(),
        Conn::SigningIn => "Signing in…".to_owned(),
        Conn::Connected(name) => name.clone(),
        Conn::Failed(_) => "Needs sign-in".to_owned(),
    };
    let action = match conn {
        Conn::Connected(_) => Button::new("Sign out")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .help(format!("Forget the {} session", site.name()))
            .on_press(move |s: &mut State| s.sign_out(site))
            .build(k),
        // Signing in happens on the onboarding screen, which shows whenever one side is out.
        _ => el(),
    };
    let connected = matches!(conn, Conn::Connected(_));
    let mut pill = row()
        .gap(8.0)
        .center_y()
        .pl(10.0)
        .pr(if connected { 3.0 } else { 12.0 })
        .py(3.0)
        .min_h(32.0)
        .radius(999.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(dot(conn_color(conn, k), 7.0))
        .child(text(site.name()).font(k.ty.small_medium).color(k.c.text_base))
        .child(action);
    pill = match conn {
        Conn::Failed(msg) => pill.help(msg.clone()),
        Conn::Connected(name) => pill.help(format!("Signed in to {} as {name}", site.name())),
        _ => pill.help(detail),
    };
    pill
}

fn toolbar(s: &State, k: &Kit) -> El {
    let month = s.month.format("%B %Y").to_string();
    // Saving waits for a cached month's fresh copy, so it never writes over newer data.
    let enabled = s.connected() && s.load != Load::Loading && !s.refreshing;
    let to_save = s.periods.iter().filter(|p| p.status().editable() && s.pending_changes(p) > 0).count();
    let in_month = |d: &NaiveDate| d.year() == s.month.year() && d.month() == s.month.month();
    let odoo_total: f64 = s.odoo_hours.iter().filter(|(d, _)| in_month(d)).map(|(_, h)| h).sum();
    let other_total: i64 = s
        .periods
        .iter()
        .map(|p| {
            let other = s.desired(p).other;
            p.dates.iter().zip(&other).filter(|(d, _)| in_month(d)).map(|(_, h)| *h).sum::<i64>()
        })
        .sum();
    let nav = row()
        .gap(2.0)
        .center_y()
        .padding(2.0)
        .radius(k.radius.md)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(nav_button("‹", "Previous month", -1, s.connected(), k))
        .child(row().w(132.0).justify_center().child(text(month).font(k.ty.ui_medium).color(k.c.text_base)))
        .child(nav_button("›", "Next month", 1, s.connected(), k));
    let stat = |label: &str, value: String| {
        col()
            .gap(0.0)
            .child(text(label.to_owned()).font(k.ty.small).color(k.c.text_faint))
            .child(text(value).font(tnum(k.ty.ui_medium)).color(k.c.text_base))
    };
    row()
        .w_full()
        .px(20.0)
        .pt(14.0)
        .pb(10.0)
        .gap(12.0)
        .center_y()
        .child(nav)
        .child(stat("Odoo", hours_label(crate::model::to_centi(odoo_total))))
        .child(stat(&s.settings.line.other_label, hours_label(other_total)))
        .child(match (&s.refresh_failed, s.refreshing) {
            (_, true) => text("Updating…").font(k.ty.small).color(k.c.text_faint).help("Showing this month as last loaded while the latest loads"),
            (Some(m), false) => text("Couldn't update").font(k.ty.small).color(k.c.warning.fg).help(format!("Showing this month as last loaded. {m}")),
            (None, false) => el(),
        })
        .child(el().grow(1.0))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(text("Default other").font(k.ty.small).color(k.c.text_muted))
                .child(
                    NumberField::new(&s.default_other)
                        .label("Default other hours per day")
                        .range(0.0..=12.0)
                        .step(0.5)
                        .decimals(1)
                        .allow_empty(false)
                        .suffix("h")
                        .stepper(true)
                        .width(Some(92.0))
                        .on_edit(|s: &mut State| &mut s.default_other)
                        .on_commit(|s: &mut State, v| s.default_changed(v))
                        .build(k)
                        .key("default-other"),
                ),
        )
        .child(if s.calendar == Cal::Ready {
            Button::new("Fill from calendar")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .disabled(!enabled)
                .help("Set Other to each day's meeting time, including days you set yourself")
                .on_press(|s: &mut State| s.fill_from_calendar())
                .build(k)
        } else {
            el()
        })
        .child({
            let line = &s.settings.line;
            let (label, help) = if s.settings.line_confirmed {
                (
                    "Rows".to_owned(),
                    format!("{}: {}\n{}: {}", line.main_label, line.main.label(), line.other_label, line.other.label()),
                )
            } else {
                ("Choose rows".to_owned(), "Choose the MediaOcean rows your hours go to".to_owned())
            };
            Button::new(label)
                .variant(if s.settings.line_confirmed { ButtonVariant::Ghost } else { ButtonVariant::Warning })
                .control_size(ControlSize::Small)
                .help(help)
                .on_press(|s: &mut State| s.toggle_line_panel())
                .build(k)
        })
        .child(
            Button::new("Reload")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .disabled(!enabled)
                .on_press(|s: &mut State| s.reload())
                .build(k),
        )
        .child(
            Button::new(match to_save {
                0 => "All saved".to_owned(),
                1 => "Save 1 week".to_owned(),
                n => format!("Save {n} weeks"),
            })
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Small)
            .disabled(!enabled || to_save == 0 || !s.settings.line_confirmed)
            .on_press(|s: &mut State| s.save_all())
            .build(k),
        )
}

fn nav_button(glyph: &str, help: &str, delta: i32, enabled: bool, k: &Kit) -> El {
    Button::new(glyph)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .help(help)
        .disabled(!enabled)
        .on_press(move |s: &mut State| s.shift_month(delta))
        .build(k)
}

fn content(s: &State, k: &Kit) -> El {
    let page = col().w_full().px(20.0).pt(4.0).pb(24.0).gap(14.0);
    if !s.connected() {
        return onboarding(s, k);
    }
    match &s.load {
        Load::Idle | Load::Loading if s.periods.is_empty() => loading_weeks(s, page, k),
        Load::Failed(m) => page.child(message("Couldn't load timesheets", m, k)),
        _ => s.periods.iter().fold(page, |page, p| page.child(period_card(s, p, k))),
    }
}

/// First run: two numbered steps, one per system, each with its own button and status.
fn onboarding(s: &State, k: &Kit) -> El {
    let signing = [(Site::Odoo, &s.odoo), (Site::MediaOcean, &s.mo)].into_iter().find(|(_, c)| **c == Conn::SigningIn).map(|(site, _)| site);
    let mut inner = col()
        .w_full()
        .max_w(560.0)
        .gap(14.0)
        .child(
            col()
                .gap(4.0)
                .pb(6.0)
                .child(text("Connect your accounts").font(TextStyle { size: 20.0, line_height: 26.0, weight: 600.0, ..k.ty.body_medium }).color(k.c.text_base))
                .child(
                    text("Timebridge reads your daily hours from Odoo and writes them into your MediaOcean timesheet, split into coding and other time.")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(step(1, Site::Odoo, &s.odoo, "Where your hours come from. One entry per day.", k))
        .child(step(2, Site::MediaOcean, &s.mo, "Where your weekly timesheet lives. Sign-in opens the Time app.", k));
    if let Some(site) = signing {
        inner = inner.child(
            Callout::info()
                .title(format!("Finish signing in to {} in the other window", site.name()))
                .description(
                    "Log in there as you normally do (SSO and 2FA work). The window closes by itself once you're in; for MediaOcean that takes a few extra seconds. Closing it early cancels the sign-in.",
                )
                .build(k),
        );
    } else {
        inner = inner.child(
            text("Sessions are stored in your macOS keychain. Nothing is saved to MediaOcean until you press Save or Submit.")
                .font(k.ty.small)
                .color(k.c.text_faint)
                .w_full()
                .wrap(),
        );
    }
    row().w_full().justify_center().px(20.0).pt(36.0).pb(24.0).child(inner)
}

fn step(n: u32, site: Site, conn: &Conn, blurb: &str, k: &Kit) -> El {
    let done = matches!(conn, Conn::Connected(_));
    let badge = row()
        .w(28.0)
        .h(28.0)
        .radius(14.0)
        .justify_center()
        .center_y()
        .fill(if done { k.c.success.bg } else { k.c.bg_deep })
        .child(text(if done { "✓".to_owned() } else { n.to_string() }).font(k.ty.small_medium).color(if done { k.c.success.fg } else { k.c.text_muted }));
    let status = match conn {
        Conn::Connected(name) => format!("Connected as {name}"),
        Conn::Checking => "Checking for a saved session…".to_owned(),
        Conn::SigningIn => "Waiting for you in the sign-in window…".to_owned(),
        Conn::SignedOut => "Not connected".to_owned(),
        Conn::Failed(_) => "Sign-in failed, see the message above".to_owned(),
    };
    let action = if done {
        Button::new("Sign out").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(move |s: &mut State| s.sign_out(site)).build(k)
    } else {
        Button::new(format!("Sign in to {}", site.name()))
            .variant(ButtonVariant::Contrast)
            .disabled(matches!(conn, Conn::SigningIn | Conn::Checking))
            .on_press(move |s: &mut State| s.sign_in(site))
            .build(k)
    };
    let card = row()
        .w_full()
        .padding(16.0)
        .gap(14.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, if done { k.c.border_muted } else { k.c.border_base })
        .child(badge)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(text(site.name()).font(k.ty.body_medium).color(k.c.text_base))
                .child(text(blurb.to_owned()).font(k.ty.small).color(k.c.text_muted).w_full().wrap())
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .pt(2.0)
                        .child(dot(conn_color(conn, k), 6.0))
                        .child(text(status).font(k.ty.small).color(k.c.text_muted)),
                ),
        )
        .child(action);
    k.elevate(card, &k.elevation.raised)
}

/// The month's weeks as empty cards while they load, so the layout doesn't jump when they land.
fn loading_weeks(s: &State, page: El, k: &Kit) -> El {
    let first = s.month;
    let last = crate::app::last_of_month(first);
    // Week cards as MediaOcean cuts them: Monday to Sunday, split at the month's ends.
    let mut weeks: Vec<usize> = Vec::new();
    let mut d = first;
    while d <= last {
        let left = 7 - d.weekday().num_days_from_monday() as usize;
        let n = left.min((last - d).num_days() as usize + 1);
        weeks.push(n);
        d = d + chrono::Days::new(n as u64);
    }
    let bar = |w: f32, h: f32| el().w(w).h(h).radius(h / 2.0).fill(k.c.bg_deep);
    let cells = |n: usize, h: f32| {
        row()
            .w_full()
            .h(34.0)
            .center_y()
            .child(el().w(LABEL_W).child(bar(72.0, 10.0)))
            .children((0..n).map(|_| row().w(DAY_W).justify_center().child(bar(DAY_W - 22.0, h))))
            .child(el().grow(1.0))
            .child(row().w(TOTAL_W).justify_end().child(bar(24.0, 10.0)))
    };
    let mut page = page.child(
        text(format!("Loading {}…", s.month.format("%B %Y"))).font(k.ty.small).color(k.c.text_faint),
    );
    for n in weeks {
        page = page.child(
            col()
                .w_full()
                .padding(16.0)
                .gap(10.0)
                .radius(k.radius.lg)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_muted)
                .child(row().gap(10.0).center_y().child(bar(120.0, 14.0)).child(bar(60.0, 10.0)))
                .child(col().gap(2.0).child(cells(n, 10.0)).child(cells(n, 18.0)).child(cells(n, 10.0)).child(cells(n, 10.0))),
        );
    }
    page
}

fn message(title: &str, body: &str, k: &Kit) -> El {
    col()
        .w_full()
        .padding(20.0)
        .gap(6.0)
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(text(title).font(k.ty.body_medium).color(k.c.text_base))
        .child(text(body).font(k.ty.small).color(k.c.text_muted).w_full().wrap())
}

fn status_badge(status: Status, k: &Kit) -> El {
    let variant = match status {
        Status::Approved => BadgeVariant::Success,
        Status::Submitted | Status::PartApproved => BadgeVariant::Accent,
        Status::Rejected | Status::Overdue => BadgeVariant::Danger,
        Status::InProgress => BadgeVariant::Warning,
        _ => BadgeVariant::Subtle,
    };
    Badge::new(status.label()).variant(variant).build(k)
}

fn fmt_h(centi: i64) -> String {
    if centi == 0 { return "–".into(); }
    let h = centi as f64 / 100.0;
    if (h - h.round()).abs() < 1e-9 { format!("{h:.0}") } else { format!("{h:.2}").trim_end_matches('0').to_owned() }
}

fn period_card(s: &State, p: &Period, k: &Kit) -> El {
    let line = &s.settings.line;
    let n = p.number;
    let status = p.status();
    let editable = status.editable();
    let desired = s.desired(p);
    let main = &desired.main;
    let other = &desired.other;
    let in_mo = p.total_hours();
    let odoo: Vec<i64> = p.dates.iter().map(|d| crate::model::to_centi(s.odoo_hours.get(d).copied().unwrap_or(0.0))).collect();
    let pending = s.pending_changes(p);
    let busy = s.busy.contains(&n) || s.refreshing;

    let range = match (p.dates.first(), p.dates.last()) {
        (Some(a), Some(b)) if a == b => a.format("%a %b %-d").to_string(),
        (Some(a), Some(b)) => format!("{} – {}", a.format("%b %-d"), b.format("%b %-d")),
        _ => String::new(),
    };
    let note = match s.notes.get(&n) {
        Some(Note::Busy(m)) => text(*m).font(k.ty.small).color(k.c.text_muted),
        Some(Note::Ok(m)) => text(m.clone()).font(k.ty.small).color(k.c.success.fg),
        Some(Note::Err(m)) => text(m.clone()).font(k.ty.small).color(k.c.danger.fg).shrink().truncate().help(m.clone()),
        None if !editable => text("Locked in MediaOcean").font(k.ty.small).color(k.c.text_faint),
        None if pending > 0 => text("Not in MediaOcean yet").font(k.ty.small).color(k.c.warning.fg),
        None => text("Matches MediaOcean").font(k.ty.small).color(k.c.text_faint),
    };
    let confirming = s.confirm_submit == Some(n);
    let actions = row()
        .gap(6.0)
        .center_y()
        .child(
            Button::new("Save")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(!editable || busy || pending == 0 || !s.settings.line_confirmed)
                .help("Save to MediaOcean without submitting")
                .on_press(move |s: &mut State| s.push(n, false))
                .build(k),
        )
        .child(
            Button::new(if confirming { "Confirm submit" } else { "Submit" })
                .variant(if confirming { ButtonVariant::Warning } else { ButtonVariant::Contrast })
                .control_size(ControlSize::Small)
                .disabled(!editable || busy || !s.settings.line_confirmed || main.iter().chain(other).all(|h| *h == 0))
                .help("Save and submit this week for approval")
                .on_press(move |s: &mut State| s.press_submit(n))
                .build(k),
        );

    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(text(range).font(k.ty.body_medium).color(k.c.text_base))
        .child(text(format!("Period {n}")).font(k.ty.small).color(k.c.text_faint))
        .child(status_badge(status, k))
        .child(el().grow(1.0).min_w(8.0).shrink().child(note))
        .child(actions);

    let days = row().w_full().child(cell_label("", k)).children(p.dates.iter().map(|d| day_head(*d, k))).child(el().grow(1.0)).child(total_head("Total", k));

    let sum = |v: &[i64]| v.iter().sum::<i64>();
    let mismatch = |i: usize| in_mo[i] != odoo[i];
    let odoo_row = row()
        .w_full()
        .center_y()
        .h(34.0)
        .child(cell_label("Odoo", k))
        .children(p.dates.iter().map(|d| odoo_cell(s, *d, k)))
        .child(el().grow(1.0))
        .child(total_cell(&fmt_h(sum(&odoo)), k.c.text_base, k));
    let other_row = row()
        .w_full()
        .center_y()
        .h(34.0)
        .child(cell_label(&format!("{} ({})", line.other_label, line.other.work_code), k))
        .children(p.dates.iter().enumerate().map(|(i, d)| other_cell(s, *d, odoo[i] > 0 || other[i] > 0, editable, k)))
        .child(el().grow(1.0))
        .child(total_cell(&fmt_h(sum(other)), k.c.text_base, k));
    let meetings: Vec<i64> = p.dates.iter().map(|d| crate::model::to_centi(s.meeting_hours(*d))).collect();
    let meetings_row = if s.calendar == Cal::Ready {
        value_row("Meetings", &meetings, |_| k.c.text_faint, tnum(k.ty.small), k)
    } else {
        el()
    };
    let main_row = value_row(&format!("{} ({})", line.main_label, line.main.work_code), main, |_| k.c.text_base, tnum(k.ty.small_medium), k);
    let mo_row = value_row("Now in MediaOcean", &in_mo, |i| if mismatch(i) { k.c.warning.fg } else { k.c.text_faint }, tnum(k.ty.small), k);

    let card = col()
        .key(format!("period-{n}"))
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(head)
        .child(
            col()
                .gap(2.0)
                .child(days)
                .child(odoo_row)
                .child(meetings_row)
                .child(other_row)
                .child(main_row)
                .child(el().w_full().h(1.0).fill(k.c.border_muted))
                .child(mo_row),
        );
    k.elevate(card, &k.elevation.raised)
}

fn cell_label(label: &str, k: &Kit) -> El { text(label.to_owned()).font(k.ty.small).color(k.c.text_muted).w(LABEL_W) }

fn day_head(d: NaiveDate, k: &Kit) -> El {
    let weekend = d.weekday().number_from_monday() >= 6;
    let today = d == chrono::Local::now().date_naive();
    let date = text(d.format("%-d").to_string()).font(tnum(k.ty.small_medium));
    let date = if today {
        row().w(22.0).h(18.0).radius(9.0).fill(k.c.bg_contrast).justify_center().center_y().child(date.color(k.c.text_contrast))
    } else {
        row().h(18.0).center_y().child(date.color(if weekend { k.c.text_faint } else { k.c.text_base }))
    };
    col()
        .w(DAY_W)
        .gap(2.0)
        .items_center()
        .pb(4.0)
        .child(text(d.format("%a").to_string().to_uppercase()).font(k.ty.small).color(if weekend { k.c.text_faint } else { k.c.text_muted }))
        .child(date)
}

fn total_head(label: &str, k: &Kit) -> El {
    row().w(TOTAL_W).justify_end().child(text(label.to_owned()).font(k.ty.text_xsmall).color(k.c.text_muted))
}

fn total_cell(v: &str, color: Color, k: &Kit) -> El {
    row().w(TOTAL_W).justify_end().child(text(v.to_owned()).font(tnum(k.ty.small_medium)).color(color))
}

fn value_row(label: &str, values: &[i64], color: impl Fn(usize) -> Color, font: TextStyle, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .h(26.0)
        .child(cell_label(label, k))
        .children(values.iter().enumerate().map(|(i, v)| centered(text(fmt_h(*v)).font(font).color(color(i)))))
        .child(el().grow(1.0))
        .child(total_cell(&fmt_h(values.iter().sum()), k.c.text_base, k))
}

fn other_cell(s: &State, d: NaiveDate, show: bool, editable: bool, k: &Kit) -> El {
    let Some(field) = s.other.get(&d).filter(|_| show) else {
        return centered(text("–").font(k.ty.small).color(k.c.text_faint));
    };
    let total = s.odoo_hours.get(&d).copied().unwrap_or(0.0);
    let f = HeadlessNumberField::new(field)
        .label(format!("Other hours on {}", d.format("%A %b %-d")))
        .range(0.0..=total.max(0.0))
        .step(0.5)
        .decimals(2)
        .allow_empty(false)
        .read_only(!editable)
        .on_edit(move |s: &mut State| s.other.get_mut(&d).expect("field exists"))
        .on_commit(move |s: &mut State, v| s.other_changed(d, v));
    el().w(DAY_W).px(3.0).child(hours_field(f, k).key(format!("other-{d}")))
}

/// A day's Odoo total: editable unless Odoo has locked the day's entries.
fn odoo_cell(s: &State, d: NaiveDate, k: &Kit) -> El {
    let hours = s.odoo_hours.get(&d).copied().unwrap_or(0.0);
    let Some(field) = s.odoo_fields.get(&d).filter(|_| !s.odoo_locked(d)) else {
        return centered(text(fmt_h(crate::model::to_centi(hours))).font(tnum(k.ty.small)).color(k.c.text_muted))
            .help("Locked in Odoo (invoiced or validated)");
    };
    let f = HeadlessNumberField::new(field)
        .label(format!("Odoo hours on {}", d.format("%A %b %-d")))
        .range(0.0..=24.0)
        .step(0.5)
        .decimals(2)
        .allow_empty(true)
        .read_only(s.odoo_busy.contains(&d))
        .on_edit(move |s: &mut State| s.odoo_fields.get_mut(&d).expect("field exists"))
        .on_commit(move |s: &mut State, v| s.odoo_changed(d, v));
    el().w(DAY_W).px(3.0).child(hours_field(f, k).key(format!("odoo-{d}")))
}

/// A compact hours input with its number centred in the cell (the kit's `NumberField` keeps text
/// left-aligned). Same behaviour: typing, Up/Down stepping, clamping and commit on Enter or blur.
fn hours_field(f: HeadlessNumberField, k: &Kit) -> El {
    let focused = f.state().is_focused();
    let wire = f.wiring();
    let read_only = wire.is_read_only();
    let ink = if wire.is_invalid() { k.c.danger.fg } else if read_only { k.c.text_muted } else { k.c.text_base };
    let input = text_input(wire.display_edit(), tnum(k.ty.ui_compact))
        .single_line()
        .key("input")
        .w_full()
        .h_full()
        .align(Align::Center)
        .align_y(Align::Center)
        .color(ink)
        .caret(ink, k.selection());
    let input = wire.bind_input(input);
    let shell = row().w_full().h(28.0).px(4.0).radius(k.radius.md).child(input);
    if read_only {
        shell.fill(k.c.bg_deep)
    } else if focused {
        shell.fill(k.c.bg_base).outline(2.0, 1.0, k.c.border_focus)
    } else {
        k.elevate(shell.fill(k.c.bg_base), k.elevation.input())
    }
}

fn centered(child: El) -> El { row().w(DAY_W).justify_center().child(child) }

/// Tabular figures so columns of hours line up.
fn tnum(t: TextStyle) -> TextStyle { TextStyle { features: "'tnum' 1", ..t } }

/// "12.5h", or "–" for none.
fn hours_label(centi: i64) -> String { if centi == 0 { "–".into() } else { format!("{}h", fmt_h(centi)) } }

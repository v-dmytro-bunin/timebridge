//! Timebridge: copy your Odoo hours into MediaOcean, splitting each day into "coding" and
//! "other" (meetings…) time that you pick per day.
//!
//! `cargo run` opens the app; `cargo run -- --snap shot.png --scene demo` renders it headless
//! with sample data.

mod api;
mod calendar;
mod app;
mod demo;
mod model;
mod store;
mod view;

use rune::{App, AppSpec};

use crate::app::State;

fn main() {
    #[cfg(target_os = "macos")]
    rune::prewarm_gpu();

    let spec = AppSpec::<State> {
        scenes: &[("demo", demo::load), ("calendar", demo::load_calendar), ("calendar-setup", demo::load_calendar_setup), ("loading", demo::load_loading), ("line-setup", demo::load_line_setup), ("line-needed", demo::load_line_needed), ("refreshing", demo::load_refreshing)],
        ..AppSpec::new("Timebridge", (860.0, 760.0), || unreachable!(), view::view)
    };
    let app = App::new(spec).chrome(rune::Chrome { full_size_content: true, traffic_lights: Some((18.0, 19.0)), drag_regions: true });
    let handle = app.handle();
    let init_handle = handle.clone();
    app.init(move || State::new(init_handle))
        .on_ready(move |_| handle.update(|s, _| s.restore_sessions()))
        .run();
}

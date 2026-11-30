// SPDX-License-Identifier: GPL-3.0-or-later
//! The Settings pages drawn into PPM files, without a device:
//!
//!   cargo run -p sysmenu --example settings_preview -- <out dir>
//!
//! AARKOS_SETTINGS: a scratch settings file; AARKOS_FONTS: folder of the
//! DejaVu fonts; AARKOS_WALLPAPER: the wallpaper PNG. Writes
//! <out dir>/<font>-<page>.ppm for both fonts.

#![allow(dead_code)]

#[path = "../src/clock.rs"]
mod clock;
#[path = "../src/settings_ui.rs"]
mod settings_ui;
#[path = "../src/tweaks.rs"]
mod tweaks;

use settings_ui::{About, DateEdit, Live, Page, State};
use ui::settings::{FontStyle, Settings};
use ui::status::Battery;
use ui::style::Style;
use ui::theme::*;

fn main() {
    let out = std::env::args().nth(1).expect("usage: settings_preview <out dir>");
    let wall = ui::widgets::load_wallpaper(640, 480);
    let mut c = ui::draw::Canvas::new(640, 480);
    let about = About {
        version: "aArkOS alpha 8cb823d7d11d".into(),
        short: "aArkOS 8cb823d".into(),
        kernel: "Linux 7.3.6".into(),
        card: "21.4 GB free of 58.2 GB".into(),
        battery: "82%, discharging".into(),
        memory: "312 / 981 MB, zram 40 MB".into(),
        temperature: "52 °C".into(),
    };
    let now = [2026, 11, 25, 21, 47];
    for font in [FontStyle::Pixel, FontStyle::Smooth] {
        let mut s = Style::load(font).expect("fonts");
        let v = Settings { font, ..Settings::default() };
        let pages: Vec<(&str, Page, usize, bool, Option<(&str, u32)>)> = vec![
            ("06-settings", Page::Main, 0, false, None),
            ("07-display", Page::Display, 0, false, None),
            ("07b-display-font", Page::Display, 3, false, None),
            ("sound", Page::Sound, 0, false, None),
            ("08-system", Page::System, 0, false, None),
            ("08b-system-sleep", Page::System, 1, false, None),
            ("08c-system-date", Page::System, 3, false, Some(("Date and time set", LAVENDER))),
            ("datetime", Page::DateTime, 0, false, None),
            ("datetime-error", Page::DateTime, 0, false, Some(("Clock not set", SUNSET))),
            ("08d-tweaks", Page::Tweaks, 0, false, None),
            ("08e-tweaks-changed", Page::Tweaks, 1, false, None),
            ("08f-tweaks-armed", Page::Tweaks, 5, true, None),
            ("08g-tweaks-ram", Page::Tweaks, 2, false, None),
            ("09-emulation", Page::Emulation, 0, false, None),
            ("09b-emulation-reset", Page::Emulation, 1, false, None),
            ("09c-emulation-armed", Page::Emulation, 1, true, None),
            ("10-about", Page::About, 0, false, None),
        ];
        for (name, page, sel, armed, msg) in pages {
            let mut st = State::new(false);
            st.page = page;
            st.sel = sel;
            st.armed = armed;
            st.msg = msg.map(|(m, c)| (m.to_string(), c));
            st.date = DateEdit { v: now, field: if name == "datetime" { 1 } else { 3 } };
            st.tweaks_now = tweaks::Tweaks { ddr: 786, cpu_uv: 0, logic_uv: 0 };
            st.tweaks = st.tweaks_now;
            st.tweaks_result = None;
            if name.starts_with("08e") || name.starts_with("08f") {
                st.tweaks = tweaks::Tweaks { ddr: 924, cpu_uv: 50, logic_uv: 0 };
            }
            let live = Live { battery: Some(Battery { percent: 82, charging: false }), now };
            settings_ui::draw(&mut c, &mut s, &v, &st, &live, &about, wall.as_ref());
            c.write_ppm(&format!("{out}/{}-{name}.ppm", font.name())).expect("write");
        }
    }
}

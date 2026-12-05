// SPDX-License-Identifier: GPL-3.0-or-later
//! The pocket mockups (docs/mockups/pocket) drawn by the real kit, through
//! pages and the registry, with made-up data; and the menu sounds as WAV
//! files to listen to on a PC:
//!
//!   AARKOS_WALLPAPER=rootfs/rgui/aarkos-wallpaper.png \
//!   cargo run -p ui --example pocket -- <out dir>
//!
//! Writes <out dir>/NN-<screen>.png (640x480) and <out dir>/sounds/*.wav.

use std::rc::Rc;

use ui::draw::Canvas;
use ui::image::save_png;
use ui::pocket::art::Face;
use ui::pocket::page::{
    Art, Card, Control, Cursor, Info, Item, Key, Layout, Outcome, Page, Response, Screen, Ui,
};
use ui::pocket::paint;
use ui::pocket::parts::{self, Side, Status};
use ui::pocket::registry::{slot, Event, Provider, Registry, Reply, Request, SlotScreen};
use ui::pocket::sound::{self, Sound, Sounds};
use ui::pocket::{canvas, H, W};
use ui::theme::*;

#[derive(Debug)]
enum App {
    #[allow(dead_code)]
    Req(Request),
}
impl From<Request> for App {
    fn from(r: Request) -> App {
        App::Req(r)
    }
}

fn status() -> Status {
    Status { battery: Some((82, false)), clock: "21:47".into() }
}

// --- made-up pictures ------------------------------------------------------------

/// A made-up box art: gradient, a sun, the night at the bottom
fn cover(seed: usize, w: i32, h: i32) -> Canvas {
    let (a, b) = [(0x281e64, 0xf06ea0), (0x0a3c50, 0x78c8f0), (0x3c1450, 0xffbe96), (0x143c28, 0x9bbc0f)][seed % 4];
    let mut c = Canvas::new(w, h);
    for j in 0..h {
        let t = (j * 255 / (h - 1).max(1)) as u32;
        let mix = |s: u32| ((a >> s & 255) * (255 - t) + (b >> s & 255) * t) / 255;
        c.fill(0, j, w, 1, mix(16) << 16 | mix(8) << 8 | mix(0));
    }
    let r = w / 5;
    for j in -r..=r {
        let k = ((r * r - j * j) as f32).sqrt() as i32;
        c.fill(w * 2 / 3 - k, h / 3 + j, 2 * k, 1, 0xffe0a0);
    }
    c.fill(0, h * 3 / 4, w, h - h * 3 / 4, NIGHT);
    c
}

/// An original pixel platformer scene behind the in-game screens
fn game_frame() -> Canvas {
    let mut c = canvas();
    for y in 0..H {
        let t = (y * 255 / H) as u32;
        c.fill(0, y, W, 1, (0x4a + t / 5) << 16 | (0x8c + t / 7) << 8 | 0xf0);
    }
    for (cx, cy) in [(40, 40), (180, 28), (270, 60)] {
        for (dx, dy, w) in [(0, 4, 30), (6, 0, 16), (18, 2, 10)] {
            c.fill(cx + dx, cy + dy, w, 6, 0xffffff);
        }
    }
    for (hx, hw) in [(-20, 120), (120, 90), (230, 130)] {
        for j in 0..40 {
            let k = hw * (40 - j) / 80;
            c.fill(hx + hw / 2 - k, 160 + j, 2 * k, 1, 0x3c9c50);
        }
    }
    c.fill(0, 200, W, 40, 0x8c5028);
    for x in (0..W).step_by(16) {
        c.fill(x, 200, 15, 5, 0x5cc85c);
        c.fill(x, 210, 1, 30, 0x6c3c1c);
    }
    for bx in [120, 136, 152] {
        c.fill(bx, 140, 15, 15, 0xf0a030);
        c.fill(bx + 1, 141, 13, 2, 0xffe080);
    }
    c.fill(60, 182, 10, 18, 0x2850c8);
    c.fill(60, 176, 10, 7, 0xffd0a0);
    c.fill(58, 174, 14, 3, 0xe03030);
    c
}

// --- Home -------------------------------------------------------------------------

const SYSTEMS: [(&str, &str, &str, u32, u32); 11] = [
    ("favourites", "Favourites", "Your starred games", 6, 0x96285a),
    ("recent", "Recently played", "Last 20 games", 9, 0x8c2840),
    ("gba", "Game Boy Advance", "Nintendo", 12, 0x5a3cb4),
    ("snes", "Super Nintendo", "Nintendo", 48, 0x4a4a96),
    ("megadrive", "Mega Drive", "Sega", 7, 0x3c3c5a),
    ("psx", "PlayStation", "Sony", 3, 0x2a4a8c),
    ("gb", "Game Boy", "Nintendo", 22, 0x3c7034),
    ("gbc", "Game Boy Color", "Nintendo", 15, 0x7a32a0),
    ("nes", "NES", "Nintendo", 30, 0x8c2832),
    ("arcade", "Arcade", "FBNeo", 64, 0x82287a),
    ("tools", "Tools", "Programs on the card", 4, 0x8c3c1e),
];

struct Home {
    page: Page,
    last: Rc<Canvas>,
}

impl Home {
    fn new() -> Home {
        let items = SYSTEMS
            .iter()
            .map(|(k, name, _, n, acc)| Item::new(k, name, Control::Action).icon(k).sub(&format!("{n} GAMES")).accent(*acc))
            .collect();
        let page = Page::new("aArkOS", Layout::Carousel { action: "OPEN".into() }, items)
            .hint("X", "Resume", Side::Left)
            .hint("START", "Settings", Side::Centre)
            .hint("A", "Open", Side::Right);
        Home { page, last: Rc::new(cover(1, 20, 20)) }
    }
}

impl Screen<App> for Home {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    fn info(&mut self, sel: usize) -> Info {
        let (k, name, maker, n, _) = SYSTEMS[sel];
        Info {
            kicker: maker.to_uppercase(),
            title: name.into(),
            line: format!("{n} games   5 played   8h 15m"),
            art: Art::Icon(ui::pocket::art::Icon::named(k)),
            card: Some(Card {
                kicker: "LAST PLAYED".into(),
                title: "Metroid Fusion".into(),
                right: "today 21:40".into(),
                image: Some(self.last.clone()),
            }),
            ..Info::default()
        }
    }
    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<App> {
        match o {
            Outcome::Activate(_) => Response::Push(Box::new(Games::new())),
            _ => Response::None,
        }
    }
}

// --- a system's games ----------------------------------------------------------------

const GAMES: [&str; 8] = [
    "Advance Wars",
    "Golden Sun",
    "Kirby - Nightmare in Dream Land",
    "Mario Kart - Super Circuit",
    "Metroid Fusion",
    "Pokemon - Emerald Version",
    "Wario Land 4",
    "Zelda - The Minish Cap",
];

struct Games {
    page: Page,
}

impl Games {
    fn new() -> Games {
        let items = GAMES
            .iter()
            .enumerate()
            .map(|(i, g)| Item::new(&i.to_string(), g, if i == 4 || i == 6 { Control::Mark } else { Control::Action }).accent(0x5a3cb4))
            .collect();
        let page = Page::new("Game Boy Advance", Layout::List { info_h: 98 }, items)
            .hint("B", "Back", Side::Left)
            .hint("Y", "Favourite", Side::Centre)
            .hint("A", "Play", Side::Right);
        Games { page }
    }
}

impl Screen<App> for Games {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    fn info(&mut self, sel: usize) -> Info {
        let mut art = cover(1, 64, 64);
        ui::pocket::art::icon(&mut art, 4, 36, &ui::pocket::art::Icon::named("gba"));
        Info {
            kicker: "GAME BOY ADVANCE".into(),
            title: GAMES[sel].into(),
            line: "Played 3h 20m".into(),
            details: vec!["Last played  today 21:40".into(), "Saves  3 slots, newest slot 3".into()],
            foot: "metroid_fusion.gba   8.0 MB".into(),
            art: Art::Image(Rc::new(art)),
            ..Info::default()
        }
    }
    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<App> {
        match o {
            Outcome::Back => Response::Pop,
            _ => Response::None,
        }
    }
}

// --- Settings: the built-in groups are a provider ----------------------------------------

struct SystemSettings {
    brightness: i32,
}

const GROUPS: [(&str, &str, &str, &str, &str); 6] = [
    ("display", "Display", "brightness, font", "4 settings", "Brightness, Screen off after, Dim before screen off, Font."),
    ("sound", "Sound", "volume, speaker", "3 settings", "Volume, Headphones, Menu sounds."),
    ("system", "System", "speed, sleep", "5 settings", "Performance, Sleep after, Power key, Date and time, Overlay."),
    ("emulation", "Emulation", "RetroArch", "2 settings", "RetroArch settings, Reset RetroArch settings."),
    ("network", "Network", "Wi-Fi", "2 settings", "Wi-Fi network, Wi-Fi on or off."),
    ("about", "About", "aArkOS 8cb823d", "7 details", "Version, Kernel, Games card, Battery, Memory, Temperature."),
];

impl Provider for SystemSettings {
    fn name(&self) -> &str {
        "system"
    }
    fn items(&mut self, s: &str) -> Vec<(i32, Item)> {
        match s {
            slot::SETTINGS => GROUPS
                .iter()
                .enumerate()
                .map(|(i, (k, n, sub, _, help))| (i as i32 * 10, Item::new(k, n, Control::Action).icon(k).sub(sub).help(help)))
                .collect(),
            "system/display" => {
                let opts = |v: &[&str], i| Control::Choice { options: v.iter().map(|s| s.to_string()).collect(), index: i };
                vec![
                    (0, Item::new("brightness", "Brightness", Control::Level { value: self.brightness, step: 10 })
                        .icon("display")
                        .help("How bright the screen is. FN + volume keys change it from anywhere, even in a game.")),
                    (1, Item::new("off", "Screen off after", opts(&["1 min", "5 min", "10 min", "Never"], 1))
                        .icon("sleep")
                        .help("With no button pressed for this long, the screen goes dark.")),
                    (2, Item::new("dim", "Dim before screen off", Control::Toggle(true)).icon("display")
                        .help("Half brightness a little before the screen goes dark.")),
                    (3, Item::new("font", "Font", opts(&["Pixel", "Smooth"], 0)).icon("about").help("The letters of the menus.")),
                    (4, Item::new("perf", "Performance overlay", opts(&["Off", "Simple", "Full"], 0)).icon("system")
                        .help("Speed, temperature and battery over the games.")),
                    (5, Item::new("colour", "Colour", opts(&["Warm", "Neutral", "Cool"], 0)).icon("display")
                        .help("The tint of the screen.")),
                    (6, Item::new("test", "Screen test", Control::Open(None)).icon("display").help("Colours and dead pixels.")),
                ]
            }
            _ => vec![],
        }
    }
    fn info(&mut self, s: &str, id: &str) -> Option<Info> {
        if s == slot::SETTINGS {
            let (k, n, _, count, help) = GROUPS.iter().find(|g| g.0 == id)?;
            return Some(Info {
                kicker: "SETTINGS".into(),
                title: n.to_string(),
                line: count.to_string(),
                body: help.to_string(),
                art: Art::Icon(ui::pocket::art::Icon::named(k)),
                ..Info::default()
            });
        }
        if s == "system/display" {
            let it = self.items(s).into_iter().map(|(_, i)| i).find(|i| i.id == id)?;
            return Some(Info {
                kicker: it.label.to_uppercase(),
                body: it.help.unwrap_or_default(),
                art: it.icon.map_or(Art::None, Art::Icon),
                ..Info::default()
            });
        }
        None
    }
    fn event(&mut self, s: &str, id: &str, ev: &Event) -> Reply {
        match (s, id, ev) {
            (slot::SETTINGS, "display", Event::Activate) => Reply::Open(ui::pocket::registry::PageSpec {
                id: "display".into(),
                title: "Display".into(),
                layout: Layout::List { info_h: 56 },
            }),
            ("system/display", "brightness", Event::Changed(Control::Level { value, .. })) => {
                self.brightness = *value;
                Reply::None
            }
            _ => Reply::None,
        }
    }
}

// --- the game menu ---------------------------------------------------------------------------

struct GameMenu {
    page: Page,
    thumb: Canvas,
}

impl GameMenu {
    fn new() -> GameMenu {
        let items = [("resume", "Resume"), ("save", "Save"), ("load", "Load"), ("settings", "Options"), ("restart", "Restart"), ("quit", "Quit game")]
            .iter()
            .map(|(k, n)| Item::new(k, n, Control::Action).icon(k))
            .collect();
        let page = Page::new("Metroid Fusion", Layout::Grid { cols: 3 }, items)
            .hint("B", "Back to game", Side::Left)
            .hint("A", "Save in slot 3", Side::Right);
        let mut thumb = Canvas::new(80, 60);
        thumb.blit_scaled(&game_frame(), 0, 0, 80, 60);
        GameMenu { page, thumb }
    }
}

impl Screen<App> for GameMenu {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    /// the save slot: its picture, the slot choice, the levels
    fn draw_info(&mut self, c: &mut Canvas, _sel: usize, _r: (i32, i32, i32, i32)) -> bool {
        paint::framed_image(c, 18, 28, 80, 60, &self.thumb);
        let x = 110;
        parts::text(c, x, 26, "SAVE SLOT", LAVENDER, Face::Small, None);
        parts::choice(c, x + 80, 35, "Slot 3", false);
        parts::label(c, x, 50, "Saved today 21:40", SNOW);
        parts::label(c, x, 62, "Playing for 42 min", GOLD);
        parts::dots_row(c, x, 77, 5, 2);
        parts::text(c, 214, 26, "VOLUME", LAVENDER, Face::Small, None);
        parts::segments(c, 214, 35, 60, 14, false);
        parts::text(c, 214, 50, "BRIGHTNESS", LAVENDER, Face::Small, None);
        parts::segments(c, 214, 59, 80, 14, false);
        true
    }
    fn event(&mut self, _: Outcome, _: &Cursor) -> Response<App> {
        Response::None
    }
}

// --- the power menu ------------------------------------------------------------------------------

struct Power {
    page: Page,
}

impl Power {
    fn new() -> Power {
        let items = [("sleep", "Sleep"), ("restart", "Restart"), ("power", "Power off")]
            .iter()
            .map(|(k, n)| Item::new(k, n, Control::Action).icon(k))
            .collect();
        let mut page = Page::new("Power", Layout::Dialog { cols: 4 }, items).hint("B", "Cancel", Side::Centre);
        page.note = Some("Hold POWER to open this menu anywhere".into());
        Power { page }
    }
}

impl Screen<App> for Power {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<App> {
        match o {
            Outcome::Back => Response::Pop,
            _ => Response::None,
        }
    }
}

// --- writing -------------------------------------------------------------------------------------

fn save(dir: &str, name: &str, logical: &Canvas) {
    let mut out = Canvas::new(2 * W, 2 * H);
    paint::present(logical, &mut out);
    let path = format!("{dir}/{name}.png");
    save_png(&out, &path).unwrap_or_else(|e| panic!("{path}: {e}"));
    println!("{path}");
}

fn shot(ui: &mut Ui<App>, dir: &str, name: &str) {
    let mut c = canvas();
    ui.draw(&mut c, &status());
    save(dir, name, &c);
}

fn press(ui: &mut Ui<App>, keys: &[Key]) {
    for k in keys {
        ui.key(*k);
    }
}

fn wav(path: &str, pcm: &[u8]) {
    let mut out = Vec::new();
    let n = pcm.len() as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + n).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&44100u32.to_le_bytes());
    out.extend_from_slice(&(44100u32 * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(pcm);
    std::fs::write(path, out).unwrap();
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "pocket-out".into());
    std::fs::create_dir_all(format!("{dir}/sounds")).unwrap();
    let bg = paint::background();
    let quiet = || Sounds::new(false);

    // 01 Home on the Game Boy Advance, 02 its games on Metroid Fusion
    let mut ui: Ui<App> = Ui::new(Box::new(Home::new()), bg.clone(), quiet());
    press(&mut ui, &[Key::Right, Key::Right]);
    shot(&mut ui, &dir, "01-home");
    press(&mut ui, &[Key::A, Key::Down, Key::Down, Key::Down, Key::Down]);
    shot(&mut ui, &dir, "02-games");

    // 03 Settings (the registry's slot), 04 Display
    let reg = Registry::new();
    reg.borrow_mut().register(Box::new(SystemSettings { brightness: 80 }));
    let settings = SlotScreen::new(reg.clone(), slot::SETTINGS, "Settings", Layout::Grid { cols: 3 });
    let mut ui: Ui<App> = Ui::new(Box::new(settings), bg.clone(), quiet());
    ui.top().page_mut().hints[0].label = "Close".into();
    shot(&mut ui, &dir, "03-settings");
    press(&mut ui, &[Key::A]);
    ui.top().page_mut().hints[1] = parts::Hint::new("<>", "Change", Side::Right);
    shot(&mut ui, &dir, "04-settings-display");

    // 05 the game menu over a game
    let game = game_frame();
    let mut dim = game.clone();
    paint::veil(&mut dim, 0, 0, W, H, NIGHT, 150);
    let mut ui: Ui<App> = Ui::new(Box::new(GameMenu::new()), dim, quiet());
    press(&mut ui, &[Key::Right]);
    // the panel of the game menu is tinted with the system's colour
    ui.top().page_mut().items.iter_mut().for_each(|i| i.accent = Some(0x5a3cb4));
    shot(&mut ui, &dir, "05-game-menu");

    // 06 Power over Home
    let mut ui: Ui<App> = Ui::new(Box::new(Home::new()), bg.clone(), quiet());
    press(&mut ui, &[Key::Right, Key::Right]);
    ui.push(Box::new(Power::new()));
    press(&mut ui, &[Key::Right, Key::Right]);
    shot(&mut ui, &dir, "06-power");

    // 07 the volume pop-up and a toast over a game
    let mut c = game.clone();
    parts::osd(&mut c, "Volume", 60);
    parts::toast(&mut c, "Saved in slot 3", GOLD);
    save(&dir, "07-volume", &c);

    // 08 the kit: the font, every icon, the parts
    let mut c = canvas();
    c.clear(0x101a3c);
    paint::dots(&mut c, -4, -4, W + 8, H + 8, |_| LAKE);
    parts::text(&mut c, 6, 4, "aArkOS pocket kit", PEACH, Face::Bold, Some(SHADOW));
    parts::text(&mut c, 6, 17, "Regular: The quick brown fox jumps 0123456789", SNOW, Face::Regular, None);
    parts::text(&mut c, 6, 28, "Bold: Game Boy Advance 21:47 82%", SNOW, Face::Bold, None);
    parts::text(&mut c, 6, 40, "SMALL: GAMES PLAYED TIME 0123456789", LAVENDER, Face::Small, None);
    for (i, d) in ui::pocket::art::ICONS.iter().enumerate() {
        let (x, y) = (6 + (i as i32 % 12) * 26, 50 + (i as i32 / 12) * 26);
        ui::pocket::art::icon(&mut c, x, y, &ui::pocket::art::Icon::Named(d.name));
    }
    let y = 50 + ui::pocket::art::ICONS.len().div_ceil(12) as i32 * 26 + 2;
    let gba = ui::pocket::art::Icon::named("gba");
    let snes = ui::pocket::art::Icon::named("snes");
    parts::tile(&mut c, 6, y, 34, 34, Some(&gba), Default::default(), false, None);
    parts::tile(&mut c, 44, y, 34, 34, Some(&snes), Default::default(), true, None);
    parts::pill(&mut c, 84, y, "A", "Open");
    parts::pill(&mut c, 134, y, "SELECT", "Search");
    parts::toggle(&mut c, 84, y + 20, true, false);
    parts::toggle(&mut c, 108, y + 20, false, false);
    parts::segments(&mut c, 132, y + 21, 70, 10, false);
    parts::row(&mut c, 6, y + 40, 150, "A row", &parts::Value::Text("value"), false);
    parts::row(&mut c, 162, y + 40, 152, "Selected row", &parts::Value::Choice("5 min"), true);
    save(&dir, "08-kit", &c);

    for (name, s) in [
        ("move", Sound::Move),
        ("select", Sound::Select),
        ("back", Sound::Back),
        ("change", Sound::Change),
        ("error", Sound::Error),
        ("launch", Sound::Launch),
    ] {
        let p = format!("{dir}/sounds/{name}.wav");
        wav(&p, &sound::synth(s));
        println!("{p}");
    }
}

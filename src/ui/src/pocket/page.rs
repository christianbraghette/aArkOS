// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages: what a screen holds, how the buttons move on it, how it is drawn.
//!
//! A [`Page`] is data: a title, a [`Layout`] and its [`Item`]s, each with a
//! [`Control`]. Every screen of aArkOS (and of a plugin) is a page, so they
//! all look and behave the same:
//!
//!   Carousel  the home row: LEFT/RIGHT (and L1/R1) move, the information
//!             panel above shows the selected item
//!   List      rows: UP/DOWN move (wrapping), L1/R1 a page; LEFT/RIGHT
//!             change a choice, a level or a switch
//!   Grid      tiles in columns: the d-pad moves in two directions
//!   Dialog    tiles in a box over the screen below, `cols` a row: the
//!             d-pad moves in two directions
//!   Keyboard  keys in rows (super::keyboard): the d-pad moves, wrapping
//!
//! A selects ([`Outcome::Activate`], or flips a switch / steps a choice:
//! [`Outcome::Changed`]); B goes back. Other buttons are handed to the
//! screen ([`Outcome::Key`]).
//!
//! A [`Screen`] gives its page and answers the outcomes; [`Ui`] keeps the
//! stack of open screens, routes the buttons, plays their sounds
//! ([`super::sound`]) and draws the top one. Nothing is drawn unless a
//! button was pressed or the screen asked for it: no animation, no CPU
//! when idle.

use std::rc::Rc;

use crate::draw::Canvas;
use crate::theme::*;

use super::art::{self, Face, Icon};
use super::paint::{framed_image, Frame};
use super::parts::{self, Hint, Side, Status, TileText, Value};
use super::sound::{Sound, Sounds};
use super::{H, W};

// --- the model ---------------------------------------------------------------------

/// The control of an item: what it shows and what LEFT/RIGHT/A do
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// A runs it
    Action,
    /// A runs it, "›": it opens a page (with a value before the arrow)
    Open(Option<String>),
    /// LEFT/RIGHT (and A) step through the options
    Choice { options: Vec<String>, index: usize },
    /// LEFT/RIGHT/A flip it
    Toggle(bool),
    /// LEFT/RIGHT change it by `step` (0-100)
    Level { value: i32, step: i32 },
    /// a value only shown (About)
    Info(String),
    /// A runs it; a detail shown at the right (the system of a game)
    Detail(String),
    /// a dot after the label (favourite, has saves); A runs it
    Mark,
}

/// One thing on a page: a row, a tile, a carousel entry
#[derive(Clone)]
pub struct Item {
    /// unique on its page; plugin items are "<plugin>:<id>"
    pub id: String,
    pub label: String,
    /// a small line under the label on tiles, the bubble's second line
    pub sub: Option<String>,
    pub icon: Option<Icon>,
    pub control: Control,
    /// what the information panel says about it
    pub help: Option<String>,
    /// tints the information panel while it is selected
    pub accent: Option<u32>,
}

impl Item {
    pub fn new(id: &str, label: &str, control: Control) -> Item {
        Item {
            id: id.into(),
            label: label.into(),
            sub: None,
            icon: None,
            control,
            help: None,
            accent: None,
        }
    }
    pub fn icon(mut self, name: &str) -> Item {
        self.icon = Some(Icon::named(name));
        self
    }
    pub fn sub(mut self, s: &str) -> Item {
        self.sub = Some(s.into());
        self
    }
    pub fn help(mut self, s: &str) -> Item {
        self.help = Some(s.into());
        self
    }
    pub fn accent(mut self, a: u32) -> Item {
        self.accent = Some(a);
        self
    }

    /// The value shown at the right of a row
    pub fn value(&self) -> Value<'_> {
        match &self.control {
            Control::Action => Value::None,
            Control::Open(v) => Value::Arrow(v.as_deref()),
            Control::Choice { options, index } => Value::Choice(options.get(*index).map_or("", |s| s)),
            Control::Toggle(on) => Value::Toggle(*on),
            Control::Level { value, .. } => Value::Level(*value),
            Control::Info(t) | Control::Detail(t) => Value::Text(t),
            Control::Mark => Value::Mark,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    /// `action` is written on the selected tile's lip ("OPEN")
    Carousel { action: String },
    /// `info_h`: height of the information panel above the rows
    List { info_h: i32 },
    Grid { cols: usize },
    /// tiles in a box over the screen below, `cols` a row
    Dialog { cols: usize },
    /// the keys of [`super::keyboard`] under a text field (the screen's
    /// [`Screen::draw_info`])
    Keyboard,
}

impl Layout {
    /// In a box over the screen below: no status bar, no hint row
    pub fn boxed(&self) -> bool {
        matches!(self, Layout::Dialog { .. })
    }
}

/// What the information panel shows for the selected item
#[derive(Clone, Default)]
pub struct Info {
    /// small capitals above the title
    pub kicker: String,
    pub title: String,
    /// one line in GOLD under the title (numbers, good news)
    pub line: String,
    /// text wrapped to the panel
    pub body: String,
    /// short lines next to a picture (details of a game)
    pub details: Vec<String>,
    /// small capitals at the bottom (a file name)
    pub foot: String,
    pub art: Art,
    /// a card at the bottom of the carousel panel (the last game played)
    pub card: Option<Card>,
    /// tint of the panel (else the item's, else INDIGO)
    pub accent: Option<u32>,
}

#[derive(Clone, Default)]
pub enum Art {
    #[default]
    None,
    Icon(Icon),
    /// box art, a save state thumbnail
    Image(Rc<Canvas>),
}

#[derive(Clone, Default)]
pub struct Card {
    pub kicker: String,
    pub title: String,
    pub right: String,
    pub image: Option<Rc<Canvas>>,
}

pub struct Page {
    /// in the tab of the top row (a dialog: its own title)
    pub title: String,
    pub layout: Layout,
    pub items: Vec<Item>,
    /// the hints along the bottom (a dialog: its cancel hint)
    pub hints: Vec<Hint>,
    /// a line of small text in a dialog, under the tiles
    pub note: Option<String>,
}

impl Page {
    pub fn new(title: &str, layout: Layout, items: Vec<Item>) -> Page {
        Page { title: title.into(), layout, items, hints: Vec::new(), note: None }
    }
    pub fn hint(mut self, key: &str, label: &str, side: Side) -> Page {
        self.hints.push(Hint::new(key, label, side));
        self
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }
}

// --- the buttons --------------------------------------------------------------------

/// The buttons a page knows
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    L1,
    R1,
    L2,
    R2,
    Start,
    Select,
}

impl Key {
    /// From an input event code (ui::input), None for the others
    pub fn from_code(code: u16) -> Option<Key> {
        use crate::input::*;
        Some(match code {
            BTN_UP => Key::Up,
            BTN_DOWN => Key::Down,
            BTN_LEFT => Key::Left,
            BTN_RIGHT => Key::Right,
            BTN_A => Key::A,
            BTN_B => Key::B,
            BTN_X => Key::X,
            BTN_Y => Key::Y,
            BTN_L1 => Key::L1,
            BTN_R1 => Key::R1,
            BTN_L2 => Key::L2,
            BTN_R2 => Key::R2,
            BTN_START => Key::Start,
            BTN_SELECT => Key::Select,
            _ => return None,
        })
    }

    /// From a name (previews, tests): up, down, left, right, a, b, x, y,
    /// l1, r1, l2, r2, start, select
    pub fn from_name(s: &str) -> Option<Key> {
        Some(match s {
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "a" => Key::A,
            "b" => Key::B,
            "x" => Key::X,
            "y" => Key::Y,
            "l1" => Key::L1,
            "r1" => Key::R1,
            "l2" => Key::L2,
            "r2" => Key::R2,
            "start" => Key::Start,
            "select" => Key::Select,
            _ => return None,
        })
    }
}

/// Where the cursor is on a page
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub sel: usize,
    /// first row shown (lists, grids)
    pub top: usize,
}

/// What a button did on a page
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// nothing changed
    None,
    /// the cursor moved: redraw
    Moved,
    /// A on the item `id` (an action, an "open")
    Activate(String),
    /// the item's control has a new value (already stored in the page)
    Changed(String, Control),
    Back,
    /// a button the page doesn't use, with the selected item's id
    Key(Key, Option<String>),
}

/// Rows of a list that fit, and tiles rows of a grid that fit
pub fn list_rows(info_h: i32) -> usize {
    ((list_well(info_h).3 - 10) / ROW_STEP) as usize
}
pub const ROW_STEP: i32 = 17;
pub const GRID_TOP: i32 = 108;
pub const GRID_ROWS: usize = 2;

/// The box the rows of a list are in: x, y, w, h
pub fn list_well(info_h: i32) -> (i32, i32, i32, i32) {
    let y = 17 + info_h + 6;
    (8, y, W - 16, 217 - y)
}

/// Move on `page` for `key`; changes of controls are stored in the page
pub fn navigate(page: &mut Page, cur: &mut Cursor, key: Key) -> Outcome {
    let n = page.items.len();
    if n == 0 {
        return match key {
            Key::B => Outcome::Back,
            k => Outcome::Key(k, None),
        };
    }
    cur.sel = cur.sel.min(n - 1);
    let before = *cur;
    let id = page.items[cur.sel].id.clone();
    let layout = page.layout.clone();
    let horizontal = matches!(layout, Layout::Carousel { .. } | Layout::Dialog { .. });
    match (key, &layout) {
        (Key::B, _) => return Outcome::Back,
        (Key::A, _) => return activate(page, cur.sel),
        // a control in a list takes LEFT/RIGHT
        (Key::Left | Key::Right, Layout::List { .. }) => {
            if let Some(o) = change(page, cur.sel, key == Key::Right) {
                return o;
            }
            step(cur, n, if key == Key::Right { 1 } else { -1 } * list_rows_of(&layout) as i32, false);
        }
        (Key::Left, _) if horizontal => step(cur, n, -1, false),
        (Key::Right, _) if horizontal => step(cur, n, 1, false),
        (Key::L1, _) if horizontal => step(cur, n, -1, false),
        (Key::R1, _) if horizontal => step(cur, n, 1, false),
        (Key::Up, Layout::List { .. }) => step(cur, n, -1, true),
        (Key::Down, Layout::List { .. }) => step(cur, n, 1, true),
        (Key::L1, Layout::List { .. }) => step(cur, n, -(list_rows_of(&layout) as i32), false),
        (Key::R1, Layout::List { .. }) => step(cur, n, list_rows_of(&layout) as i32, false),
        (Key::Up, Layout::Keyboard) => cur.sel = super::keyboard::key_move(cur.sel, 1, 0),
        (Key::Down, Layout::Keyboard) => cur.sel = super::keyboard::key_move(cur.sel, -1, 0),
        (Key::Left, Layout::Keyboard) => cur.sel = super::keyboard::key_move(cur.sel, 0, -1),
        (Key::Right, Layout::Keyboard) => cur.sel = super::keyboard::key_move(cur.sel, 0, 1),
        (Key::Left, Layout::Grid { .. }) => step(cur, n, -1, false),
        (Key::Right, Layout::Grid { .. }) => step(cur, n, 1, false),
        (Key::Up, Layout::Grid { cols } | Layout::Dialog { cols }) => {
            if cur.sel >= *cols {
                cur.sel -= cols;
            }
        }
        (Key::Down, Layout::Grid { cols } | Layout::Dialog { cols }) => {
            if cur.sel + cols < n {
                cur.sel += cols;
            } else if cur.sel / cols < (n - 1) / cols {
                cur.sel = n - 1; // the last row is short
            }
        }
        (k, _) => return Outcome::Key(k, Some(id)),
    }
    scroll(&layout, cur, n);
    if *cur == before {
        Outcome::None
    } else {
        Outcome::Moved
    }
}

fn list_rows_of(l: &Layout) -> usize {
    match l {
        Layout::List { info_h } => list_rows(*info_h),
        _ => 1,
    }
}

/// Move the selection by `d`; `wrap`: past an end to the other
fn step(cur: &mut Cursor, n: usize, d: i32, wrap: bool) {
    let s = cur.sel as i32 + d;
    cur.sel = if wrap && d.abs() == 1 {
        s.rem_euclid(n as i32) as usize
    } else {
        s.clamp(0, n as i32 - 1) as usize
    };
}

/// Keep the selection among the rows shown
pub fn scroll(layout: &Layout, cur: &mut Cursor, n: usize) {
    let (visible, unit) = match layout {
        Layout::List { info_h } => (list_rows(*info_h), 1),
        Layout::Grid { cols } => (GRID_ROWS, *cols),
        _ => return,
    };
    let row = cur.sel / unit;
    let rows = n.div_ceil(unit);
    if row < cur.top {
        cur.top = row;
    } else if row >= cur.top + visible {
        cur.top = row + 1 - visible;
    }
    cur.top = cur.top.min(rows.saturating_sub(visible));
}

/// A on item `i`
fn activate(page: &mut Page, i: usize) -> Outcome {
    let it = &mut page.items[i];
    match &mut it.control {
        Control::Toggle(on) => {
            *on = !*on;
            Outcome::Changed(it.id.clone(), it.control.clone())
        }
        Control::Choice { .. } => change(page, i, true).unwrap_or(Outcome::None),
        Control::Info(_) => Outcome::None,
        _ => Outcome::Activate(it.id.clone()),
    }
}

/// LEFT/RIGHT on item `i`: Some if it has a value to change
fn change(page: &mut Page, i: usize, up: bool) -> Option<Outcome> {
    let it = &mut page.items[i];
    match &mut it.control {
        Control::Choice { options, index } => {
            let n = options.len().max(1);
            *index = if up { (*index + 1) % n } else { (*index + n - 1) % n };
        }
        Control::Toggle(on) => *on = up,
        Control::Level { value, step } => {
            let v = (*value + if up { *step } else { -*step }).clamp(0, 100);
            if v == *value {
                return Some(Outcome::None);
            }
            *value = v;
        }
        _ => return None,
    }
    Some(Outcome::Changed(it.id.clone(), it.control.clone()))
}

// --- screens ----------------------------------------------------------------------------

/// What a screen answers to an outcome
pub enum Response<A> {
    None,
    /// something changed: redraw
    Redraw,
    /// open a screen over this one
    Push(Box<dyn Screen<A>>),
    /// close this screen
    Pop,
    /// close this screen, then this answer as the one below's (a keyboard
    /// hands its text over)
    PopThen(Box<Response<A>>),
    /// a message at the bottom (GOLD good news, SUNSET an error) until the
    /// next button
    Toast(String, u32),
    /// move the cursor to this item (a jump: by letter, to the start)
    Select(usize),
    /// for the program: launch a game, close the menu, power off...
    App(A),
}

/// A screen: its page, its information panel, its answers. `A` is what it
/// can ask of the program ([`Response::App`]).
pub trait Screen<A> {
    fn page(&self) -> &Page;
    fn page_mut(&mut self) -> &mut Page;

    /// The information panel for item `sel`; by default its icon, label
    /// and help
    fn info(&mut self, sel: usize) -> Info {
        let Some(it) = self.page().items.get(sel) else { return Info::default() };
        Info {
            title: it.label.clone(),
            body: it.help.clone().unwrap_or_default(),
            art: it.icon.clone().map_or(Art::None, Art::Icon),
            accent: it.accent,
            ..Info::default()
        }
    }

    /// Draw the information panel itself (inside x,y,w,h, the panel frame
    /// is already there); false: draw [`Screen::info`] the usual way
    fn draw_info(&mut self, _c: &mut Canvas, _sel: usize, _rect: (i32, i32, i32, i32)) -> bool {
        false
    }

    fn event(&mut self, o: Outcome, cur: &Cursor) -> Response<A>;

    /// A name for where this screen is, to come back to it after a restart
    /// ([`Ui::path`]); None: not worth remembering
    fn state_id(&self) -> Option<String> {
        None
    }

    /// Called by the program now and then (about once a second while a
    /// menu is open) for screens that show changing values; true: redraw
    fn tick(&mut self) -> bool {
        false
    }

    /// Shown again: the screen over it closed (its items may be stale)
    fn shown(&mut self) {}
}

/// One open screen, for remembering where we are
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: String,
    pub sel: usize,
    /// the label of the selected item, to find it again if the list changed
    pub label: String,
}

/// The open screens, the buttons, the sounds, the drawing
pub struct Ui<A> {
    stack: Vec<(Box<dyn Screen<A>>, Cursor)>,
    /// behind everything: the background, or a dimmed game
    pub backdrop: Canvas,
    toast: Option<(String, u32)>,
    pub sounds: Sounds,
    /// the root screen asked to close (B on it): the program decides
    left: bool,
}

impl<A> Ui<A> {
    pub fn new(root: Box<dyn Screen<A>>, backdrop: Canvas, sounds: Sounds) -> Ui<A> {
        Ui { stack: vec![(root, Cursor::default())], backdrop, toast: None, sounds, left: false }
    }

    /// The root screen answered B with [`Response::Pop`] (a menu closes);
    /// cleared by reading it
    pub fn left_root(&mut self) -> bool {
        std::mem::take(&mut self.left)
    }

    /// The top screen's [`Screen::tick`]; true: redraw
    pub fn tick(&mut self) -> bool {
        self.top().tick()
    }

    /// Play a sound (the program's own: Launch)
    pub fn play(&self, s: Sound) {
        self.sounds.play(s);
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn top(&mut self) -> &mut dyn Screen<A> {
        &mut *self.stack.last_mut().expect("a root screen").0
    }

    pub fn cursor(&mut self) -> &mut Cursor {
        &mut self.stack.last_mut().expect("a root screen").1
    }

    pub fn push(&mut self, s: Box<dyn Screen<A>>) {
        self.stack.push((s, Cursor::default()));
    }

    /// Select item `i` of the top screen (clamped), the rows scrolled so it
    /// is shown; `centre`: in the middle of the list when it can be
    pub fn select(&mut self, i: usize, centre: bool) {
        let (s, cur) = self.stack.last_mut().expect("a root screen");
        let p = s.page();
        let n = p.items.len();
        cur.sel = i.min(n.saturating_sub(1));
        if centre {
            if let Layout::List { info_h } = p.layout {
                cur.top = cur.sel.saturating_sub(list_rows(info_h) / 2);
            }
        }
        if n > 0 {
            scroll(&p.layout, cur, n);
        }
    }

    /// The remembered places of the open screens, from the root up
    pub fn path(&self) -> Vec<Place> {
        self.stack
            .iter()
            .filter_map(|(s, cur)| {
                let id = s.state_id()?;
                let label = s.page().items.get(cur.sel).map_or_else(String::new, |i| i.label.clone());
                Some(Place { id, sel: cur.sel, label })
            })
            .collect()
    }

    /// Close the top screen (never the root); false if it was the root
    pub fn pop(&mut self) -> bool {
        if self.stack.len() > 1 {
            self.stack.pop();
            true
        } else {
            false
        }
    }

    /// A button: returns (redraw?, what the program must do). The sound of
    /// what happened is played here.
    pub fn key(&mut self, k: Key) -> (bool, Option<A>) {
        let had_toast = self.toast.take().is_some();
        let (screen, cur) = self.stack.last_mut().expect("a root screen");
        let o = navigate(screen.page_mut(), cur, k);
        let mut sound = match &o {
            Outcome::Moved => Some(Sound::Move),
            Outcome::Changed(..) => Some(Sound::Change),
            Outcome::Activate(_) => Some(Sound::Select),
            _ => None,
        };
        let moved = matches!(o, Outcome::Moved);
        let r = match o {
            Outcome::None => return (had_toast, None),
            o => screen.event(o, &cur.clone()),
        };
        let mut redraw = had_toast || moved;
        let mut app = None;
        self.respond(r, &mut sound, &mut redraw, &mut app);
        if let Some(s) = sound {
            self.sounds.play(s);
        }
        (redraw, app)
    }

    /// Do what the top screen answered
    fn respond(&mut self, r: Response<A>, sound: &mut Option<Sound>, redraw: &mut bool, app: &mut Option<A>) {
        match r {
            Response::None => {}
            Response::Redraw => *redraw = true,
            Response::Push(s) => {
                self.push(s);
                *sound = Some(Sound::Select);
                *redraw = true;
            }
            Response::Pop => {
                *sound = Some(Sound::Back);
                if self.pop() {
                    self.top().shown();
                    *redraw = true;
                } else {
                    self.left = true;
                }
            }
            Response::PopThen(then) => {
                *sound = Some(Sound::Select);
                if self.pop() {
                    self.top().shown();
                    *redraw = true;
                    self.respond(*then, sound, redraw, app);
                } else {
                    self.left = true;
                }
            }
            Response::Toast(m, c) => {
                if c == SUNSET {
                    *sound = Some(Sound::Error);
                }
                self.toast = Some((m, c));
                *redraw = true;
            }
            Response::Select(i) => {
                self.select(i, false);
                *sound = Some(Sound::Move);
                *redraw = true;
            }
            // the program plays its own (Launch) if it wants one
            Response::App(a) => {
                *sound = None;
                *app = Some(a);
            }
        }
    }

    pub fn toast(&mut self, msg: &str, col: u32) {
        self.toast = Some((msg.into(), col));
    }

    /// Draw the top screen into the 320x240 canvas
    pub fn draw(&mut self, c: &mut Canvas, st: &Status) {
        let n = self.stack.len();
        draw_at(&mut self.stack, n - 1, &self.backdrop, c, st);
        if let Some((m, col)) = &self.toast {
            parts::toast(c, m, *col);
        }
    }
}

fn draw_at<A>(stack: &mut [(Box<dyn Screen<A>>, Cursor)], i: usize, back: &Canvas, c: &mut Canvas, st: &Status) {
    if stack[i].0.page().layout.boxed() && i > 0 {
        draw_at(stack, i - 1, back, c, st);
        // keeps the coverage right on a transparent layer (a plane)
        c.fill_blend(0, 0, W, H, NIGHT, 170);
    } else {
        c.copy_from(back);
    }
    let (screen, cur) = &mut stack[i];
    draw_page(c, &mut **screen, cur, st);
}

/// Draw a page (not its backdrop)
pub fn draw_page<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, st: &Status) {
    let layout = s.page().layout.clone();
    let full = !layout.boxed();
    if full {
        let title = s.page().title.clone();
        parts::status_bar(c, &title, st);
    }
    match layout {
        Layout::Carousel { action } => carousel(c, s, cur, &action),
        Layout::List { info_h } => list(c, s, cur, info_h),
        Layout::Grid { cols } => grid(c, s, cur, cols),
        Layout::Dialog { cols } => dialog(c, s, cur, cols),
        Layout::Keyboard => {
            info_panel(c, s, cur, super::keyboard::KEYS_TOP - 17 - 6, false);
            super::keyboard::draw_keys(c, s.page(), cur.sel);
        }
    }
    if full {
        parts::hints(c, &s.page().hints);
    }
}

/// The information panel at the top, `h` high
fn info_panel<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, h: i32, home: bool) {
    let info = s.info(cur.sel);
    let item_accent = s.page().items.get(cur.sel).and_then(|i| i.accent);
    let accent = info.accent.or(item_accent).unwrap_or(INDIGO);
    let (x, y, w) = (8, 17, W - 16);
    parts::panel(c, x, y, w, h, accent);
    if s.draw_info(c, cur.sel, (x, y, w, h)) {
        return;
    }
    if home {
        home_info(c, &info);
    } else {
        page_info(c, &info, h);
    }
}

/// The carousel's panel: icon tile, kicker, title, GOLD line, card
fn home_info(c: &mut Canvas, i: &Info) {
    if let Art::Icon(ic) = &i.art {
        parts::tile(c, 18, 25, 36, 34, Some(ic), TileText::default(), false, Some(30));
    }
    parts::text(c, 64, 26, &i.kicker, LAVENDER, Face::Small, None);
    parts::text(c, 64, 34, &i.title, PEACH, Face::Bold, Some(SHADOW));
    parts::label(c, 64, 46, &i.line, GOLD);
    if i.card.is_none() {
        // a message instead (no games on the card)
        for (j, l) in art::wrap(&i.body, W - 36, Face::Regular).iter().enumerate().take(3) {
            parts::label(c, 18, 66 + j as i32 * 11, l, SNOW);
        }
    }
    if let Some(card) = &i.card {
        Frame::new(parts::tile_fill(65, 24), LAVENDER).lip(INDIGO_LIP).radius(2).gloss(LAVENDER).draw(c, 18, 65, W - 36, 28);
        let tx = match &card.image {
            Some(img) => {
                framed_image(c, 22, 68, 20, 20, img);
                48
            }
            None => 26,
        };
        let rw = art::width(Face::Regular, &card.right);
        parts::text(c, tx, 69, &card.kicker, LAVENDER, Face::Small, None);
        let room = W - 24 - tx - if rw > 0 { rw + 10 } else { 0 };
        parts::text(c, tx, 77, &art::fit(&card.title, room, Face::Bold), SNOW, Face::Bold, None);
        parts::text_r(c, W - 24, 77, &card.right, LAVENDER, Face::Regular, None);
    }
}

/// The panel of lists and grids: art on the left, words on the right
fn page_info(c: &mut Canvas, i: &Info, h: i32) {
    let x = match &i.art {
        Art::None => 18,
        Art::Icon(ic) => {
            parts::tile(c, 18, 26, 34, 34, Some(ic), TileText::default(), false, Some(31));
            62
        }
        Art::Image(img) => {
            let side = (h - 34).min(64);
            framed_image(c, 18, 26, side, side, img);
            18 + side + 12
        }
    };
    let right = W - 18;
    if i.title.is_empty() {
        // kicker and body only (help of a setting)
        parts::text(c, x, 26, &i.kicker, LAVENDER, Face::Small, None);
        for (j, l) in art::wrap(&i.body, right - x, Face::Regular).iter().enumerate().take(((h - 30) / 11) as usize) {
            parts::label(c, x, 35 + j as i32 * 11, l, SNOW);
        }
        return;
    }
    parts::text(c, x, 27, &i.kicker, LAVENDER, Face::Small, None);
    parts::text(c, x, 36, &art::fit(&i.title, right - x, Face::Bold), PEACH, Face::Bold, Some(SHADOW));
    if !i.line.is_empty() {
        parts::label(c, x, 49, &i.line, GOLD);
    }
    let mut y = 63;
    for d in &i.details {
        parts::label(c, x, y, &art::fit(d, right - x, Face::Regular), SNOW);
        y += 12;
    }
    if !i.body.is_empty() {
        let bx = if matches!(i.art, Art::Image(_)) { x } else { 18 };
        let top = if matches!(i.art, Art::Image(_)) { y } else { 68 };
        for (j, l) in art::wrap(&i.body, right - bx, Face::Regular).iter().enumerate() {
            let ly = top + j as i32 * 11;
            if ly + 9 > 17 + h - 6 {
                break;
            }
            parts::label(c, bx, ly, l, SNOW);
        }
    }
    if !i.foot.is_empty() {
        parts::text(c, 18, 17 + h - 17, &i.foot, LAVENDER, Face::Small, None);
    }
}

pub fn carousel<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, action: &str) {
    info_panel(c, s, cur, 84, true);
    let p = s.page();
    let n = p.items.len();
    if n == 0 {
        return;
    }
    let by = 107;
    if cur.sel > 0 {
        parts::badge(c, 8, by, "L");
        parts::label(c, 21, by, &p.items[cur.sel - 1].label, LAVENDER);
    }
    if cur.sel + 1 < n {
        parts::text_r(c, W - 21, by, &p.items[cur.sel + 1].label, LAVENDER, Face::Regular, Some(SHADOW));
        parts::badge(c, W - 17, by, "R");
    }
    let it = &p.items[cur.sel];
    let bw = (art::width(Face::Bold, &it.label) + 24).clamp(150, W - 40);
    parts::bubble(c, W / 2, 119, bw, 26, &it.label, it.sub.as_deref());
    let icons: Vec<Icon> = p.items.iter().map(|i| i.icon.clone().unwrap_or(Icon::named("cart"))).collect();
    parts::carousel(c, &icons, cur.sel, 160, action);
    parts::hscroll(c, 10, 214, W - 20, cur.sel, n);
}

fn list<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, info_h: i32) {
    info_panel(c, s, cur, info_h, false);
    let (x, y, w, h) = list_well(info_h);
    parts::well(c, x, y, w, h, LAVENDER);
    let p = s.page();
    let rows = list_rows(info_h);
    let n = p.items.len();
    let bar = n > rows;
    let rw = if bar { w - 18 } else { w - 8 };
    for (k, it) in p.items.iter().enumerate().skip(cur.top).take(rows) {
        let ry = y + 5 + (k - cur.top) as i32 * ROW_STEP;
        parts::row(c, x + 4, ry, rw, &it.label, &it.value(), k == cur.sel);
    }
    if bar {
        parts::vscroll(c, x + w - 11, y + 6, h - 12, cur.top, rows, n);
    }
}

fn grid<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, cols: usize) {
    info_panel(c, s, cur, 84, false);
    let p = s.page();
    let (gap, vgap, th) = (5, 6, 51);
    // more rows than shown: a scroll bar at the right says so
    let rows = p.items.len().div_ceil(cols.max(1));
    let bar = rows > GRID_ROWS;
    let right = if bar { 10 } else { 0 };
    let tw = (W - 16 - right - gap * (cols as i32 - 1)) / cols as i32;
    if bar {
        let h = GRID_ROWS as i32 * th + (GRID_ROWS as i32 - 1) * vgap;
        parts::vscroll(c, W - 13, GRID_TOP, h, cur.top, GRID_ROWS, rows);
    }
    for (k, it) in p.items.iter().enumerate().skip(cur.top * cols).take(GRID_ROWS * cols) {
        let r = (k / cols - cur.top) as i32;
        let tx = 8 + (k % cols) as i32 * (tw + gap);
        let ty = GRID_TOP + r * (th + vgap);
        let sub = it.sub.as_ref().map(|s| s.to_uppercase());
        let t = TileText { label: Some(&it.label), sub: sub.as_deref() };
        parts::tile(c, tx, ty, tw, th, it.icon.as_ref(), t, k == cur.sel, Some(ty + if sub.is_some() { 4 } else { 6 }));
    }
}

fn dialog<A>(c: &mut Canvas, s: &mut dyn Screen<A>, cur: &Cursor, cols: usize) {
    let p = s.page();
    let n = p.items.len().max(1);
    let cols = cols.clamp(1, n) as i32;
    let rows = (n as i32 + cols - 1) / cols;
    let (tw, th, gap) = (68, 58, 7);
    let dw = cols * tw + (cols - 1) * gap + 20;
    let tiles_h = rows * th + (rows - 1) * gap;
    let note_h = if p.note.is_some() { 12 } else { 0 };
    let dh = 22 + tiles_h + 9 + note_h + 21;
    let (dx, dy) = ((W - dw) / 2, (H - dh) / 2 - 6);
    Frame::new(NIGHT, SNOW).radius(4).dots(LAKE).draw(c, dx, dy, dw, dh);
    parts::text_c(c, W / 2, dy + 7, &p.title, PEACH, Face::Bold, Some(SHADOW));
    for (k, it) in p.items.iter().enumerate() {
        let (r, col) = (k as i32 / cols, k as i32 % cols);
        let (x, y) = (dx + 10 + col * (tw + gap), dy + 22 + r * (th + gap));
        let t = TileText { label: Some(&it.label), sub: None };
        parts::tile(c, x, y, tw, th, it.icon.as_ref(), t, k == cur.sel, Some(y + 8));
    }
    if let Some(note) = &p.note {
        parts::text_c(c, W / 2, dy + 22 + tiles_h + 9, note, LAVENDER, Face::Small, None);
    }
    if let Some(h) = p.hints.first() {
        let w = parts::pill_width(&h.key, &h.label);
        parts::pill(c, W / 2 - w / 2, dy + dh - 21, &h.key, &h.label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Page {
        let items = (0..n).map(|i| Item::new(&format!("r{i}"), &format!("Row {i}"), Control::Action)).collect();
        Page::new("Test", Layout::List { info_h: 56 }, items)
    }

    #[test]
    fn lists_wrap_and_scroll() {
        let mut p = rows(20);
        let mut c = Cursor::default();
        assert_eq!(navigate(&mut p, &mut c, Key::Up), Outcome::Moved);
        assert_eq!(c.sel, 19);
        let visible = list_rows(56);
        assert_eq!(c.top, 20 - visible);
        navigate(&mut p, &mut c, Key::Down);
        assert_eq!((c.sel, c.top), (0, 0));
        navigate(&mut p, &mut c, Key::R1);
        assert_eq!(c.sel, visible);
        assert_eq!(c.top, 1);
    }

    #[test]
    fn controls_change_in_place() {
        let mut p = rows(1);
        p.items.push(Item::new("lvl", "Level", Control::Level { value: 50, step: 10 }));
        p.items.push(Item::new("sw", "Switch", Control::Toggle(false)));
        let opts = vec!["a".to_string(), "b".to_string()];
        p.items.push(Item::new("ch", "Choice", Control::Choice { options: opts, index: 0 }));
        let mut c = Cursor { sel: 1, top: 0 };
        let o = navigate(&mut p, &mut c, Key::Right);
        assert_eq!(o, Outcome::Changed("lvl".into(), Control::Level { value: 60, step: 10 }));
        c.sel = 2;
        assert!(matches!(navigate(&mut p, &mut c, Key::A), Outcome::Changed(_, Control::Toggle(true))));
        c.sel = 3;
        navigate(&mut p, &mut c, Key::Left);
        assert_eq!(p.items[3].control, Control::Choice { options: vec!["a".into(), "b".into()], index: 1 });
        c.sel = 0;
        assert_eq!(navigate(&mut p, &mut c, Key::A), Outcome::Activate("r0".into()));
        assert_eq!(navigate(&mut p, &mut c, Key::X), Outcome::Key(Key::X, Some("r0".into())));
    }

    #[test]
    fn grids_move_in_two_directions() {
        let items = (0..5).map(|i| Item::new(&i.to_string(), "t", Control::Action)).collect();
        let mut p = Page::new("G", Layout::Grid { cols: 3 }, items);
        let mut c = Cursor { sel: 2, top: 0 };
        navigate(&mut p, &mut c, Key::Down);
        assert_eq!(c.sel, 4); // the short last row
        navigate(&mut p, &mut c, Key::Up);
        assert_eq!(c.sel, 1);
    }


    #[test]
    fn dialogs_move_in_two_directions() {
        // 0 1 / 2 3
        let items = (0..4).map(|i| Item::new(&i.to_string(), "t", Control::Action)).collect();
        let mut p = Page::new("D", Layout::Dialog { cols: 2 }, items);
        let mut c = Cursor::default();
        navigate(&mut p, &mut c, Key::Down);
        assert_eq!(c.sel, 2);
        navigate(&mut p, &mut c, Key::Right);
        assert_eq!(c.sel, 3);
        navigate(&mut p, &mut c, Key::Up);
        assert_eq!(c.sel, 1);
        navigate(&mut p, &mut c, Key::Up); // the top row
        assert_eq!(c.sel, 1);
        navigate(&mut p, &mut c, Key::Left);
        assert_eq!(c.sel, 0);
    }

    #[test]
    fn carousels_stop_at_the_ends() {
        let items = (0..3).map(|i| Item::new(&i.to_string(), "t", Control::Action)).collect();
        let mut p = Page::new("H", Layout::Carousel { action: "OPEN".into() }, items);
        let mut c = Cursor::default();
        assert_eq!(navigate(&mut p, &mut c, Key::Left), Outcome::None);
        assert_eq!(navigate(&mut p, &mut c, Key::R1), Outcome::Moved);
        assert_eq!(navigate(&mut p, &mut c, Key::B), Outcome::Back);
    }
}

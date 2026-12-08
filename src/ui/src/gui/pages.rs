// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages ([`crate::pocket::page`]) drawn by egui: the screens of the
//! system menu and of the plugins, unchanged, on a new front end, in the
//! pixel look of [`super::theme`].
//!
//! [`Pages`] keeps the stack of open screens as the pocket kit's `Ui` did
//! and answers them the same way; what changes is who draws and who moves
//! the cursor. Every item is an egui widget that takes the focus, egui-pad
//! moves the focus with the d-pad and presses the focused one with A, B is
//! egui-pad's Back. A row with a value (a choice, a level, a switch) keeps
//! LEFT/RIGHT for itself while it has the focus and changes the value, as
//! before. The other buttons (X, Y, START, SELECT...) go to the screen as
//! [`Outcome::Key`], with the focused item.
//!
//! What egui's focus does not do the pocket way is done here, in
//! [`Pages::button`]: a list wraps from its last row to the first, L1/R1
//! turn a page of rows, the keyboard and the carousel move as before.
//!
//! The screen is 320x240 points (the pocket kit's logical pixels) at two
//! pixels per point; everything is placed where the pocket kit put it.

use std::rc::Rc;

use egui::{pos2, vec2, Rect, Sense};
use egui_pad::{Action, EguiPad};

use crate::draw::Canvas;
use crate::input::*;
use crate::pocket::art::{self, Face, Icon};
use crate::pocket::keyboard::{self, key_cell, key_move, KEYS_TOP, KEY_H};
use crate::pocket::paint::{framed_image, shape, Fill, Frame};
use crate::pocket::page::{
    list_rows, list_well, scroll, Art, Control, Cursor, Info, Item, Layout, Outcome, Response, Screen, GRID_ROWS,
    GRID_TOP, ROW_STEP,
};
use crate::pocket::parts::{self, ink, ink_shadow, Hint, Side, Status, TileText, Value, HINTS_Y, ROW_H};
use crate::pocket::sound::{Sound, Sounds};
use crate::pocket::W;
use crate::theme::*;

use super::theme::{self, col_a, text, text_c, text_r, Skin};
use super::Gui;

/// Pixels per point
pub const PPP: f32 = 2.0;
const H: i32 = crate::pocket::H;

/// The open screens, the buttons, the sounds, the drawing
pub struct Pages<A> {
    stack: Vec<(Box<dyn Screen<A>>, Cursor)>,
    toast: Option<(String, u32)>,
    pub sounds: Sounds,
    /// the root screen asked to close (B on it): the program decides
    left: bool,
    /// a veil under full screens (a transparent plane over a paused
    /// program); None: the canvas is already the backdrop
    pub veil: Option<u8>,
    /// a screen was opened or closed, or the cursor jumped: the focus goes
    /// to the cursor
    fresh: bool,
}

impl<A> Pages<A> {
    pub fn new(root: Box<dyn Screen<A>>, sounds: Sounds) -> Pages<A> {
        Pages {
            stack: vec![(root, Cursor::default())],
            toast: None,
            sounds,
            left: false,
            veil: None,
            fresh: true,
        }
    }

    /// The root screen answered B with [`Response::Pop`]; cleared by
    /// reading it
    pub fn left_root(&mut self) -> bool {
        std::mem::take(&mut self.left)
    }

    pub fn tick(&mut self) -> bool {
        self.top().tick()
    }

    pub fn play(&self, s: Sound) {
        self.sounds.play(s);
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn top(&mut self) -> &mut dyn Screen<A> {
        &mut *self.stack.last_mut().expect("a root screen").0
    }

    pub fn push(&mut self, s: Box<dyn Screen<A>>) {
        self.stack.push((s, Cursor::default()));
        self.fresh = true;
    }

    pub fn pop(&mut self) -> bool {
        if self.stack.len() > 1 {
            self.stack.pop();
            self.fresh = true;
            true
        } else {
            false
        }
    }

    pub fn toast(&mut self, msg: &str, c: u32) {
        self.toast = Some((msg.into(), c));
    }

    /// Select item `i` of the top screen (the focus goes there on the next
    /// frame), the rows scrolled so it is shown
    pub fn select(&mut self, i: usize) {
        let (s, cur) = self.stack.last_mut().expect("a root screen");
        let p = s.page();
        let n = p.items.len();
        cur.sel = i.min(n.saturating_sub(1));
        if n > 0 {
            scroll(&p.layout, cur, n);
        }
        self.fresh = true;
    }

    /// An R36S button. True: taken (by egui-pad, or a move done here);
    /// false: the program's (it may hand it to [`Pages::key`])
    pub fn button(&mut self, gui: &Gui, code: u16) -> bool {
        let (s, cur) = self.stack.last().expect("a root screen");
        let p = s.page();
        let n = p.items.len();
        let sel = cur.sel;
        let to = match (&p.layout, code) {
            (_, _) if n == 0 => None,
            (Layout::List { .. }, BTN_UP) if sel == 0 => Some(n - 1),
            (Layout::List { .. }, BTN_DOWN) if sel + 1 == n => Some(0),
            (Layout::List { info_h }, BTN_L1) => Some(sel.saturating_sub(list_rows(*info_h))),
            (Layout::List { info_h }, BTN_R1) => Some((sel + list_rows(*info_h)).min(n - 1)),
            (Layout::Keyboard, BTN_UP) => Some(key_move(sel, 1, 0)),
            (Layout::Keyboard, BTN_DOWN) => Some(key_move(sel, -1, 0)),
            (Layout::Keyboard, BTN_LEFT) => Some(key_move(sel, 0, -1)),
            (Layout::Keyboard, BTN_RIGHT) => Some(key_move(sel, 0, 1)),
            (Layout::Carousel { .. } | Layout::Dialog { .. }, BTN_L1) => Some(sel.saturating_sub(1)),
            (Layout::Carousel { .. } | Layout::Dialog { .. }, BTN_R1) => Some((sel + 1).min(n - 1)),
            (Layout::Carousel { .. }, BTN_LEFT) => Some(sel.saturating_sub(1)),
            (Layout::Carousel { .. }, BTN_RIGHT) => Some((sel + 1).min(n - 1)),
            (Layout::Carousel { .. }, BTN_UP | BTN_DOWN) => Some(sel),
            _ => return gui.button(code),
        };
        if let Some(i) = to {
            if i != sel {
                self.select(i);
                self.answer(vec![Outcome::Moved]);
            }
        }
        true
    }

    /// A button that is not egui-pad's: handed to the top screen with the
    /// focused item. Returns (redraw?, what the program must do).
    pub fn key(&mut self, k: crate::pocket::page::Key) -> (bool, Option<A>) {
        let (s, cur) = self.stack.last_mut().expect("a root screen");
        let id = s.page().items.get(cur.sel).map(|i| i.id.clone());
        let had_toast = self.toast.take().is_some();
        let (redraw, app) = self.answer(vec![Outcome::Key(k, id)]);
        (redraw || had_toast, app)
    }

    /// Draw the top screen on `c` (2 pixels per point) and do what its
    /// items were asked. Returns (draw again?, what the program must do):
    /// again when a screen opened or closed, or a value changed.
    pub fn frame(&mut self, gui: &mut Gui, c: &mut Canvas, st: &Status) -> (bool, Option<A>) {
        let mut outcomes = Vec::new();
        // the cursor followed the focus: the screen's answer to Moved,
        // given before the page is drawn
        let mut moved: Option<Response<A>> = None;
        let fresh = std::mem::take(&mut self.fresh);
        let veil = self.veil;
        let toast = self.toast.clone();
        let n = self.stack.len();
        let (below, top) = self.stack.split_at_mut(n - 1);
        let under = below.last_mut();
        let (screen, cur) = &mut top[0];

        let f = gui.frame(c, |ui, skin| {
            let ctx = ui.ctx().clone();
            let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(W as f32, H as f32));
            let p = ui.painter().clone();
            if let Some(a) = veil {
                p.rect_filled(full, 0.0, col_a(NIGHT, a));
            }
            if screen.page().layout.boxed() {
                // the screen below, still, under a veil
                if let Some((s, c)) = under {
                    draw_page(ui, skin, &mut **s, c, st, None);
                    p.rect_filled(full, 0.0, col_a(NIGHT, 170));
                }
            }
            EguiPad::screen(ui, n, |ui| {
                set_page(ui, n);
                if fresh {
                    let id = item_id(ui, cur.sel);
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if follow_focus(ui, &**screen, cur) {
                    moved = Some(screen.event(Outcome::Moved, &cur.clone()));
                }
                draw_page(ui, skin, &mut **screen, cur, st, Some(&mut outcomes));
            });
            if let Some((m, c)) = &toast {
                toast_box(ui.painter(), skin, m, *c);
            }
            if EguiPad::handle(&ctx, Action::Back) {
                outcomes.push(Outcome::Back);
            }
        });
        let mut redraw = false;
        let mut app = None;
        if let Some(r) = moved {
            self.toast = None;
            let mut sound = Some(Sound::Move);
            // drawn already: a Redraw asks for nothing more
            if !matches!(r, Response::Redraw | Response::None) {
                self.respond(r, &mut sound, &mut redraw, &mut app);
            }
            if let Some(s) = sound {
                self.sounds.play(s);
            }
        }
        if !outcomes.is_empty() {
            self.toast = None;
        }
        let (again, app2) = self.answer(outcomes);
        let app = app.or(app2);
        (again || redraw || f.again || self.fresh || !f.painted, app)
    }

    /// The top screen's answers to `outcomes`
    fn answer(&mut self, outcomes: Vec<Outcome>) -> (bool, Option<A>) {
        let mut redraw = false;
        let mut app = None;
        for o in outcomes {
            let mut sound = match &o {
                Outcome::Moved => Some(Sound::Move),
                Outcome::Changed(..) => Some(Sound::Change),
                Outcome::Activate(_) => Some(Sound::Select),
                _ => None,
            };
            redraw |= matches!(o, Outcome::Changed(..) | Outcome::Moved);
            let (s, cur) = self.stack.last_mut().expect("a root screen");
            let r = s.event(o, &cur.clone());
            self.respond(r, &mut sound, &mut redraw, &mut app);
            if let Some(s) = sound {
                self.sounds.play(s);
            }
        }
        (redraw, app)
    }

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
                self.select(i);
                *sound = Some(Sound::Move);
                *redraw = true;
            }
            Response::App(a) => {
                *sound = None;
                *app = Some(a);
            }
        }
    }
}

// --- focus ------------------------------------------------------------------------------

const PAGE: &str = "aarkos-page";

/// The page drawn from now on: the one at `depth` in the stack (its items'
/// ids, whatever the nesting of the uis that draw them)
fn set_page(ui: &egui::Ui, depth: usize) {
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(PAGE), depth));
}

/// The egui id of item `i` of the page being drawn
fn item_id(ui: &egui::Ui, i: usize) -> egui::Id {
    let depth: usize = ui.ctx().data(|d| d.get_temp(egui::Id::unique(PAGE))).unwrap_or(0);
    egui::Id::unique((PAGE, depth, i))
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32))
}

/// The cursor follows the focus (egui-pad moved it at the end of the last
/// pass); the rows scroll to keep it shown. True: it moved
fn follow_focus<A>(ui: &egui::Ui, s: &dyn Screen<A>, cur: &mut Cursor) -> bool {
    let n = s.page().items.len();
    let mut moved = false;
    if n == 0 {
        return false;
    }
    if let Some(f) = ui.memory(|m| m.focused()) {
        if let Some(i) = (0..n).find(|&i| item_id(ui, i) == f) {
            if i != cur.sel {
                cur.sel = i;
                moved = true;
            }
        }
    }
    cur.sel = cur.sel.min(n - 1);
    scroll(&s.page().layout, cur, n);
    moved
}

/// LEFT/RIGHT on a focused row with a value: the new control, if any
fn step(ui: &egui::Ui, resp: &egui::Response, c: &Control) -> Option<Control> {
    let horizontal = matches!(c, Control::Choice { .. } | Control::Toggle(_) | Control::Level { .. });
    if !horizontal || !resp.has_focus() {
        return None;
    }
    EguiPad::set_focus_lock_filter(
        ui.ctx(),
        resp.id,
        egui::EventFilter { horizontal_arrows: true, ..Default::default() },
    );
    let (l, r) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
    if !(l || r) {
        return None;
    }
    match c {
        Control::Choice { options, index } if !options.is_empty() => {
            let n = options.len();
            let i = if r { (index + 1) % n } else { (index + n - 1) % n };
            Some(Control::Choice { options: options.clone(), index: i })
        }
        Control::Toggle(on) => (*on != r).then_some(Control::Toggle(r)),
        Control::Level { value, step } => {
            let v = (value + if r { *step } else { -*step }).clamp(0, 100);
            (v != *value).then_some(Control::Level { value: v, step: *step })
        }
        _ => None,
    }
}

/// A on an item: what it does
fn press(it: &Item) -> Outcome {
    match &it.control {
        Control::Toggle(on) => Outcome::Changed(it.id.clone(), Control::Toggle(!on)),
        Control::Choice { options, index } if !options.is_empty() => Outcome::Changed(
            it.id.clone(),
            Control::Choice { options: options.clone(), index: (index + 1) % options.len() },
        ),
        Control::Info(_) => Outcome::None,
        _ => Outcome::Activate(it.id.clone()),
    }
}

/// The widget of item `i` at `r` (live pages only): takes the focus; what
/// it was asked this frame is stored in the page and in `out`
fn widget<A>(ui: &mut egui::Ui, s: &mut dyn Screen<A>, i: usize, r: Rect, out: &mut Option<&mut Vec<Outcome>>) {
    let Some(out) = out else { return };
    let resp = ui.interact(r, item_id(ui, i), Sense::click());
    let it = &s.page().items[i];
    let o = if let Some(c) = step(ui, &resp, &it.control) {
        Outcome::Changed(it.id.clone(), c)
    } else if resp.clicked() {
        press(it)
    } else {
        return;
    };
    if let Outcome::Changed(_, c) = &o {
        s.page_mut().items[i].control = c.clone();
    }
    if o != Outcome::None {
        out.push(o);
    }
}

// --- pages ---------------------------------------------------------------------------

/// The things a page is drawn with
struct D<'a> {
    p: egui::Painter,
    skin: &'a mut Skin,
}

impl D<'_> {
    fn part(&mut self, key: &str, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut Canvas, i32, i32)) {
        self.skin.part(&self.p, key, x, y, w, h, draw);
    }

    fn icon(&mut self, x: i32, y: i32, icon: &Icon) {
        let key = format!("icon:{}", icon_key(icon));
        self.part(&key, x, y, art::ICON, art::ICON, |c, lx, ly| art::icon(c, lx, ly, icon));
    }

    /// A whole-screen layer drawn by the pocket kit (a screen's own
    /// information panel, the carousel)
    fn layer(&mut self, name: &str, c: &Canvas) {
        self.skin.layer(&self.p, name, c);
    }
}

fn icon_key(icon: &Icon) -> String {
    match icon {
        Icon::Named(n) => n.to_string(),
        Icon::Own(p) => format!("own{:p}", Rc::as_ptr(p)),
    }
}

/// One page (`out`: a live one, its items take the focus; None: the page
/// under a dialog, as it was)
fn draw_page<A>(
    ui: &mut egui::Ui,
    skin: &mut Skin,
    s: &mut dyn Screen<A>,
    cur: &mut Cursor,
    st: &Status,
    mut out: Option<&mut Vec<Outcome>>,
) {
    let layout = s.page().layout.clone();
    let full = !layout.boxed();
    let mut d = D { p: ui.painter().clone(), skin };
    if full {
        status_bar(&mut d, &s.page().title.clone(), st);
    }
    match layout {
        Layout::Carousel { action } => {
            let mut layer = Canvas::transparent(W, H);
            crate::pocket::page::carousel(&mut layer, s, cur, &action);
            d.layer("carousel", &layer);
            if !s.page().items.is_empty() {
                widget(ui, s, cur.sel, rect(W / 2 - 22, 154, 44, 54), &mut out);
            }
        }
        Layout::List { info_h } => list(ui, &mut d, s, cur, info_h, &mut out),
        Layout::Grid { cols } => grid(ui, &mut d, s, cur, cols, &mut out),
        Layout::Dialog { cols } => dialog(ui, &mut d, s, cur, cols, &mut out),
        Layout::Keyboard => {
            info_panel(&mut d, s, cur, KEYS_TOP - 17 - 6, false);
            keys(ui, &mut d, s, cur, &mut out);
        }
    }
    if full {
        hints(&mut d, &s.page().hints.clone());
    }
}

/// The top row: battery, the title in its tab, the clock
fn status_bar(d: &mut D, title: &str, st: &Status) {
    if let Some((pct, charging)) = st.battery {
        let (x, y) = (8, 3);
        d.part(&format!("battery:{pct}:{charging}"), x, y, 14, 9, |c, lx, ly| {
            c.fill(lx, ly + 1, 13, 7, LAVENDER);
            c.fill(lx + 13, ly + 3, 1, 3, LAVENDER);
            c.fill(lx + 1, ly + 2, 11, 5, NIGHT);
            let fill = if charging {
                GOLD
            } else if pct <= 15 {
                SUNSET
            } else {
                SNOW
            };
            c.fill(lx + 2, ly + 3, (9 * pct.clamp(0, 100) / 100).max(1), 3, fill);
        });
        text(&d.p, x + 17, y, &format!("{pct}%"), SNOW, Face::Regular, Some(SHADOW));
    }
    let title = art::fit(title, 180, Face::Bold);
    let tw = art::width(Face::Bold, &title);
    let bx = (W - tw) / 2 - 7;
    d.part("tab", bx - 1, 0, tw + 16, 15, |c, lx, ly| {
        shape(c, lx, ly + 1, tw + 16, 14, 3, SHADOW);
        shape(c, lx, ly, tw + 16, 14, 3, SNOW);
        shape(c, lx + 1, ly, tw + 14, 13, 2, Fill::gradient(ly, 13, &[PURPLE, INDIGO]));
    });
    text(&d.p, bx + 7, 1, &title, PEACH, Face::Bold, Some(SHADOW));
    text_r(&d.p, W - 8, 3, &st.clock, SNOW, Face::Regular, Some(SHADOW));
}

/// A button's name in a key cap; its width
fn badge(d: &mut D, x: i32, y: i32, key: &str) -> i32 {
    let tw = art::width(Face::Small, key);
    let w = (tw + 6).max(9);
    d.part("badge", x, y, w, 10, |c, lx, ly| {
        shape(c, lx, ly + 1, w, 9, 2, SHADOW);
        shape(c, lx, ly, w, 9, 2, SNOW);
    });
    text(&d.p, x + (w - tw + 1) / 2, y + 2, key, NIGHT, Face::Small, None);
    w
}

/// "[A] Open" in its own little frame; its width
fn pill(d: &mut D, x: i32, y: i32, key: &str, label: &str) -> i32 {
    let w = parts::pill_width(key, label);
    d.part("pill", x, y, w, 15, |c, lx, ly| {
        Frame::new(Fill::gradient(ly, 11, &[INDIGO, NIGHT]), LAVENDER).radius(2).gloss(PURPLE).draw(c, lx, ly, w, 15);
    });
    let bw = badge(d, x + 4, y + 2, key);
    text(&d.p, x + 4 + bw + 4, y + 2, label, SNOW, Face::Regular, None);
    w
}

/// The hints along the bottom, as [`parts::hints`]
fn hints(d: &mut D, list: &[Hint]) {
    let mut lx = 8;
    let mut rx = W - 8;
    for h in list.iter().filter(|h| h.side == Side::Left) {
        lx += pill(d, lx, HINTS_Y, &h.key, &h.label) + 4;
    }
    for h in list.iter().filter(|h| h.side == Side::Right) {
        rx -= parts::pill_width(&h.key, &h.label);
        pill(d, rx, HINTS_Y, &h.key, &h.label);
        rx -= 4;
    }
    let centre: Vec<&Hint> = list.iter().filter(|h| h.side == Side::Centre).collect();
    let total: i32 = centre.iter().map(|h| parts::pill_width(&h.key, &h.label) + 4).sum::<i32>() - 4;
    let mut x = (W - total) / 2;
    for h in centre {
        x += pill(d, x, HINTS_Y, &h.key, &h.label) + 4;
    }
}

/// The information panel at the top, `h` high
fn info_panel<A>(d: &mut D, s: &mut dyn Screen<A>, cur: &Cursor, h: i32, home: bool) {
    let info = s.info(cur.sel);
    let item_accent = s.page().items.get(cur.sel).and_then(|i| i.accent);
    let accent = info.accent.or(item_accent).unwrap_or(INDIGO);
    let (x, y, w) = (8, 17, W - 16);
    d.part(&format!("panel:{accent:06x}"), x, y, w, h, |c, lx, ly| parts::panel(c, lx, ly, w, h, accent));
    // a screen that draws its panel itself (save thumbnails, a text field)
    let mut layer = Canvas::transparent(W, H);
    if s.draw_info(&mut layer, cur.sel, (x, y, w, h)) {
        d.layer("info", &layer);
        return;
    }
    if home {
        home_info(d, &info);
    } else {
        page_info(d, &info, h);
    }
}

/// The carousel's panel: icon tile, kicker, title, GOLD line, card
fn home_info(d: &mut D, i: &Info) {
    if let Art::Icon(ic) = &i.art {
        tile(d, 18, 25, 36, 34, Some(ic), None, None, false, Some(30));
    }
    text(&d.p, 64, 26, &i.kicker, LAVENDER, Face::Small, None);
    text(&d.p, 64, 34, &i.title, PEACH, Face::Bold, Some(SHADOW));
    text(&d.p, 64, 46, &i.line, GOLD, Face::Regular, Some(SHADOW));
    let Some(card) = &i.card else {
        for (j, l) in art::wrap(&i.body, W - 36, Face::Regular).iter().enumerate().take(3) {
            text(&d.p, 18, 66 + j as i32 * 11, l, SNOW, Face::Regular, Some(SHADOW));
        }
        return;
    };
    d.part("card", 18, 65, W - 36, 28, |c, lx, ly| {
        Frame::new(parts::tile_fill(ly, 24), LAVENDER).lip(INDIGO_LIP).radius(2).gloss(LAVENDER).draw(c, lx, ly, W - 36, 28)
    });
    let tx = match &card.image {
        Some(img) => {
            image(d, 22, 68, 20, 20, img);
            48
        }
        None => 26,
    };
    let rw = art::width(Face::Regular, &card.right);
    text(&d.p, tx, 69, &card.kicker, LAVENDER, Face::Small, None);
    let room = W - 24 - tx - if rw > 0 { rw + 10 } else { 0 };
    text(&d.p, tx, 77, &art::fit(&card.title, room, Face::Bold), SNOW, Face::Bold, None);
    text_r(&d.p, W - 24, 77, &card.right, LAVENDER, Face::Regular, None);
}

/// A picture in a SNOW frame, scaled into w x h
fn image(d: &mut D, x: i32, y: i32, w: i32, h: i32, img: &Rc<Canvas>) {
    let key = format!("image:{:p}", Rc::as_ptr(img));
    d.part(&key, x - 1, y - 1, w + 2, h + 3, |c, lx, ly| framed_image(c, lx + 1, ly + 1, w, h, img));
}

/// The panel of lists and grids: art on the left, words on the right
fn page_info(d: &mut D, i: &Info, h: i32) {
    let x = match &i.art {
        Art::None => 18,
        Art::Icon(ic) => {
            tile(d, 18, 26, 34, 34, Some(ic), None, None, false, Some(31));
            62
        }
        Art::Image(img) => {
            let side = (h - 34).min(64);
            image(d, 18, 26, side, side, img);
            18 + side + 12
        }
    };
    let right = W - 18;
    let label = |d: &D, x, y, s: &str, c| text(&d.p, x, y, s, c, Face::Regular, Some(SHADOW));
    if i.title.is_empty() {
        // kicker and body only (help of a setting)
        text(&d.p, x, 26, &i.kicker, LAVENDER, Face::Small, None);
        for (j, l) in art::wrap(&i.body, right - x, Face::Regular).iter().enumerate().take(((h - 30) / 11) as usize) {
            label(d, x, 35 + j as i32 * 11, l, SNOW);
        }
        return;
    }
    text(&d.p, x, 27, &i.kicker, LAVENDER, Face::Small, None);
    text(&d.p, x, 36, &art::fit(&i.title, right - x, Face::Bold), PEACH, Face::Bold, Some(SHADOW));
    if !i.line.is_empty() {
        label(d, x, 49, &i.line, GOLD);
    }
    let mut y = 63;
    for l in &i.details {
        label(d, x, y, &art::fit(l, right - x, Face::Regular), SNOW);
        y += 12;
    }
    if !i.body.is_empty() {
        let image = matches!(i.art, Art::Image(_));
        let bx = if image { x } else { 18 };
        let top = if image { y } else { 68 };
        for (j, l) in art::wrap(&i.body, right - bx, Face::Regular).iter().enumerate() {
            let ly = top + j as i32 * 11;
            if ly + 9 > 17 + h - 6 {
                break;
            }
            label(d, bx, ly, l, SNOW);
        }
    }
    if !i.foot.is_empty() {
        text(&d.p, 18, 17 + h - 17, &i.foot, LAVENDER, Face::Small, None);
    }
}

fn list<A>(ui: &mut egui::Ui, d: &mut D, s: &mut dyn Screen<A>, cur: &Cursor, info_h: i32, out: &mut Option<&mut Vec<Outcome>>) {
    info_panel(d, s, cur, info_h, false);
    let (x, y, w, h) = list_well(info_h);
    d.part("well", x, y, w, h, |c, lx, ly| parts::well(c, lx, ly, w, h, LAVENDER));
    let rows = list_rows(info_h);
    let n = s.page().items.len();
    let bar = n > rows;
    let rw = if bar { w - 18 } else { w - 8 };
    for k in 0..n {
        let ry = y + 5 + (k as i32 - cur.top as i32) * ROW_STEP;
        // every row is a widget (the focus moves to the hidden ones too)
        widget(ui, s, k, rect(x + 4, ry, rw, ROW_H), out);
        if (cur.top..cur.top + rows).contains(&k) {
            let it = &s.page().items[k];
            row(d, x + 4, ry, rw, &it.label, &it.value(), k == cur.sel);
        }
    }
    if bar {
        let (top, key) = (cur.top, format!("vscroll:{}:{rows}:{n}", cur.top));
        d.part(&key, x + w - 11, y + 6, 5, h - 12, |c, lx, ly| parts::vscroll(c, lx, ly, h - 12, top, rows, n));
    }
}

/// A list row, as [`parts::row`]; the selected one is a sunset frame
fn row(d: &mut D, x: i32, y: i32, w: i32, label: &str, v: &Value, sel: bool) {
    if sel {
        d.part("row", x, y, w, ROW_H, |c, lx, ly| {
            Frame::new(parts::sel_fill(ly, 12), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(c, lx, ly, w, ROW_H)
        });
    }
    let (fg, dim) = ink(sel);
    let sh = ink_shadow(sel);
    let room = match v {
        Value::None => 10,
        Value::Text(t) => art::width(Face::Regular, t) + 10,
        Value::Arrow(_) => 20,
        Value::Mark => 10,
        Value::Choice(_) => 70,
        Value::Toggle(_) => 26,
        Value::Level(_) => 100,
    };
    let face = if sel { Face::Bold } else { Face::Regular };
    text(&d.p, x + 7, y + 3, &art::fit(label, w - 14 - room, face), fg, face, sh);
    let x1 = x + w - 7;
    match v {
        Value::None => {}
        Value::Text(t) => text_r(&d.p, x1, y + 3, t, dim, Face::Regular, sh),
        Value::Arrow(t) => {
            text_r(&d.p, x1, y + 3, "›", dim, Face::Regular, sh);
            if let Some(t) = t {
                text_r(&d.p, x1 - 9, y + 3, t, dim, Face::Regular, sh);
            }
        }
        Value::Choice(t) => {
            let mut cx = x1 - art::width(Face::Regular, "›");
            text(&d.p, cx, y + 3, "›", dim, Face::Regular, None);
            cx -= art::width(Face::Regular, t) + 5;
            text(&d.p, cx, y + 3, t, fg, Face::Regular, None);
            text(&d.p, cx - 5 - art::width(Face::Regular, "‹"), y + 3, "‹", dim, Face::Regular, None);
        }
        Value::Toggle(on) => {
            let on = *on;
            d.part(&format!("toggle:{on}:{sel}"), x1 - 18, y + 3, 18, 10, |c, lx, ly| {
                parts::toggle(c, lx, ly, on, sel);
            });
        }
        Value::Level(pct) => {
            let pct = *pct;
            text_r(&d.p, x1, y + 3, &format!("{pct}%"), dim, Face::Regular, sh);
            let sx = x1 - art::width(Face::Regular, "100%") - 66;
            d.part(&format!("level:{pct}:{sel}"), sx, y + 4, 59, 8, |c, lx, ly| {
                parts::segments(c, lx, ly, pct, 10, sel);
            });
        }
        Value::Mark => {
            d.p.rect_filled(rect(x1 - 3, y + 6, 3, 3), 0.0, theme::col(dim));
        }
    }
}

/// A tile, as [`parts::tile`]: the frame and icon are parts, the words
/// egui's
#[allow(clippy::too_many_arguments)]
fn tile(d: &mut D, x: i32, y: i32, w: i32, h: i32, icon: Option<&Icon>, label: Option<&str>, sub: Option<&str>, sel: bool, icon_y: Option<i32>) {
    d.part(&format!("tile:{sel}"), x, y, w, h, |c, lx, ly| {
        parts::tile(c, lx, ly, w, h, None, TileText::default(), sel, None);
    });
    let (fg, dim) = ink(sel);
    let iy = icon_y.unwrap_or(y + 4);
    if let Some(i) = icon {
        d.icon(x + (w - 24) / 2, iy, i);
    }
    if let Some(l) = label {
        let face = if sel { Face::Bold } else { Face::Regular };
        text_c(&d.p, x + w / 2, iy + 27, &art::fit(l, w - 6, Face::Regular), fg, face, None);
    }
    if let Some(s) = sub {
        text_c(&d.p, x + w / 2, iy + 38, &art::fit(s, w - 6, Face::Small), dim, Face::Small, None);
    }
}

fn grid<A>(ui: &mut egui::Ui, d: &mut D, s: &mut dyn Screen<A>, cur: &Cursor, cols: usize, out: &mut Option<&mut Vec<Outcome>>) {
    info_panel(d, s, cur, 84, false);
    let cols = cols.max(1);
    let n = s.page().items.len();
    let (gap, vgap, th) = (5, 6, 51);
    let rows = n.div_ceil(cols);
    let bar = rows > GRID_ROWS;
    let right = if bar { 10 } else { 0 };
    let tw = (W - 16 - right - gap * (cols as i32 - 1)) / cols as i32;
    if bar {
        let h = GRID_ROWS as i32 * th + (GRID_ROWS as i32 - 1) * vgap;
        let top = cur.top;
        d.part(&format!("vscroll:{top}:{GRID_ROWS}:{rows}"), W - 13, GRID_TOP, 5, h, |c, lx, ly| {
            parts::vscroll(c, lx, ly, h, top, GRID_ROWS, rows)
        });
    }
    for k in 0..n {
        let r = (k / cols) as i32 - cur.top as i32;
        let tx = 8 + (k % cols) as i32 * (tw + gap);
        let ty = GRID_TOP + r * (th + vgap);
        widget(ui, s, k, rect(tx, ty, tw, th), out);
        if (0..GRID_ROWS as i32).contains(&r) {
            let it = &s.page().items[k];
            let sub = it.sub.as_ref().map(|s| s.to_uppercase());
            let iy = ty + if sub.is_some() { 4 } else { 6 };
            let (icon, label) = (it.icon.clone(), it.label.clone());
            tile(d, tx, ty, tw, th, icon.as_ref(), Some(&label), sub.as_deref(), k == cur.sel, Some(iy));
        }
    }
}

fn dialog<A>(ui: &mut egui::Ui, d: &mut D, s: &mut dyn Screen<A>, cur: &Cursor, cols: usize, out: &mut Option<&mut Vec<Outcome>>) {
    let n = s.page().items.len().max(1);
    let cols = cols.clamp(1, n) as i32;
    let rows = (n as i32 + cols - 1) / cols;
    let (tw, th, gap) = (68, 58, 7);
    let dw = cols * tw + (cols - 1) * gap + 20;
    let tiles_h = rows * th + (rows - 1) * gap;
    let note = s.page().note.clone();
    let note_h = if note.is_some() { 12 } else { 0 };
    let dh = 22 + tiles_h + 9 + note_h + 21;
    let (dx, dy) = ((W - dw) / 2, (H - dh) / 2 - 6);
    d.part("dialog", dx, dy, dw, dh, |c, lx, ly| Frame::new(NIGHT, SNOW).radius(4).dots(LAKE).draw(c, lx, ly, dw, dh));
    text_c(&d.p, W / 2, dy + 7, &s.page().title, PEACH, Face::Bold, Some(SHADOW));
    for k in 0..s.page().items.len() {
        let (r, c) = (k as i32 / cols, k as i32 % cols);
        let (x, y) = (dx + 10 + c * (tw + gap), dy + 22 + r * (th + gap));
        widget(ui, s, k, rect(x, y, tw, th), out);
        let it = &s.page().items[k];
        let (icon, label) = (it.icon.clone(), it.label.clone());
        tile(d, x, y, tw, th, icon.as_ref(), Some(&label), None, k == cur.sel, Some(y + 8));
    }
    if let Some(nt) = note {
        text_c(&d.p, W / 2, dy + 22 + tiles_h + 9, &nt, LAVENDER, Face::Small, None);
    }
    if let Some(h) = s.page().hints.first().cloned() {
        let w = parts::pill_width(&h.key, &h.label);
        pill(d, W / 2 - w / 2, dy + dh - 21, &h.key, &h.label);
    }
}

/// The keys of a keyboard page, as [`keyboard::draw_keys`]
fn keys<A>(ui: &mut egui::Ui, d: &mut D, s: &mut dyn Screen<A>, cur: &Cursor, out: &mut Option<&mut Vec<Outcome>>) {
    let cols = keyboard::COLS as i32;
    let kw = (W - 16 - keyboard::GAP * (cols - 1)) / cols;
    let x0 = (W - (kw * cols + keyboard::GAP * (cols - 1))) / 2;
    for i in 0..s.page().items.len().min(keyboard::KEYS) {
        let (r, c, span) = key_cell(i);
        let x = x0 + c as i32 * (kw + keyboard::GAP);
        let y = KEYS_TOP + r as i32 * (KEY_H + keyboard::GAP);
        let w = kw * span as i32 + keyboard::GAP * (span as i32 - 1);
        widget(ui, s, i, rect(x, y, w, KEY_H), out);
        let on = i == cur.sel;
        d.part(&format!("key:{on}"), x, y, w, KEY_H, |c, lx, ly| {
            if on {
                Frame::new(parts::sel_fill(ly, KEY_H - 2), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(c, lx, ly, w, KEY_H);
            } else {
                Frame::new(parts::tile_fill(ly, KEY_H - 2), LAVENDER).lip(INDIGO_LIP).radius(2).draw(c, lx, ly, w, KEY_H);
            }
        });
        let label = &s.page().items[i].label;
        let face = if label.chars().count() == 1 { Face::Regular } else { Face::Bold };
        text_c(&d.p, x + w / 2, y + 7, label, ink(on).0, face, ink_shadow(on));
    }
}

/// A message at the bottom, framed in `c` (GOLD good news, SUNSET an
/// error), as [`parts::toast`]
fn toast_box(p: &egui::Painter, skin: &mut Skin, m: &str, c: u32) {
    let w = (art::width(Face::Bold, m) + 24).max(120);
    let x = (W - w) / 2;
    skin.part(p, &format!("toast:{c:06x}"), x, 204, w, 22, |cv, lx, ly| Frame::new(NIGHT, c).draw(cv, lx, ly, w, 22));
    text_c(p, W / 2, 210, m, c, Face::Bold, None);
}

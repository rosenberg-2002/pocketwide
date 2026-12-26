//! Everything the app draws besides the phone's picture: the start window, the setup help, the
//! setup check and the controls on top of the stream. `layout` says what goes where, `Painter`
//! puts it on screen. Colors, sizes and words follow the design in design/pocketwide-spec.md.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Error, HSTRING, Interface, Result, w};
use windows_numerics::Matrix3x2;

use crate::art::{self, Pic};
use crate::check::{self, CHECKS, Mark};
use crate::phone::Trouble;
use crate::settings::{Pick, Settings};

mod prefs;

/// Controls hide this long after the mouse last moved, as in `Pick::Hide`.
const HIDE_AFTER: [Duration; 3] = [Duration::from_millis(3000), Duration::from_millis(1500), Duration::from_millis(6000)];
/// How long the start window takes to change color or light up the monitor.
const MOTION: Duration = Duration::from_millis(160);

pub static APP: Mutex<Option<App>> = Mutex::new(None);

/// Runs `f` on the app's state.
pub fn app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    f(APP.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(App::new))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    /// The phones found the chosen way, or how to get one there.
    List,
    /// Results of "Check my setup".
    Check,
    Settings,
    Busy(&'static str),
    Help(Trouble),
    Live,
}

/// What a click does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Way(Way), Device(u8), Back, Link, OpenLog, Check, Again, Scan, Fix(u8),
    Settings, Close, Part(u8), Pick(Pick, u8), Name, OpenShots, PickShots, Licences, Report, Versions, Forget, Reset, Keep, Sure,
    Mute, Volume, Control, Homescreen, Turn, Shot, Menu, CloseMenu, Sharp, Light, Top, Speed, Full,
}

/// How the phone's screen gets here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way { Cable, Wifi, Air }
pub const WAYS: [Way; 3] = [Way::Cable, Way::Wifi, Way::Air];

impl Way {
    pub fn name(self) -> &'static str {
        match self { Way::Cable => "Cable", Way::Wifi => "Wi-Fi", Way::Air => "AirPlay" }
    }

    fn about(self) -> &'static str {
        match self {
            Way::Cable => "Best for games. Charges the phone too.",
            Way::Wifi => "No cable after the first setup.",
            Way::Air => "No setup. Watch only, no control from the PC.",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Way::Cable => "M12 3h8v7h-8zM9 10h14v8a7 7 0 0 1-14 0zM16 25v5",
            Way::Wifi => "M3 12q13-12 26 0M8 18q8-7 16 0M13 23.5q3-2.500 6 0",
            Way::Air => "M8 23H6a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3h20a3 3 0 0 1 3 3v12a3 3 0 0 1-3 3h-2M16 20l7 8H9z",
        }
    }

    fn bright(self) -> Color {
        rgb(match self { Way::Cable => 0xFF7A5C, Way::Wifi => 0x6BB8FF, Way::Air => 0xFFCB45 })
    }

    fn stage(self, dark: bool) -> Color {
        if !dark { return self.bright() }
        rgb(match self { Way::Cable => 0x54200F, Way::Wifi => 0x12365C, Way::Air => 0x4A3705 })
    }
}

/// A phone in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Device { pub id: String, pub name: String, pub about: &'static str }

pub struct App {
    pub page: Page,
    pub way: Way,
    pub found: Vec<Device>,
    /// Why the list is empty.
    pub missing: Option<Trouble>,
    pub checks: check::Results,
    /// Where the scan's file went, or that it is on its way.
    pub saved: Option<String>,
    /// A help page was opened from the check's results.
    pub from_check: bool,
    /// Start the phone by itself if it is the only one found.
    pub alone: bool,
    /// The section of the settings page.
    pub part: u8,
    /// Forget or Reset, while it asks whether to go on and once it is done.
    pub asked: Option<Act>,
    pub told: Option<Act>,
    /// Mouse and keyboard go to the phone.
    pub control: bool,
    pub set: Settings,
    pub fullscreen: bool,
    pub locked: bool,
    /// The connection broke; the last picture stays while the app connects again.
    pub lost: bool,
    pub menu: bool,
    pub hover: Option<Act>,
    /// The mouse button is down on it.
    pub pressed: Option<Act>,
    /// Reached with the Tab key.
    pub focus: Option<Act>,
    pub moved: Instant,
    pub toast: Option<(String, Instant)>,
    /// Measured frame rate and size.
    pub speed: String,
    /// Where each control was last drawn, in window pixels, in the order of the Tab key.
    pub hits: Vec<(Act, Rect)>,
    /// How far the start window is scrolled and can be, in units of 1/96 inch.
    pub scroll: f32,
    pub reach: f32,
    /// Windows' settings.
    pub dark: bool,
    pub motion: bool,
    /// What was last drawn, and when that changed.
    was: (Page, Way),
    from: Way,
    changed: Instant,
}

impl App {
    fn new() -> Self {
        Self {
            page: Page::List, way: Way::Cable, found: vec![], missing: None, checks: check::NONE, saved: None, from_check: false, control: false,
            alone: false, part: 0, asked: None, told: None,
            set: Settings::load(), fullscreen: false, locked: false, lost: false, menu: false, hover: None, pressed: None,
            focus: None, moved: Instant::now(), toast: None, speed: String::new(), hits: vec![], scroll: 0.0, reach: 0.0,
            dark: false, motion: true, was: (Page::List, Way::Cable), from: Way::Cable, changed: Instant::now() - MOTION,
        }
    }

    pub fn controls_shown(&self) -> bool {
        self.menu || self.focus.is_some() || self.moved.elapsed() < HIDE_AFTER[self.set.get(Pick::Hide) as usize]
    }

    /// The keyboard writes the name for AirPlay.
    pub fn typing(&self) -> bool { self.page == Page::Settings && self.focus == Some(Act::Name) }

    /// Shows a short message over the picture for a moment.
    pub fn say(&mut self, s: &str) {
        self.toast = Some((s.into(), Instant::now()));
    }

    /// Mirroring ended or was left.
    pub fn leave(&mut self, to: Page) {
        self.page = to;
        (self.menu, self.control, self.locked, self.lost, self.from_check, self.focus) = (false, false, false, false, false, None);
    }

    pub fn toast_shown(&self) -> Option<&str> {
        self.toast.as_ref().filter(|t| t.1.elapsed() < Duration::from_secs(4)).map(|t| t.0.as_str())
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Act> {
        self.hits.iter().find(|h| h.1.has(x, y)).map(|h| h.0)
    }

    /// Something in the start window is on its way to a new color.
    pub fn moving(&self) -> bool {
        self.page != Page::Live && self.progress() < 1.0
    }

    /// 0 to 1, slower at the end.
    fn progress(&self) -> f32 {
        if !self.motion { return 1.0 }
        1.0 - (1.0 - (self.changed.elapsed().as_secs_f32() / MOTION.as_secs_f32()).min(1.0)).powi(3)
    }

    /// Before drawing: starts the motion and goes back to the top when the page is another.
    fn notice(&mut self) {
        if (&self.was.0, self.was.1) == (&self.page, self.way) { return }
        self.from = if self.was.0 == Page::Live { self.way } else { self.was.1 };
        self.was = (self.page.clone(), self.way);
        (self.changed, self.scroll) = (Instant::now(), 0.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }

impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Volume from 0 to 100 for a click at `x`.
    pub fn percent(&self, x: f32) -> u8 {
        (((x - self.x) / self.w).clamp(0.0, 1.0) * 100.0).round() as u8
    }

    fn scaled(self, s: f32) -> Self {
        Self { x: self.x * s, y: self.y * s, w: self.w * s, h: self.h * s }
    }

    /// The largest place in the middle of this one with the shape of `size`.
    fn fit(self, size: (f32, f32)) -> Self {
        let s = (self.w / size.0).min(self.h / size.1);
        let (w, h) = (size.0 * s, size.1 * s);
        rect(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    fn square(self, size: f32) -> Self {
        rect(self.x + (self.w - size) / 2.0, self.y + (self.h - size) / 2.0, size, size)
    }
}

type Color = D2D1_COLOR_F;
const fn rgb(c: u32) -> Color {
    D2D1_COLOR_F { r: (c >> 16 & 255) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a: 1.0 }
}
const fn fade(c: Color, a: f32) -> Color { D2D1_COLOR_F { a, ..c } }
fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |a: f32, b: f32| a + (b - a) * t;
    D2D1_COLOR_F { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: a.a }
}
pub fn hex(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

const INK: Color = rgb(0x17161A);
const WHITE: Color = rgb(0xFFFFFF);
/// Secondary text over the stream.
const SOFT: Color = rgb(0xC4C0CC);

/// The start window's title bar and rail.
pub fn rail(dark: bool) -> u32 { if dark { 0x17161A } else { 0xFFFFFF } }

/// Colors that depend on the theme and the way.
struct Look { dark: bool, rail: Color, ink: Color, soft: Color, line: Color, stage: Color, on: Color, bright: Color, button: Color, label: Color, art: art::Ink }

impl Look {
    fn new(a: &App) -> Self {
        let pick = |light, dark| rgb(if a.dark { dark } else { light });
        let (bright, stage) = (a.way.bright(), a.way.stage(a.dark));
        let strong = if a.dark { bright } else { INK };
        Self {
            dark: a.dark, rail: rgb(rail(a.dark)), ink: pick(0x17161A, 0xFAF8F5), soft: pick(0x5E5B66, 0xB3AFBC), line: pick(0xC9C5CF, 0x57545F),
            stage: mix(a.from.stage(a.dark), stage, a.progress()), on: pick(0x17161A, 0xFFF8F2), bright,
            button: strong, label: if a.dark { INK } else { WHITE },
            art: art::Ink {
                line: strong, off: pick(0x3A3840, 0x17161A), white: pick(0xFFFFFF, 0xFFF8F2), bright,
                shade: if a.dark { r##"fill="#FFFFFF" fill-opacity=".25""## } else { r##"fill="#17161A" fill-opacity=".45""## },
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Font { Plain, Semi, Bold, Name }

/// Where a text goes in its rectangle.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// Wrapped, from the top left.
    Top,
    /// Wrapped, in the middle.
    Middle,
    /// One line at the left, cut with "…" when it is too long.
    Line,
}

enum Item {
    Fill(Rect, f32, Color),
    /// Outline of a given width.
    Line(Rect, f32, f32, Color),
    Text(Rect, String, f32, Font, Color, At),
    /// A drawing and its own size.
    Svg(Rect, (f32, f32), std::borrow::Cow<'static, str>),
    Hit(Act, Rect),
}

/// Width and height of a text: (text, size, font, room to wrap in).
type Measure<'a> = &'a dyn Fn(&str, f32, Font, f32) -> (f32, f32);

struct Sheet<'a> {
    app: &'a App,
    c: Look,
    items: Vec<Item>,
    measure: Measure<'a>,
}

impl Sheet<'_> {
    fn fill(&mut self, r: Rect, radius: f32, c: Color) { self.items.push(Item::Fill(r, radius, c)) }

    fn text(&mut self, r: Rect, s: &str, size: f32, font: Font, c: Color, at: At) {
        self.items.push(Item::Text(r, s.into(), size, font, c, at));
    }

    /// A wrapped paragraph at `y`; returns where it ends.
    fn para(&mut self, x: f32, y: f32, w: f32, s: &str, size: f32, font: Font, c: Color) -> f32 {
        let h = (self.measure)(s, size, font, w).1;
        self.text(rect(x, y, w, h), s, size, font, c, At::Top);
        y + h
    }

    fn svg(&mut self, r: Rect, size: (f32, f32), s: impl Into<std::borrow::Cow<'static, str>>) {
        self.items.push(Item::Svg(r, size, s.into()));
    }

    fn icon(&mut self, r: Rect, size: f32, path: &str, view: f32, width: f32, c: Color) {
        self.svg(r.square(size), (view, view), art::icon(path, view, width, c));
    }

    /// How much of the text's color a filled button takes on, and a see-through one of white.
    fn warmth(&self, a: Act) -> (f32, f32) {
        if self.app.pressed == Some(a) { (0.16, 0.22) } else if self.app.hover == Some(a) { (0.08, 0.14) } else { (0.0, 0.0) }
    }

    fn hit(&mut self, a: Act, r: Rect, radius: f32) {
        if self.app.focus == Some(a) {
            let c = if self.app.page != Page::Live && !self.c.dark { INK } else { WHITE };
            self.items.push(Item::Line(rect(r.x - 3.5, r.y - 3.5, r.w + 7.0, r.h + 7.0), radius + 3.5, 3.0, c));
        }
        self.items.push(Item::Hit(a, r));
    }

    fn filled(&mut self, a: Act, r: Rect, radius: f32, back: Color, front: Color) {
        let t = self.warmth(a).0;
        self.fill(r, radius, mix(back, front, t));
        self.hit(a, r, radius);
    }

    /// Something without a fill of its own.
    fn clear(&mut self, a: Act, r: Rect, radius: f32, tint: Color) {
        let t = self.warmth(a).1;
        if t > 0.0 { self.fill(r, radius, fade(tint, t)) }
        self.hit(a, r, radius);
    }

    fn width(&self, s: &str, size: f32, font: Font) -> f32 { (self.measure)(s, size, font, 10_000.0).0.ceil() }

    /// The main button of a page, or one with only an outline. Returns its width.
    fn button(&mut self, a: Act, x: f32, y: f32, h: f32, label: &str, main: bool) -> f32 {
        let r = rect(x, y, self.width(label, 15.0, Font::Bold) + 44.0, h);
        let color = if main {
            self.filled(a, r, 12.0, self.c.button, self.c.label);
            self.c.label
        } else {
            self.outlined(a, r, 12.0, self.c.on, self.c.on);
            self.c.on
        };
        self.text(r, label, 15.0, Font::Bold, color, At::Middle);
        r.w
    }

    /// A row of a rail at the left. The one that is `on` is one shape with the stage: only its left
    /// corners are round, and it reaches a little into the stage so that no line shows at odd scales.
    fn joined(&mut self, a: Act, r: Rect, back: Color, front: Color, on: bool) {
        self.filled(a, r, 18.0, back, front);
        self.fill(rect(r.x + 18.0, r.y, r.w - 18.0 + on as u8 as f32, r.h), 0.0, mix(back, front, self.warmth(a).0));
    }

    fn slider(&mut self, r: Rect, volume: u8, on: Color, off: Color) {
        let (full, middle) = (r.w * volume as f32 / 100.0, r.y + r.h / 2.0);
        self.fill(rect(r.x, middle - 2.5, r.w, 5.0), 2.5, off);
        self.fill(rect(r.x, middle - 2.5, full, 5.0), 2.5, on);
        self.fill(rect(r.x + full - 8.0, middle - 8.0, 16.0, 16.0), 8.0, on);
        self.hit(Act::Volume, r, 8.0);
    }

    fn outlined(&mut self, a: Act, r: Rect, radius: f32, line: Color, tint: Color) {
        self.clear(a, r, radius, tint);
        self.items.push(Item::Line(rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0), radius - 1.0, 2.0, line));
    }

    /// "Check my setup" or "Settings". `pad` is the room around the icon.
    fn extra(&mut self, a: Act, r: Rect, pad: (f32, f32), line: Color, ink: Color) {
        let (path, name) = if a == Act::Check { (art::LIST, "Check my setup") } else { (art::SETTINGS, "Settings") };
        self.outlined(a, r, 14.0, line, ink);
        self.icon(rect(r.x + pad.0, r.y, 22.0, r.h), 22.0, path, 24.0, 2.2, ink);
        let x = pad.0 + 22.0 + pad.1;
        self.text(rect(r.x + x, r.y, r.w - x - 4.0, r.h), name, 15.0, Font::Bold, ink, At::Line);
    }

    /// Both of them on the stage of a narrow window, in one row if they fit; returns where they end.
    fn extras(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let [a, b] = ["Check my setup", "Settings"].map(|s| self.width(s, 15.0, Font::Bold) + 24.0 + 22.0 + 8.0 + 4.0);
        let on = self.c.on;
        let (first, second, end) = if a + 8.0 + b <= w {
            let more = (w - a - 8.0 - b) / 2.0;
            (rect(x, y, a + more, 48.0), rect(x + a + more + 8.0, y, b + more, 48.0), y + 48.0)
        } else { (rect(x, y, w, 48.0), rect(x, y + 56.0, w, 48.0), y + 104.0) };
        self.extra(Act::Check, first, (12.0, 8.0), on, on);
        self.extra(Act::Settings, second, (12.0, 8.0), on, on);
        end
    }

    /// Moves everything from `from` on.
    fn shift(&mut self, from: usize, dy: f32) {
        for i in &mut self.items[from..] {
            match i { Item::Fill(r, ..) | Item::Line(r, ..) | Item::Text(r, ..) | Item::Svg(r, ..) | Item::Hit(_, r) => r.y += dy }
        }
    }
}

/// What goes where in a window of `w` x `h` (in units of 1/96 inch), and how far it scrolls.
fn layout(app: &App, w: f32, h: f32, measure: Measure) -> (Vec<Item>, f32) {
    let mut p = Sheet { app, c: Look::new(app), items: vec![], measure };
    let reach = if app.page == Page::Live { live(&mut p, w, h); 0.0 } else { start(&mut p, w, h) };
    (p.items, reach)
}

const RAIL: f32 = 290.0;
const TABS: f32 = 56.0;
/// From this width on the ways are a rail at the left, not tabs on top.
const WIDE: f32 = 720.0;

/// The start window; returns how far it scrolls.
fn start(p: &mut Sheet, w: f32, h: f32) -> f32 {
    if p.app.page == Page::Settings { return prefs::page(p, w, h) }
    let wide = w >= WIDE;
    let stage = if wide { rect(RAIL, 0.0, w - RAIL, h) } else { rect(0.0, TABS, w, h - TABS) };
    let (top, side, bottom) = if wide { (26.0, 36.0, 30.0) } else { (16.0, 20.0, 22.0) };
    p.fill(stage, 0.0, p.c.stage);
    let from = p.items.len();
    let (x, col, room) = (stage.x + side, stage.w - 2.0 * side, stage.h - top - bottom);
    let app = p.app;
    let used = match &app.page {
        Page::Check => results(p, x, col, wide),
        Page::Help(t) => setup(p, x, col, w, t),
        Page::List => match &app.missing {
            Some(t) if app.found.is_empty() => setup(p, x, col, w, t),
            _ => list(p, x, col, room, wide, None),
        },
        Page::Busy(what) => list(p, x, col, room, wide, Some(what)),
        Page::Live | Page::Settings => 0.0,
    };
    let reach = scrolled(p, from, stage, top, used, room, true);
    ways(p, w, h, wide);
    reach
}

/// Moves what was drawn at the top of the page to its place in the stage, `used` high where there is
/// `room`. Returns how far that scrolls.
fn scrolled(p: &mut Sheet, from: usize, stage: Rect, top: f32, used: f32, room: f32, middle: bool) -> f32 {
    let reach = (used - room).max(0.0);
    let scroll = p.app.scroll.min(reach);
    p.shift(from, stage.y + top + if reach > 0.0 { -scroll } else if middle { (room - used) / 2.0 } else { 0.0 });
    if reach > 0.0 {
        let bar = stage.h * stage.h / (stage.h + reach);
        let y = stage.y + (stage.h - bar) * scroll / reach;
        p.fill(rect(stage.x + stage.w - 7.0, y + 3.0, 4.0, bar - 6.0), 2.0, fade(if p.app.page == Page::Settings { p.c.ink } else { p.c.on }, 0.4));
    }
    reach
}

/// The three ways: a rail, or tabs that cover what was scrolled under them.
fn ways(p: &mut Sheet, w: f32, h: f32, wide: bool) {
    let (rail, ink, soft) = (p.c.rail, p.c.ink, p.c.soft);
    p.fill(if wide { rect(0.0, 0.0, RAIL, h) } else { rect(0.0, 0.0, w, TABS) }, 0.0, rail);
    if wide {
        p.svg(rect(24.0, 22.0, 44.0, 44.0), (100.0, 100.0), art::PEEK);
        let name = rect(80.0, 22.0, RAIL - 100.0, 44.0).fit((596.0, 80.0));
        p.svg(name, (596.0, 80.0), if p.c.dark { art::NAME_WHITE } else { art::NAME_DARK });
    }
    let mut y = 92.0;
    let tab = (w - 24.0 - 8.0) / 3.0;
    for (i, way) in WAYS.into_iter().enumerate() {
        let (act, on) = (Act::Way(way), p.app.way == way);
        let front = if on { p.c.on } else { ink };
        let (mut path, mut about) = (way.icon(), std::borrow::Cow::from(way.about()));
        if p.app.page == Page::Check {
            let (mark, bad) = check::total(way, &p.app.checks);
            (path, about) = match mark {
                Mark::Wait => ("M16 5a11 11 0 1 0 11 11", "Checking…".into()),
                Mark::Bad => ("M16 4a12 12 0 1 0 0 24 12 12 0 0 0 0-24zM16 10v7M16 21.500v.1", things(bad).into()),
                Mark::Ok | Mark::Note => ("M16 4a12 12 0 1 0 0 24 12 12 0 0 0 0-24zM11 16.500l3.500 3.500 7-8", "Ready".into()),
                Mark::Unsure => ("M16 4a12 12 0 1 0 0 24 12 12 0 0 0 0-24zM11 16h10", if way == Way::Air { "This PC is ready" } else { "Plug in your iPhone to check" }.into()),
            };
        }
        let back = if on { p.c.stage } else { rail };
        if wide {
            let (tx, tw) = (RAIL - 208.0, 194.0);
            let ah = (p.measure)(&about, 14.0, Font::Plain, tw).1;
            let r = rect(20.0, y, RAIL - 20.0, (49.0 + ah).max(92.0));
            p.joined(act, r, back, front, on);
            p.icon(rect(36.0, r.y, 32.0, r.h), 32.0, path, 32.0, 2.4, front);
            let ty = r.y + (r.h - 25.0 - ah) / 2.0;
            p.text(rect(tx, ty, tw, 23.0), way.name(), 20.0, Font::Name, front, At::Line);
            p.text(rect(tx, ty + 25.0, tw, ah), &about, 14.0, Font::Plain, if on { front } else { soft }, At::Top);
            y += r.h + 6.0;
        } else {
            let r = rect(12.0 + i as f32 * (tab + 4.0), 4.0, tab, 52.0);
            p.filled(act, r, 16.0, back, front);
            p.fill(rect(r.x, r.y + 16.0, r.w, r.h - 16.0 + on as u8 as f32), 0.0, mix(back, front, p.warmth(act).0));
            let tw = p.width(way.name(), 16.0, Font::Name) + 1.0;
            let ix = r.x + (r.w - tw - 27.0) / 2.0;
            p.icon(rect(ix, r.y, 20.0, r.h), 20.0, path, 32.0, 2.4, front);
            p.text(rect(ix + 27.0, r.y, tw + 4.0, r.h), way.name(), 16.0, Font::Name, front, At::Line);
        }
    }
    if wide {
        let line = "Cable and Wi-Fi need iOS 27 or later.";
        let mut y = h - 22.0;
        if h >= 610.0 {
            let lh = (p.measure)(line, 13.0, Font::Plain, RAIL - 44.0).1;
            p.text(rect(24.0, y - lh, RAIL - 44.0, lh), line, 13.0, Font::Plain, soft, At::Top);
            y -= lh + 12.0;
        }
        p.extra(Act::Check, rect(20.0, y - 104.0, RAIL - 40.0, 48.0), (16.0, 12.0), p.c.line, ink);
        p.extra(Act::Settings, rect(20.0, y - 48.0, RAIL - 40.0, 48.0), (16.0, 12.0), p.c.line, ink);
    }
}

fn things(n: usize) -> String { format!("{n} {} to fix", if n == 1 { "thing" } else { "things" }) }

/// The drawing and the phones found, or that one is being looked for or `busy` starting.
fn list(p: &mut Sheet, x: f32, w: f32, room: f32, wide: bool, busy: Option<&'static str>) -> f32 {
    let app = p.app;
    let on = p.c.on;
    let from = p.items.len();
    let has = busy.is_some() || !app.found.is_empty();
    let (title, line) = match (busy, app.found.len()) {
        (Some("Connecting"), _) => ("Starting…", "Keep the iPhone unlocked."),
        (Some(what), _) => ("Starting…", what),
        (_, 0) => ("Looking for your iPhone…", match app.way {
            Way::Cable => "Plug it in and unlock it.",
            Way::Wifi => "Keep it unlocked and on the same Wi-Fi as this PC.",
            Way::Air => "",
        }),
        (_, 1) => ("Your iPhone is here", ""),
        _ => ("Choose your iPhone", ""),
    };
    let mut y = p.para(x, 0.0, w, title, if wide { 32.0 } else { 26.0 }, Font::Name, on);
    if !line.is_empty() { y = p.para(x, y + 14.0, w.min(400.0), line, 16.0, Font::Plain, on) }
    if busy.is_some() {
        p.button(Act::Back, x, y + 14.0, 48.0, "Cancel", true);
        y += 62.0;
    } else {
        for (i, d) in app.found.iter().enumerate().take(u8::MAX as usize) { y = card(p, x, y + 14.0, w, i as u8, d) }
        if !wide { y = p.extras(x, y + 14.0, w) }
    }
    // The picture gets what is left.
    let height = (room - y - 20.0).max(130.0);
    p.shift(from, height + 20.0);
    let r = rect(x, (height - height.min(330.0)) / 2.0, w, height.min(330.0)).fit(art::SCENE);
    let s = art::scene(&p.c.art, app.way, has, busy.is_some());
    p.svg(r, art::SCENE, s);
    let dim = 1.0 - app.progress();
    if busy.is_some() && dim > 0.0 {
        let k = r.w / art::SCENE.0;
        p.fill(rect(r.x + 258.0 * k, r.y + 24.0 * k, 292.0 * k, 202.0 * k), 10.0 * k, fade(p.c.art.off, dim));
    }
    height + 20.0 + y
}

/// A phone to start; returns where its card ends.
fn card(p: &mut Sheet, x: f32, y: f32, w: f32, i: u8, d: &Device) -> f32 {
    let (rail, ink) = (p.c.rail, p.c.ink);
    let go = p.width("Start", 15.0, Font::Bold) + 44.0;
    let tw = w - 20.0 - 24.0 - 16.0 - 16.0 - go - 14.0;
    let ah = (p.measure)(d.about, 14.0, Font::Plain, tw).1;
    let r = rect(x, y, w, (48.0 + ah).max(76.0));
    p.filled(Act::Device(i), r, 18.0, rail, ink);
    p.svg(rect(x + 20.0, y + (r.h - 40.0) / 2.0, 24.0, 40.0), (24.0, 40.0), art::phone(ink, p.c.bright));
    let ty = y + (r.h - 24.0 - ah) / 2.0;
    p.text(rect(x + 60.0, ty, tw, 24.0), &d.name, 19.0, Font::Name, ink, At::Line);
    p.text(rect(x + 60.0, ty + 24.0, tw, ah), d.about, 14.0, Font::Plain, p.c.soft, At::Top);
    let label = rect(x + w - 14.0 - go, y + (r.h - 48.0) / 2.0, go, 48.0);
    p.fill(label, 12.0, p.c.button);
    p.text(label, "Start", 15.0, Font::Bold, p.c.label, At::Middle);
    y + r.h
}

pub const APPLE_APP: &str = "ms-windows-store://pdp/?productid=9NP83LWLPZ9K";
/// Where Windows N gets its video support.
pub const WINDOWS_PARTS: &str = "ms-settings:optionalfeatures";
pub const HEVC: &str = "ms-windows-store://pdp/?productid=9NMZLZ57R3T7";

/// Stands for the name this PC has on the iPhone, which can be changed.
const TAP_NAME: &str = "Tap Pocketwide.";

/// A page that explains one thing to do.
pub struct Help {
    /// Which part of the cable setup it is.
    stage: Option<usize>,
    pic: Pic,
    title: &'static str,
    steps: &'static [&'static str],
    /// A button and what it opens.
    pub link: Option<(&'static str, &'static str)>,
    after: &'static str,
}

/// What to do about each thing that can hold mirroring up.
pub fn advice(t: &Trouble) -> Help {
    let help = |stage, pic, title, steps| Help { stage, pic, title, steps, link: None, after: "This page moves on by itself when it’s done." };
    match t {
        Trouble::NoAppleApp => Help { link: Some(("Open Microsoft Store", APPLE_APP)), ..help(Some(0), Pic::Get, "Get Apple’s free app", &[
            "This PC needs “Apple Devices” to talk to an iPhone. Apple makes it, and it’s free.",
            "Open the Microsoft Store below and press Get.",
            "Open Apple Devices and leave it running while you use the cable.",
        ]) },
        Trouble::NoPhone => help(Some(1), Pic::Plug, "Plug in your iPhone", &[
            "Connect the iPhone to this PC with its USB cable.",
            "Unlock the iPhone.",
            "Nothing happens? Try another USB port or cable. Some cables only charge.",
        ]),
        Trouble::Trust => help(Some(2), Pic::Trust, "Tap Trust on your iPhone", &[
            "Unlock the iPhone. It asks “Trust This Computer?”",
            "Tap Trust and type your passcode.",
            "No question? Unplug the cable and plug it in again.",
        ]),
        Trouble::Locked => help(Some(2), Pic::Lock, "Unlock your iPhone", &[
            "Use Face ID, Touch ID or your passcode.",
            "Keep it unlocked while you play.",
        ]),
        Trouble::OldIos(_) => help(None, Pic::Net, "Your iPhone needs an update", &[
            "Cable and Wi-Fi need iOS 27 or later. Older versions can’t send their screen this way.",
            "On the iPhone, open Settings, General, Software Update.",
            "Can’t update? Try AirPlay instead.",
        ]),
        Trouble::DeveloperMode => Help { after: "Apple asks for this before any app may show the screen. You can turn it off again any time.", ..help(Some(3), Pic::Developer, "Turn on Developer Mode", &[
            "On the iPhone, open Settings, then Privacy & Security.",
            "Scroll to the very bottom and tap Developer Mode.",
            "Switch it on. The iPhone restarts.",
            "Unlock it again and tap Turn On.",
        ]) },
        Trouble::WifiSetup => help(None, Pic::Plug, "Plug in the cable once", &[
            "Wi-Fi needs a quick setup over the cable, only the first time.",
            "Connect the iPhone to this PC and unlock it.",
            "Unplug it when you see its screen here.",
        ]),
        Trouble::NotOnWifi => help(None, Pic::Net, "Can’t find your iPhone", &[
            "Unlock the iPhone and check that it uses the same Wi-Fi as this PC.",
            "Guest and public Wi-Fi often block this. Use your home Wi-Fi.",
            "Turn off any VPN on both.",
            "Still nothing? Plug in the cable for a moment.",
        ]),
        Trouble::NoDecoder if crate::mf::missing() => Help { link: Some(("Open Windows settings", WINDOWS_PARTS)), after: "Then open Pocketwide again.", ..help(None, Pic::Get, "Add video support to Windows", &[
            "This edition of Windows (its name ends in N) comes without video support. Microsoft offers it for free.",
            "In Optional features, press “View features” or “Add a feature”.",
            "Find “Media Feature Pack”, add it, and restart the PC.",
        ]) },
        Trouble::NoDecoder => Help { link: Some(("Open Microsoft Store", HEVC)), ..help(None, Pic::Get, "Add video support to Windows", &[
            "Windows needs “HEVC Video Extensions” to show the iPhone’s picture. This PC doesn’t have it yet.",
            "Get it from the Microsoft Store. Microsoft charges US$0.99 or similar.",
        ]) },
        Trouble::Download => help(None, Pic::Get, "Can’t download Apple’s files", &[
            "The first time, Pocketwide downloads 20 MB. Check that this PC is online.",
        ]),
        Trouble::AirPlay => Help { after: "Your iPhone then shows up here, and you press Start. If Windows asks about network access, choose Allow.", ..help(None, Pic::Air, "Start from your iPhone", &[
            "Put the iPhone on the same Wi-Fi as this PC.",
            "Swipe down from the top right corner of its screen.",
            "Tap Screen Mirroring, the two overlapping rectangles.",
            TAP_NAME,
        ]) },
        Trouble::Other(_) => Help { after: "Pocketwide keeps trying.", ..help(None, Pic::Plug, "Something went wrong", &[
            "Unlock the iPhone. If it’s on the cable, unplug it and plug it in again.",
            "Still stuck? Restart the iPhone.",
        ]) },
    }
}

/// Numbered steps and a picture.
fn setup(p: &mut Sheet, x: f32, w: f32, window: f32, t: &Trouble) -> f32 {
    let Help { stage, pic, title, steps, link, after } = advice(t);
    let from = p.items.len();
    let show = window >= 900.0;
    let col = if show { w - 246.0 } else { w };
    let on = p.c.on;
    let mut y = 0.0;
    if let (Some(at), Way::Cable) = (stage, p.app.way) {
        let bw = (col - 24.0) / 4.0;
        let mut end = 0.0_f32;
        for (i, name) in ["Apple’s app", "Plug in", "Trust", "Developer Mode"].into_iter().enumerate() {
            let bx = x + i as f32 * (bw + 8.0);
            p.fill(rect(bx, 0.0, bw, 7.0), 3.5, fade(if p.c.dark { p.c.bright } else { INK }, if i <= at { 1.0 } else { 0.22 }));
            end = end.max(p.para(bx, 14.0, bw, name, 13.0, if i == at { Font::Bold } else { Font::Plain }, on));
        }
        y = end + 18.0;
    }
    y = p.para(x, y, col, title, if window >= WIDE { 32.0 } else { 26.0 }, Font::Name, on) + 18.0;
    for (i, s) in steps.iter().enumerate() {
        let dot = rect(x, y, 28.0, 28.0);
        p.fill(dot, 9.0, p.c.art.line);
        p.text(dot, &(i + 1).to_string(), 16.0, Font::Name, p.c.stage, At::Middle);
        let s = if *s == TAP_NAME { format!("Tap {}.", p.app.set.airplay_name()) } else { s.to_string() };
        y = p.para(x + 42.0, y + 3.0, col - 42.0, &s, 16.0, Font::Plain, on).max(y + 28.0) + 14.0;
    }
    y += 4.0;
    if let Trouble::Other(detail) = t { y = p.para(x, y, col, detail, 13.0, Font::Plain, on) + 18.0 }
    // One row, or more when it is narrow.
    let mut bx = x;
    let buttons = [
        link.map(|l| (Act::Link, l.0, true)), matches!(t, Trouble::Other(_)).then_some((Act::OpenLog, "Open log file", false)),
        p.app.from_check.then_some((Act::Again, "Back to the results", false)),
    ];
    for (a, label, main) in buttons.into_iter().flatten() {
        if bx > x && bx + p.width(label, 15.0, Font::Bold) + 44.0 > x + col { (bx, y) = (x, y + 60.0) }
        bx += p.button(a, bx, y, 50.0, label, main) + 10.0;
    }
    if bx > x { y += 68.0 }
    y = p.para(x, y, col, after, 14.0, Font::Plain, on);
    if window < WIDE && !p.app.from_check { y = p.extras(x, y + 18.0, col) }
    if !show { return y }
    let total = y.max(art::HELP.1);
    p.shift(from, (total - y) / 2.0);
    let r = rect(x + w - 210.0, (total - 400.0) / 2.0, 210.0, 400.0);
    let s = art::help(&p.c.art, pic);
    p.svg(r, art::HELP, s);
    for &(wx, wy, size, s, ink) in pic.words() {
        use art::WordInk::*;
        let c = match ink { Dark | Left => INK, Soft => rgb(0x5E5B66), White => WHITE };
        let place = if ink == Left { rect(r.x + wx, r.y + wy - 12.0, 110.0, 24.0) } else { rect(r.x + wx - 80.0, r.y + wy - 12.0, 160.0, 24.0) };
        p.text(place, s, size, if ink == Soft { Font::Plain } else { Font::Bold }, c, if ink == Left { At::Line } else { At::Middle });
    }
    total
}

/// What "Check my setup" found, for the chosen way.
fn results(p: &mut Sheet, x: f32, w: f32, wide: bool) -> f32 {
    let (way, on) = (p.app.way, p.c.on);
    let rows = check::rows(way, &p.app.checks);
    let (mark, bad) = check::total(way, &p.app.checks);
    let title = match mark { Mark::Wait => "Checking…".into(), Mark::Bad => things(bad), Mark::Unsure => "This PC is ready".into(), _ => "Ready to stream".to_owned() };
    let line = match mark {
        Mark::Wait => "This takes a few seconds.".into(),
        Mark::Ok | Mark::Note => format!("Everything passed for {}. How smooth it runs shows once you stream.", way.name()),
        _ if way == Way::Air => "The rest is known once you start Screen Mirroring on the iPhone.".into(),
        _ if rows.iter().any(|r| r.1 == Mark::Unsure) && rows.iter().all(|r| r.0 != check::TRUST || r.1 == Mark::Unsure) => "Plug in your iPhone to check the rest.".into(),
        _ => format!("Then you can stream with {}.", way.name()),
    };
    let mut y = p.para(x, 0.0, w, &title, if wide { 32.0 } else { 26.0 }, Font::Name, on) + 4.0;
    y = p.para(x, y, w, &line, 15.0, Font::Plain, on) + 14.0;

    let (back, ink, soft) = (p.c.rail, p.c.ink, p.c.soft);
    for &(i, _, words) in rows.iter().filter(|r| r.1 == Mark::Bad) {
        let c = &CHECKS[i];
        let label = c.link.map(|l| l.0).or(check::how(i, words).map(|_| "Show how"));
        let bw = label.map_or(0.0, |l| p.width(l, 15.0, Font::Bold) + 32.0);
        let tw = w - 60.0 - bw - if bw > 0.0 { 12.0 } else { 0.0 };
        let th = (p.measure)(words, 14.0, Font::Plain, tw).1;
        let r = rect(x, y, w, (38.0 + th).max(60.0));
        p.fill(r, 16.0, back);
        sign(p, rect(x + 16.0, y, 22.0, r.h), Mark::Bad);
        let ty = y + (r.h - 22.0 - th) / 2.0;
        p.text(rect(x + 50.0, ty, tw, 22.0), c.name, 17.0, Font::Name, ink, At::Line);
        p.text(rect(x + 50.0, ty + 22.0, tw, th), words, 14.0, Font::Plain, soft, At::Top);
        if let Some(label) = label {
            let b = rect(x + w - 10.0 - bw, y + (r.h - 44.0) / 2.0, bw, 44.0);
            p.filled(Act::Fix(i as u8), b, 11.0, p.c.button, p.c.label);
            p.text(b, label, 15.0, Font::Bold, p.c.label, At::Middle);
        }
        y += r.h + 8.0;
    }
    if bad > 0 { y += 6.0 }

    // Both cards end at the same height when they are side by side.
    let cw = if wide { (w - 10.0) / 2.0 } else { w };
    let mut ends = vec![];
    let from = p.items.len();
    for (k, name) in ["This PC", "Your iPhone"].into_iter().enumerate() {
        let (cx, top) = if wide { (x + k as f32 * (cw + 10.0), y) } else { (x, ends.last().map_or(y, |e| e + 10.0)) };
        p.fill(rect(cx, top, cw, 0.0), 16.0, back);
        p.text(rect(cx + 16.0, top + 10.0, cw - 30.0, 24.0), name, 17.0, Font::Name, ink, At::Line);
        let mut cy = top + 37.0;
        for &(i, m, words) in rows.iter().filter(|r| CHECKS[r.0].phone == (k == 1)) {
            sign(p, rect(cx + 16.0, cy + 4.0, 22.0, 22.0), m);
            let nw = cw - 62.0;
            let end = p.para(cx + 48.0, cy + 4.0, nw, CHECKS[i].name, 15.0, Font::Plain, ink);
            cy = if matches!(m, Mark::Note | Mark::Unsure) && !words.is_empty() { p.para(cx + 48.0, end, nw, words, 13.0, Font::Plain, soft) + 4.0 } else { (end + 4.0).max(cy + 30.0) };
        }
        ends.push(cy + 10.0);
    }
    let last = ends.iter().copied().fold(0.0, f32::max);
    let mut k = 0;
    for i in &mut p.items[from..] {
        if let Item::Fill(r, ..) = i { r.h = if wide { last } else { ends[k] } - r.y; k += 1 }
    }
    y = last + 14.0;
    let done = if mark == Mark::Ok { "Choose your phone" } else { "Back to phone list" };
    let bw = p.button(Act::Back, x, y, 48.0, done, true);
    let again = p.width("Check again", 15.0, Font::Bold) + 44.0;
    let (ax, ay) = if bw + 10.0 + again <= w { (x + bw + 10.0, y) } else { (x, y + 58.0) };
    let bw = p.button(Act::Again, ax, ay, 48.0, "Check again", false);
    let save = p.width("Save log file", 15.0, Font::Bold) + 44.0;
    let (sx, sy) = if ax + bw + 10.0 + save <= x + w { (ax + bw + 10.0, ay) } else { (x, ay + 58.0) };
    p.button(Act::Scan, sx, sy, 48.0, "Save log file", false);
    let about = p.app.saved.clone().unwrap_or("Something fails? Save log file checks all three ways and writes the reasons to a file on your desktop.".into());
    p.para(x, sy + 60.0, w, &about, 14.0, Font::Plain, on)
}

fn sign(p: &mut Sheet, r: Rect, m: Mark) {
    let (soft, dark) = (p.c.soft, p.c.dark);
    let full = |light, night| Some(rgb(if dark { night } else { light }));
    let (fill, path) = match m {
        Mark::Ok => (full(0x1F6FC4, 0x6BB8FF), "M6.500 11.500l3 3 6-7"),
        Mark::Bad => (full(0xC2300F, 0xFFCB45), "M11 6v6M11 15.500v.1"),
        Mark::Note => (None, "M11 10.500v5M11 6.500v.1"),
        Mark::Unsure => (None, "M7 11h8"),
        Mark::Wait => (None, "M0 0"),
    };
    let ink = if fill.is_none() { soft } else if dark { INK } else { WHITE };
    p.svg(r.square(22.0), (22.0, 22.0), art::sign(fill, fill.unwrap_or(soft), m == Mark::Wait, path, ink));
}

/// Everything over the stream.
fn live(p: &mut Sheet, w: f32, h: f32) {
    let app = p.app;
    if app.lost || app.locked { return over(p, w, h) }
    if app.set.speed && !app.speed.is_empty() {
        let r = rect(12.0, 12.0, (p.width(&app.speed, 13.0, Font::Semi) + 24.0).min(w - 24.0), 29.0);
        p.fill(r, 9.0, fade(INK, 0.88));
        p.text(r, &app.speed, 13.0, Font::Semi, WHITE, At::Middle);
    }
    if let Some(t) = app.toast_shown() {
        let most = 420.0_f32.min(w - 24.0) - 36.0;
        let (tw, th) = (p.measure)(t, 15.0, Font::Semi, most);
        let tw = tw.ceil().min(most) + 1.0;
        let top = if app.set.speed { 50.0 } else { 14.0 }; // below the frame rate
        let r = rect((w - tw) / 2.0 - 18.0, top, tw + 36.0, th + 22.0);
        p.fill(r, 12.0, INK);
        p.text(rect(r.x + 18.0, r.y, tw, r.h), t, 15.0, Font::Semi, WHITE, At::Middle);
    }
    if !app.controls_shown() { return }

    if app.control {
        // Only two buttons at the side: the dock would cover what someone wants to tap.
        let y = h / 2.0 - 66.0;
        p.fill(rect(w - 76.0, y, 68.0, 132.0), 16.0, fade(INK, 0.92));
        tool(p, Act::Control, rect(w - 72.0, y + 4.0, 60.0, 62.0), art::CONTROL, "Stop", true, false);
        tool(p, Act::Homescreen, rect(w - 72.0, y + 66.0, 60.0, 62.0), art::HOME, "Home", false, false);
        return;
    }

    let row = w >= 740.0;
    let (dw, dh) = if row { (720.0, 66.0) } else { ((w - 16.0).min(360.0), 120.0) };
    let dock = rect((w - dw) / 2.0, h - 12.0 - dh, dw, dh);
    let roomy = h >= if row { 380.0 } else { 440.0 };
    if app.menu { menu(p, w, h, &dock, roomy) }
    if app.menu && !roomy { return }
    p.fill(dock, 20.0, fade(INK, 0.94));
    let (x, y) = (dock.x + 6.0, dock.y + 6.0);
    let line = if row { 54.0 } else { 48.0 };
    let bye = rect(x, y + (line - 48.0) / 2.0, p.width("Disconnect", 15.0, Font::Bold) + 32.0, 48.0);
    p.filled(Act::Back, bye, 14.0, WHITE, INK);
    p.text(bye, "Disconnect", 15.0, Font::Bold, INK, At::Middle);
    let mute = rect(bye.x + bye.w + 8.0, bye.y, 44.0, 48.0);
    p.clear(Act::Mute, mute, 14.0, WHITE);
    let volume = if app.set.muted { 0 } else { app.set.volume };
    p.icon(mute, 24.0, if volume == 0 { art::SILENT } else { art::LOUD }, 24.0, 2.0, WHITE);
    let tools = if row { 68.0 } else { (dw - 12.0) / 5.0 };
    let end = if row { dock.x + dw - 6.0 - 5.0 * tools - 6.0 } else { dock.x + dw - 6.0 };
    let from = mute.x + mute.w + 8.0;
    let slide = rect(from, bye.y + 2.0, end - 12.0 - from, 44.0);
    p.slider(slide, volume, p.c.bright, fade(WHITE, 0.3));

    let (tx, ty) = if row { (end + 6.0, y) } else { (x, y + 54.0) };
    let icons = [
        (Act::Control, art::CONTROL, "Control"), (Act::Turn, art::TURN, "Turn"), (Act::Shot, art::PHOTO, "Photo"), (Act::Menu, art::SETTINGS, "Settings"),
        if app.fullscreen { (Act::Full, art::WINDOW, "Window") } else { (Act::Full, art::FULL, "Fullscreen") },
    ];
    for (i, (a, path, name)) in icons.into_iter().enumerate() {
        let gray = a == Act::Control && app.way == Way::Air;
        tool(p, a, rect(tx + i as f32 * tools, ty, tools, 54.0), path, name, a == Act::Menu && app.menu, gray);
    }
}

/// An icon with its name under it.
fn tool(p: &mut Sheet, a: Act, r: Rect, path: &str, name: &str, on: bool, gray: bool) {
    let c = if on { INK } else if gray { rgb(0x8F8B98) } else { WHITE };
    if on { p.filled(a, r, 14.0, p.c.bright, INK) } else { p.clear(a, r, 14.0, WHITE) }
    let y = r.y + (r.h - 40.0) / 2.0;
    p.icon(rect(r.x, y, r.w, 22.0), 22.0, path, 24.0, 2.0, c);
    p.text(rect(r.x, y + 25.0, r.w, 17.0), name, 12.0, Font::Semi, c, At::Middle);
}

fn menu(p: &mut Sheet, w: f32, h: f32, dock: &Rect, roomy: bool) {
    let app = p.app;
    let mw = 312.0_f32.min(w - 8.0);
    let col = mw - 32.0;
    let hint = if app.set.sharp { "Sharpest picture, for the cable and good Wi-Fi." } else { "Use this when the picture stutters. Fast scenes look softer." };
    let auto = "With AirPlay, the iPhone picks the picture quality by itself.";
    let air = app.way == Way::Air;
    let hh = if air { (p.measure)(auto, 14.0, Font::Plain, col - 34.0).1 } else { 81.0 + if roomy { 8.0 + (p.measure)(hint, 13.0, Font::Plain, col).1 } else { 0.0 } };
    let mh = 32.0 + hh + 2.0 * (12.0 + 44.0);
    let x = (dock.x + dock.w - mw).max(4.0);
    let bottom = if roomy { dock.y - 8.0 } else { h - 6.0 };
    let m = rect(x, bottom - mh, mw, mh);
    p.fill(m, 20.0, INK);
    let (x, mut y) = (m.x + 16.0, m.y + 16.0);
    if air {
        p.text(rect(x, y, col - 34.0, hh), auto, 14.0, Font::Plain, SOFT, At::Top);
    } else {
        p.text(rect(x, y, col - 40.0, 21.0), "Picture quality", 15.0, Font::Bold, WHITE, At::Line);
        p.fill(rect(x, y + 29.0, col, 52.0), 13.0, rgb(0x34323A));
        let half = (col - 12.0) / 2.0;
        for (i, (a, name, on)) in [(Act::Sharp, "Best", app.set.sharp), (Act::Light, "Lighter", !app.set.sharp)].into_iter().enumerate() {
            let r = rect(x + 4.0 + i as f32 * (half + 4.0), y + 33.0, half, 44.0);
            if on { p.filled(a, r, 10.0, p.c.bright, INK) } else { p.clear(a, r, 10.0, WHITE) }
            p.text(r, name, 15.0, Font::Bold, if on { INK } else { WHITE }, At::Middle);
        }
        if roomy { p.para(x, y + 89.0, col, hint, 13.0, Font::Plain, SOFT); }
    }
    y += hh + 12.0;
    for (a, name, on) in [(Act::Top, "Keep window on top", app.set.top), (Act::Speed, "Show frame rate", app.set.speed)] {
        p.clear(a, rect(x - 8.0, y, col + 16.0, 44.0), 10.0, WHITE);
        p.text(rect(x, y, col - 58.0, 44.0), name, 15.0, Font::Bold, WHITE, At::Line);
        let track = rect(x + col - 46.0, y + 8.0, 46.0, 28.0);
        p.fill(track, 14.0, if on { p.c.bright } else { rgb(0x57545F) });
        p.fill(rect(if on { track.x + 22.0 } else { track.x + 4.0 }, track.y + 4.0, 20.0, 20.0), 10.0, if on { INK } else { WHITE });
        y += 56.0;
    }
    let close = rect(m.x + mw - 50.0, m.y + 3.0, 44.0, 40.0);
    p.clear(Act::CloseMenu, close, 12.0, WHITE);
    p.icon(close, 18.0, art::CLOSE, 18.0, 2.0, WHITE);
}

/// The phone is locked or gone: the last picture stays, dim, behind a card.
fn over(p: &mut Sheet, w: f32, h: f32) {
    p.fill(rect(0.0, 0.0, w, h), 0.0, fade(rgb(0), 0.72));
    let (title, text, pic) = if p.app.lost && !p.app.locked {
        ("Connection lost", if p.app.way == Way::Cable { "Check the cable. The picture comes back by itself." } else { "Check the Wi-Fi. The picture comes back by itself." }, art::CUT_OFF)
    } else { ("Your iPhone is locked", "Unlock it to keep going.", art::ASLEEP) };
    let cw = 400.0_f32.min(w - 32.0);
    let col = cw - 52.0;
    let peek = if h >= 364.0 { 94.0 } else { 0.0 };
    let (th, bh) = ((p.measure)(title, 25.0, Font::Name, col).1, (p.measure)(text, 16.0, Font::Plain, col).1);
    let r = rect((w - cw) / 2.0, (h - (52.0 + peek + th + 10.0 + bh + 66.0)) / 2.0, cw, 52.0 + peek + th + 10.0 + bh + 66.0);
    p.fill(r, 22.0, p.c.rail);
    let (x, mut y) = (r.x + 26.0, r.y + 26.0);
    if peek > 0.0 { p.svg(rect(x, y, 84.0, 84.0), (100.0, 100.0), pic) }
    y = p.para(x, y + peek, col, title, 25.0, Font::Name, p.c.ink) + 10.0;
    y = p.para(x, y, col, text, 16.0, Font::Plain, p.c.ink) + 18.0;
    p.button(Act::Back, x, y, 48.0, "Back to phone list", true);
}

pub struct Painter {
    d2d: ID2D1DeviceContext5,
    write: IDWriteFactory,
    /// The app's own fonts, or None when Windows could not load them.
    fonts: Option<IDWriteFontCollection>,
    brush: ID2D1SolidColorBrush,
    formats: HashMap<(u32, u8, u8), IDWriteTextFormat>,
    drawings: HashMap<String, ID2D1SvgDocument>,
}

impl Painter {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateDevice(&device.cast::<IDXGIDevice>()?)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let fonts = own_fonts(&write).inspect_err(|e| crate::phone::log(&format!("fonts: {e}; using Segoe UI"))).ok();
            let brush = d2d.CreateSolidColorBrush(&INK, None)?;
            Ok(Self { d2d: d2d.cast()?, write, fonts, brush, formats: HashMap::new(), drawings: HashMap::new() })
        }
    }

    fn format(&mut self, size: f32, font: Font, at: At) -> Result<IDWriteTextFormat> {
        let key = (size.to_bits(), font as u8, at as u8);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let weight = match font { Font::Plain => DWRITE_FONT_WEIGHT_NORMAL, Font::Semi => DWRITE_FONT_WEIGHT_SEMI_BOLD, _ => DWRITE_FONT_WEIGHT_BOLD };
        let family = match (&self.fonts, font) { (None, _) => w!("Segoe UI"), (_, Font::Name) => w!("Gabarito"), _ => w!("Figtree") };
        let f = unsafe {
            let f = self.write.CreateTextFormat(
                family, self.fonts.as_ref(), weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"),
            )?;
            let line = size * match font { Font::Name => 1.12, _ if size < 15.0 => 1.35, _ => 1.4 };
            // Puts the capitals in the middle of the line.
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line / 2.0 + size * 0.35)?;
            match at {
                At::Top => {}
                At::Middle => {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
                At::Line => {
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    let sign = self.write.CreateEllipsisTrimmingSign(&f)?;
                    f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
                }
            }
            f
        };
        self.formats.insert(key, f.clone());
        Ok(f)
    }

    fn size(&mut self, s: &str, size: f32, font: Font, width: f32) -> Result<(f32, f32)> {
        unsafe {
            let format = self.format(size, font, At::Top)?;
            let text = self.write.CreateTextLayout(&HSTRING::from(s), &format, width, 10_000.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            text.GetMetrics(&mut m)?;
            Ok((m.width, m.height))
        }
    }

    fn drawing(&mut self, s: &str, (w, h): (f32, f32)) -> Result<ID2D1SvgDocument> {
        if let Some(d) = self.drawings.get(s) { return Ok(d.clone()) }
        let d = unsafe {
            let stream = SHCreateMemStream(Some(s.as_bytes())).ok_or_else(Error::from_thread)?;
            self.d2d.CreateSvgDocument(&stream, D2D_SIZE_F { width: w, height: h })?
        };
        self.drawings.insert(s.to_owned(), d.clone());
        Ok(d)
    }

    /// Draws the app's controls over what is already on `surface`.
    pub fn paint(&mut self, surface: &IDXGISurface, hwnd: HWND, w: u32, h: u32) -> Result<()> {
        let scale = scale(hwnd);
        let me = std::cell::RefCell::new(self);
        let (items, clear) = app(|a| {
            a.notice();
            let measure = |s: &str, size, font, width| me.borrow_mut().size(s, size, font, width).unwrap_or((width, size * 1.4));
            let (items, reach) = layout(a, w as f32 / scale, h as f32 / scale, &measure);
            (a.scroll, a.reach) = (a.scroll.clamp(0.0, reach), reach);
            a.hits = hits(&items).map(|(act, r)| (act, r.scaled(scale))).collect();
            (items, (a.page != Page::Live).then(|| rgb(rail(a.dark))))
        });
        let me = me.into_inner();
        if items.is_empty() && clear.is_none() {
            return Ok(());
        }
        unsafe {
            let target = me.d2d.CreateBitmapFromDxgiSurface(surface, Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            }))?;
            me.d2d.SetDpi(96.0 * scale, 96.0 * scale);
            me.d2d.SetTarget(&target);
            me.d2d.BeginDraw();
            if let Some(c) = clear {
                me.d2d.Clear(Some(&c));
            }
            let place = |r: Rect| D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
            for item in items {
                match item {
                    Item::Fill(r, radius, c) => {
                        me.brush.SetColor(&c);
                        if radius == 0.0 {
                            me.d2d.FillRectangle(&place(r), &me.brush);
                        } else {
                            me.d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: place(r), radiusX: radius, radiusY: radius }, &me.brush);
                        }
                    }
                    Item::Line(r, radius, width, c) => {
                        me.brush.SetColor(&c);
                        me.d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: place(r), radiusX: radius, radiusY: radius }, &me.brush, width, None);
                    }
                    Item::Text(r, s, size, font, c, at) => {
                        let format = me.format(size, font, at)?;
                        me.brush.SetColor(&c);
                        let s: Vec<u16> = s.encode_utf16().collect();
                        me.d2d.DrawText(&s, &format, &place(r), &me.brush, None, 0, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
                    }
                    Item::Svg(r, size, s) => {
                        let d = me.drawing(&s, size)?;
                        let k = r.w / size.0;
                        me.d2d.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.x, M32: r.y });
                        me.d2d.DrawSvgDocument(&d);
                        me.d2d.SetTransform(&Matrix3x2::identity());
                    }
                    Item::Hit(..) => {}
                }
            }
            let done = me.d2d.EndDraw(None, None);
            me.d2d.SetTarget(None);
            done.map_err(|e| Error::new(e.code(), "drawing the controls"))
        }
    }
}

/// These stay where they are, over what is scrolled under them.
pub fn stays(a: Act) -> bool { matches!(a, Act::Way(_) | Act::Part(_) | Act::Close) }

/// The places to click, first those on top.
fn hits(items: &[Item]) -> impl Iterator<Item = (Act, Rect)> {
    let mut all: Vec<_> = items.iter().filter_map(|i| if let Item::Hit(a, r) = i { Some((*a, *r)) } else { None }).collect();
    all.sort_by_key(|h| !stays(h.0));
    all.into_iter()
}

/// Gabarito and Figtree from inside the exe.
fn own_fonts(write: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    unsafe {
        let write: IDWriteFactory5 = write.cast()?;
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let set = write.CreateFontSetBuilder()?;
        for data in [&include_bytes!("../assets/fonts/Gabarito.ttf")[..], include_bytes!("../assets/fonts/Figtree.ttf")] {
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(&write, data.as_ptr().cast(), data.len() as u32, None)?)?;
        }
        write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()
    }
}

/// How much larger than 1/96 inch this window's pixels should be.
pub fn scale(hwnd: HWND) -> f32 {
    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every control of every page must be reachable, inside the window, and apart from the others.
    #[test]
    fn controls_fit_at_every_size() {
        let troubles = || [
            Trouble::NoAppleApp, Trouble::NoPhone, Trouble::Trust, Trouble::Locked, Trouble::OldIos("26.1".into()),
            Trouble::DeveloperMode, Trouble::WifiSetup, Trouble::NotOnWifi, Trouble::NoDecoder, Trouble::Download,
            Trouble::AirPlay, Trouble::Other("x ".repeat(200)),
        ];
        let phone = Device { id: String::new(), name: "A phone with a very long name indeed".into(), about: "On the cable. Start sets up Wi-Fi" };
        let with = |page| App { page, ..App::new() };
        let mut pages: Vec<App> = [Page::List, Page::Busy("Connecting"), Page::Live, Page::Check].map(with).into();
        pages.extend(troubles().map(|t| with(Page::Help(t))));
        pages.extend(troubles().map(|t| App { from_check: true, ..with(Page::Help(t)) }));
        pages.extend(troubles().map(|t| App { missing: Some(t), ..with(Page::List) }));
        pages.push(App { found: vec![phone.clone(); 6], ..with(Page::List) });
        pages.push(App { found: vec![phone], ..with(Page::List) });
        pages.push(App { checks: [(Mark::Bad, ""); check::COUNT], ..with(Page::Check) });
        pages.push(App { checks: [(Mark::Note, ""); check::COUNT], ..with(Page::Check) });
        pages.push(App { control: true, ..with(Page::Live) });
        pages.push(App { lost: true, ..with(Page::Live) });
        pages.push(App { locked: true, ..with(Page::Live) });
        pages.extend((0..7).map(|part| App { part, asked: (part == 6).then_some(Act::Reset), ..with(Page::Settings) }));
        // Roughly how Figtree wraps.
        let measure = |s: &str, size: f32, _: Font, w: f32| {
            let all = s.chars().count() as f32 * size * 0.52;
            (all.min(w), (all / w).ceil() * size * 1.4)
        };
        let size = |s: (i32, i32)| (s.0 as f32, s.1 as f32);
        let sizes = [size(crate::MIN_LIVE), size(crate::MIN), (460.0, 800.0), (719.0, 560.0), (720.0, 560.0), (960.0, 640.0), (2560.0, 1440.0)];
        for mut app in pages {
            for (w, h) in sizes {
                if app.page != Page::Live && (w, h) == sizes[0] { continue }
                for (way, menu, end) in WAYS.into_iter().flat_map(|w| [(w, false, false), (w, true, true)]) {
                    (app.way, app.menu, app.set, app.moved) = (way, menu && app.page == Page::Live, Settings::default(), Instant::now());
                    app.scroll = if end { f32::MAX } else { 0.0 };
                    let (items, reach) = layout(&app, w, h, &measure);
                    let place = format!("{w}x{h} on {:?} with {way:?}", app.page);
                    // What is scrolled out of sight can be scrolled in.
                    let (low, high) = if reach == 0.0 { (0.0, h) } else if end { (-reach, h) } else { (0.0, h + reach) };
                    for i in &items {
                        if let Item::Text(r, s, ..) = i {
                            assert!(r.x >= 0.0 && r.x + r.w <= w + 0.1 && r.w > 0.0, "{s} beside {place}");
                            assert!(r.y >= low - 0.1 && r.y + r.h <= high + 0.1, "{s} cut off in {place}");
                        }
                    }
                    let hits: Vec<_> = hits(&items).collect();
                    assert!(!hits.is_empty());
                    for (i, (a, r)) in hits.iter().enumerate() {
                        assert!(r.x >= 0.0 && r.x + r.w <= w && r.w >= 40.0 && r.y >= low - 0.1 && r.y + r.h <= high + 0.1, "{a:?} {r:?} in {place}");
                        for (b, q) in &hits[..i] {
                            assert!(a != b, "{a:?} twice in {place}");
                            let apart = r.x >= q.x + q.w - 0.1 || q.x >= r.x + r.w - 0.1 || r.y >= q.y + q.h - 0.1 || q.y >= r.y + r.h - 0.1;
                            assert!(apart || reach > 0.0 && stays(*b), "{a:?} over {b:?} in {place}");
                        }
                    }
                }
            }
        }
    }

    /// Draws every page into the folder in POCKETWIDE_PAGES, to look at without a phone:
    /// `sh build.sh test pages_as_pictures -- --ignored`.
    #[test]
    #[ignore]
    fn pages_as_pictures() {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
        use windows::Win32::Graphics::Direct3D11::*;
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
        let dir = std::path::PathBuf::from(std::env::var("POCKETWIDE_PAGES").expect("a folder"));
        let (mut device, mut ctx) = (None, None);
        unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx)) }.unwrap();
        let (device, ctx) = (device.unwrap(), ctx.unwrap());
        let mut painter = Painter::new(&device).unwrap();
        assert!(painter.fonts.is_some());
        let mut draw = |name: &str, (w, h): (u32, u32), state: App| {
            app(|a| *a = App { motion: false, ..state });
            let make = |usage, bind: D3D11_BIND_FLAG, cpu: D3D11_CPU_ACCESS_FLAG, data: Option<&[u32]>| unsafe {
                let mut t = None;
                let data = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 });
                device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                    Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: usage, BindFlags: bind.0 as u32, CPUAccessFlags: cpu.0 as u32, MiscFlags: 0,
                }, data.as_ref().map(|d| d as _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            // Something colorful in place of a game.
            let game: Vec<u32> = (0..h).flat_map(|y| (0..w).map(move |x| 0xff000000 | (x * 200 / w) << 8 | (y * 255 / h) | 0x500000)).collect();
            let to = make(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_FLAG(0), Some(&game));
            painter.paint(&to.cast().unwrap(), HWND::default(), w, h).unwrap();
            let read = make(D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ, None);
            let mut out = b"BM".to_vec();
            for v in [54 + w * h * 4, 0, 54, 40, w, (-(h as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] { out.extend(v.to_le_bytes()) }
            unsafe {
                ctx.CopyResource(&read, &to);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
                for y in 0..h as usize { out.extend(std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), w as usize * 4)) }
            }
            std::fs::write(dir.join(format!("{name}.bmp")), out).unwrap();
        };
        let with = |page| App { page, ..App::new() };
        let phone = |about| Device { id: String::new(), name: "My iPhone".into(), about };
        let mut mixed = [(Mark::Ok, ""); check::COUNT];
        (mixed[check::VIDEO], mixed[check::DEVELOPER], mixed[check::MIRRORING], mixed[check::FIREWALL]) = ((Mark::Bad, ""), (Mark::Bad, ""), (Mark::Unsure, ""), (Mark::Note, "Windows will ask. Choose Allow."));
        let mut fine = [(Mark::Ok, ""); check::COUNT];
        (fine[check::MIRRORING], fine[check::FILES]) = ((Mark::Unsure, ""), (Mark::Note, ""));
        for dark in [false, true] {
            for (kind, size) in [("wide", (960, 640)), ("small", (340, 560))] {
                let name = |s: &str| format!("{s}-{kind}-{}", if dark { "dark" } else { "light" });
                let base = |page| App { dark, ..with(page) };
                draw(&name("found"), size, App { found: vec![phone("Plugged in and ready")], ..base(Page::List) });
                draw(&name("search"), size, App { way: Way::Wifi, ..base(Page::List) });
                draw(&name("several"), size, App { way: Way::Wifi, from: Way::Wifi, found: vec![phone("On your Wi-Fi and ready"), phone("On the cable. Start sets up Wi-Fi")], hover: Some(Act::Device(0)), ..base(Page::List) });
                draw(&name("starting"), size, App { way: Way::Air, ..base(Page::Busy("First time only: downloading Apple's screen tool (20 MB)")) });
                draw(&name("app"), size, App { missing: Some(Trouble::NoAppleApp), ..base(Page::List) });
                draw(&name("plug"), size, App { missing: Some(Trouble::NoPhone), focus: Some(Act::Way(Way::Wifi)), ..base(Page::List) });
                draw(&name("trust"), size, base(Page::Help(Trouble::Trust)));
                draw(&name("developer"), size, App { from_check: true, ..base(Page::Help(Trouble::DeveloperMode)) });
                draw(&name("lock"), size, base(Page::Help(Trouble::Locked)));
                draw(&name("net"), size, App { way: Way::Wifi, ..base(Page::Help(Trouble::NotOnWifi)) });
                draw(&name("airplay"), size, App { way: Way::Air, missing: Some(Trouble::AirPlay), ..base(Page::List) });
                draw(&name("other"), size, base(Page::Help(Trouble::Other("lockdown session: Socket(Os { code: 10054, message: \"closed\" })".into()))));
                draw(&name("check-bad"), size, App { checks: mixed, focus: Some(Act::Again), ..base(Page::Check) });
                draw(&name("check-fine"), size, App { checks: fine, saved: Some(r"Saved: C:\Users\you\Desktop\Pocketwide-scan.txt".into()), ..base(Page::Check) });
                draw(&name("check-wait"), size, base(Page::Check));
                draw(&name("check-air"), size, App { way: Way::Air, checks: mixed, ..base(Page::Check) });
            }
            for part in 0..7 {
                let set = Settings { name: "Kim's PC".into(), ..Settings::default() };
                draw(&format!("set{part}-wide-{}", if dark { "dark" } else { "light" }), (960, 640), App {
                    dark, part, set, asked: (part == 6).then_some(Act::Reset), focus: (part == 0).then_some(Act::Name), ..with(Page::Settings)
                });
            }
            draw(&format!("set-narrow-{}", if dark { "dark" } else { "light" }), (340, 3000), App { dark, ..with(Page::Settings) });
            for (kind, size) in [("wide", (1040, 480)), ("tall", (400, 860)), ("tiny", (320, 240))] {
                let name = |s: &str| format!("{s}-{kind}-{}", if dark { "dark" } else { "light" });
                let set = Settings { volume: 70, speed: true, ..Settings::default() };
                let base = || App { dark, set: set.clone(), speed: "60 fps · 2556 × 1179 · 23 Mbit/s".into(), ..with(Page::Live) };
                draw(&name("live-dock"), size, App { hover: Some(Act::Turn), ..base() });
                draw(&name("live-menu"), size, App { menu: true, ..base() });
                draw(&name("live-air"), size, App { menu: true, way: Way::Air, ..base() });
                draw(&name("live-control"), size, App { control: true, toast: Some(("Your mouse is now a finger. F8 to stop.".into(), Instant::now())), ..base() });
                draw(&name("live-lost"), size, App { lost: true, ..base() });
                draw(&name("live-locked"), size, App { locked: true, ..base() });
            }
        }
    }

    #[test]
    fn volume_follows_the_mouse() {
        let r = rect(100.0, 0.0, 200.0, 40.0);
        assert_eq!((r.percent(50.0), r.percent(200.0), r.percent(900.0)), (0, 50, 100));
    }
}

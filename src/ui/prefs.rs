//! The settings page: a rail with seven sections, or all of them on one page in a narrow window.

use super::*;
use crate::settings::Pick;

/// The pictures in the theme tiles.
const TILE: (f32, f32) = (160.0, 84.0);

const PARTS: [(&str, &str); 7] = [
    ("General", art::SETTINGS),
    ("Picture", "M4 4h16a1.500 1.500 0 0 1 1.500 1.500v10A1.500 1.500 0 0 1 20 17H4a1.500 1.500 0 0 1-1.500-1.500v-10A1.500 1.500 0 0 1 4 4zM8 21h8"),
    ("Sound", art::LOUD),
    ("Controls", "M4 6h16a1.500 1.500 0 0 1 1.500 1.500v9A1.500 1.500 0 0 1 20 18H4a1.500 1.500 0 0 1-1.500-1.500v-9A1.500 1.500 0 0 1 4 6zM6.500 10h.1M10.200 10h.1M13.800 10h.1M17.500 10h.1M8 14h8"),
    ("Shortcut keys", "M9 9h6v6H9zM9 9H6.500A2.500 2.500 0 1 1 9 6.500zM15 9V6.500A2.500 2.500 0 1 1 17.500 9zM15 15h2.500a2.500 2.500 0 1 1-2.500 2.500zM9 15v2.500A2.500 2.500 0 1 1 6.500 15z"),
    ("Screenshots", art::PHOTO),
    ("About", "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v5M12 7.800v.1"),
];
const ABOUT: usize = 6;

/// Kept the same as `key` in main.rs.
const KEYS: [(&str, &str); 7] = [
    ("Fullscreen, or double-click the picture", "F11"), ("Leave fullscreen", "Esc"), ("Control the phone", "F8"),
    ("Volume", "↑ ↓"), ("Mute", "M"), ("Turn the picture", "R"), ("Take a screenshot", "S"),
];

type Choices = Vec<(&'static str, Act, bool)>;

/// What is at the right of a row.
enum Control {
    None,
    Choice(Choices),
    Switch(Act, bool),
    Key(&'static str),
    Volume,
    Name,
    /// Buttons; the bold ones are filled.
    Buttons(Choices),
    Themes,
}

struct Row { name: &'static str, help: String, control: Control }

fn row(name: &'static str, help: &str, control: Control) -> Row { Row { name, help: help.into(), control } }

/// The cards of a section: a title, a line under it, and rows.
fn cards(a: &App, part: usize) -> Vec<(&'static str, &'static str, Vec<Row>)> {
    use Control::*;
    let set = &a.set;
    let choice = |p: Pick, all: &[(&'static str, u8)]| Choice(all.iter().map(|&(name, v)| (name, Act::Pick(p, v), set.get(p) == v)).collect());
    let switch = |p: Pick| Switch(Act::Pick(p, 1 - set.get(p)), set.on(p));
    let ask = |act: Act, name, verb, question, warning, done| {
        if a.asked == Some(act) { row(question, warning, Buttons(vec![("Keep", Act::Keep, false), (verb, Act::Sure, true)])) }
        else { row(name, if a.told == Some(act) { done } else { "" }, Buttons(vec![(verb, act, false)])) }
    };
    let one = |rows| vec![("", "", rows)];
    match part {
        0 => one(vec![
            row("Theme", "", Themes),
            row("Open with", "", choice(Pick::First, &[("Last used", 0), ("Cable", 1), ("Wi-Fi", 2), ("AirPlay", 3)])),
            row("Start by itself", "When your iPhone is the only one found.", switch(Pick::Alone)),
            row("Name on your iPhone", "Shown in Screen Mirroring, for AirPlay.", Name),
        ]),
        1 => one(vec![
            row(
                "Picture quality",
                if set.sharp { "Sharpest. For Cable and good Wi-Fi." } else { "For when it stutters. Fast scenes look softer." },
                Choice(vec![("Best", Act::Sharp, set.sharp), ("Lighter", Act::Light, !set.sharp)]),
            ),
            row("Start the stream in", "", choice(Pick::Stream, &[("A window", 0), ("Fullscreen", 1)])),
            row(
                "Least delay in fullscreen",
                "Doesn’t wait for the monitor. A line may flash across fast scenes, unless FreeSync or G-Sync is on.",
                switch(Pick::Rush),
            ),
            row("Keep window on top", "Stays in front of other windows while you stream.", Switch(Act::Top, set.top)),
            row("Show frame rate", "A small number in the corner of the picture.", Switch(Act::Speed, set.speed)),
        ]),
        2 => one(vec![
            row("Volume", "Only Pocketwide, not the rest of the PC.", Volume),
            row("Mute", "", Switch(Act::Mute, set.muted)),
        ]),
        3 => vec![
            ("", "", vec![row(
                "Hide the buttons", "The bar over the picture. Move the mouse to show it.",
                choice(Pick::Hide, &[("Quickly", 1), ("Normal", 0), ("Slowly", 2)]),
            )]),
            ("Controlling the phone", "Works with Cable and Wi-Fi.", vec![
                row("Turn control on when a stream starts", "", switch(Pick::Grab)),
                row("Mouse wheel moves", "", choice(Pick::Wheel, &[("Like on a PC", 0), ("Like a finger", 1)])),
                row("Scroll speed", "", choice(Pick::Pace, &[("Slow", 1), ("Normal", 0), ("Fast", 2)])),
            ]),
        ],
        4 => vec![
            ("", "", KEYS.map(|(name, key)| row(name, "", Key(key))).into()),
            ("", "", vec![row("While you control the phone", "Your keys go to the iPhone. F8 and F11 still work here.", None)]),
        ],
        5 => one(vec![row(
            "Save screenshots in", &set.shots().to_string_lossy(),
            Buttons(vec![("Open", Act::OpenShots, false), ("Change", Act::PickShots, false)]),
        )]),
        _ => one(vec![
            row("New versions", "Pocketwide doesn’t look for them by itself.", Buttons(vec![("Open the page", Act::Versions, false)])),
            row("Report a problem", "On GitHub. Add the log file to it.", Buttons(vec![("Log file", Act::OpenLog, false), ("Report", Act::Report, false)])),
            row("Licences", "The free software inside Pocketwide.", Buttons(vec![("Show", Act::Licences, false)])),
            ask(Act::Forget, "Forget paired iPhones", "Forget", "Forget all iPhones?", "Wi-Fi then needs the cable once more.", "No iPhones are paired now."),
            ask(Act::Reset, "Reset all settings", "Reset", "Reset every setting?", "Your iPhones stay paired.", "All settings are back to normal."),
        ]),
    }
}

/// Colors of this page: it belongs to none of the three ways.
struct Paint { stage: Color, strong: Color, label: Color, hair: Color, edge: Color }

/// Returns how far it scrolls.
pub fn page(p: &mut Sheet, w: f32, h: f32) -> f32 {
    let wide = w >= WIDE;
    let pick = |light, dark| rgb(if p.c.dark { dark } else { light });
    let c = Paint {
        stage: pick(0xECE9EF, 0x2B2930), strong: pick(0x17161A, 0xFAF8F5), label: pick(0xFFFFFF, 0x17161A),
        hair: pick(0xE7E5EA, 0x34323A), edge: pick(0x77737F, 0x8F8B98),
    };
    let stage = if wide { rect(RAIL, 0.0, w - RAIL, h) } else { rect(0.0, TABS, w, h - TABS) };
    let (top, side, bottom) = if wide { (26.0, 36.0, 30.0) } else { (20.0, 16.0, 24.0) };
    p.fill(stage, 0.0, c.stage);
    let from = p.items.len();
    // Wider, and a switch would be far from what it belongs to.
    let (x, col) = (stage.x + side, (stage.w - 2.0 * side).min(760.0));
    let part = p.app.part as usize;
    let mut y = 0.0;
    for i in if wide { part..part + 1 } else { 0..PARTS.len() } {
        if y > 0.0 { y += 30.0 }
        y = section(p, &c, i, x, y, col, wide);
    }
    let reach = scrolled(p, from, stage, top, y, stage.h - top - bottom, false);

    let (rail, ink) = (p.c.rail, p.c.ink);
    p.fill(if wide { rect(0.0, 0.0, RAIL, h) } else { rect(0.0, 0.0, w, TABS) }, 0.0, rail);
    let back = if wide { rect(20.0, 14.0, 90.0, 48.0) } else { rect(12.0, 4.0, 90.0, 48.0) };
    p.clear(Act::Close, back, 14.0, ink);
    p.icon(rect(back.x + 8.0, back.y, 24.0, back.h), 24.0, "M15 5l-7 7 7 7", 24.0, 2.2, ink);
    p.text(rect(back.x + 40.0, back.y, 46.0, back.h), "Back", 15.0, Font::Bold, ink, At::Line);
    if !wide { p.text(rect(110.0, 0.0, w - 122.0, TABS), "Settings", 20.0, Font::Name, ink, At::Line) }
    for (i, (name, path)) in PARTS.into_iter().enumerate().filter(|_| wide) {
        let (r, act) = (rect(20.0, 72.0 + i as f32 * 56.0, RAIL - 20.0, 52.0), Act::Part(i as u8));
        p.joined(act, r, if i == part { c.stage } else { rail }, ink, i == part);
        p.icon(rect(r.x + 16.0, r.y, 24.0, r.h), 24.0, path, 24.0, 2.1, ink);
        p.text(rect(r.x + 54.0, r.y, r.w - 68.0, r.h), name, 18.0, Font::Name, ink, At::Line);
    }
    reach
}

/// Returns where it ends.
fn section(p: &mut Sheet, c: &Paint, i: usize, x: f32, y: f32, w: f32, wide: bool) -> f32 {
    let (card, ink, soft) = (p.c.rail, p.c.ink, p.c.soft);
    let mut y = p.para(x, y, w, PARTS[i].0, if wide { 32.0 } else { 24.0 }, Font::Name, ink);
    if i == ABOUT {
        p.svg(rect(x, y + 14.0, 84.0, 84.0), (100.0, 100.0), art::PEEK);
        p.text(rect(x + 102.0, y + 30.0, w - 102.0, 28.0), concat!("Pocketwide ", env!("CARGO_PKG_VERSION")), 22.0, Font::Name, ink, At::Line);
        p.text(rect(x + 102.0, y + 58.0, w - 102.0, 22.0), "Free and open source", 15.0, Font::Plain, soft, At::Line);
        y += 98.0;
    }
    for (title, line, rows) in cards(p.app, i) {
        y += 14.0;
        let (back, start) = (p.items.len(), y);
        p.fill(rect(x, y, w, 0.0), 18.0, card);
        let (rx, rw) = (x + 18.0, w - 36.0);
        if !title.is_empty() {
            y = p.para(rx, y + 13.0, rw, title, 17.0, Font::Name, ink);
            y = p.para(rx, y, rw, line, 14.0, Font::Plain, soft) + 7.0;
        }
        for r in rows {
            if y > start { p.fill(rect(rx, y, rw, 1.0), 0.0, c.hair) }
            y = draw(p, c, &r, rx, y, rw, if wide { 14.0 } else { 9.0 });
        }
        if let Item::Fill(r, ..) = &mut p.items[back] { r.h = y - start }
    }
    y
}

/// One setting; returns where it ends.
fn draw(p: &mut Sheet, c: &Paint, r: &Row, x: f32, y: f32, w: f32, pad: f32) -> f32 {
    let (ink, soft) = (p.c.ink, p.c.soft);
    let wide = |all: &Choices, around: f32| all.iter().map(|o| p.width(o.0, if around > 30.0 { 15.0 } else { 14.0 }, Font::Bold) + around).sum::<f32>();
    let (cw, ch) = match &r.control {
        Control::None => (0.0, 0.0),
        Control::Choice(all) => ((wide(all, 2.0 * pad) + 4.0 + 2.0 * all.len() as f32).min(w), 46.0),
        Control::Switch(..) => (56.0, 44.0),
        Control::Key(k) => ((p.width(k, 15.0, Font::Bold) + 24.0).max(44.0), 30.0),
        Control::Volume | Control::Name => (240.0_f32.min(w), 44.0),
        Control::Buttons(all) => (wide(all, 36.0) + 8.0 * (all.len() - 1) as f32, 44.0),
        Control::Themes => (w, themes_height(p, w)),
    };
    // Beside the text when that leaves it enough room, or under it.
    let least = if matches!(r.control, Control::Switch(..) | Control::Buttons(_) | Control::Key(_)) { 120.0 } else { 190.0 };
    let beside = !matches!(r.control, Control::Themes) && (cw == 0.0 || least + 18.0 + cw <= w);
    let tw = if beside && cw > 0.0 { w - 18.0 - cw } else { w };
    let help = if r.name == "Save screenshots in" { shorten(p, &r.help, tw) } else { r.help.clone() };
    let nh = (p.measure)(r.name, 15.0, Font::Bold, tw).1;
    let hh = if help.is_empty() { 0.0 } else { (p.measure)(&help, 14.0, Font::Plain, tw).1 };
    let inner = if beside { ch.max(nh + hh) } else { nh + hh + 8.0 + ch };
    let slim = matches!(r.control, Control::Key(_));
    let h = (inner + if slim { 10.0 } else { 22.0 }).max(if slim { 52.0 } else { 68.0 });
    let from = y + (h - inner) / 2.0;
    let ty = if beside { y + (h - nh - hh) / 2.0 } else { from };
    p.text(rect(x, ty, tw, nh), r.name, 15.0, Font::Bold, ink, At::Top);
    if hh > 0.0 { p.text(rect(x, ty + nh, tw, hh), &help, 14.0, Font::Plain, soft, At::Top) }
    let at = if beside { rect(x + w - cw, y + (h - ch) / 2.0, cw, ch) } else { rect(x, from + nh + hh + 8.0, cw, ch) };
    match &r.control {
        Control::None => {}
        Control::Choice(all) => {
            p.fill(at, 13.0, c.stage);
            // What a name does not need is shared.
            let names: Vec<f32> = all.iter().map(|o| p.width(o.0, 14.0, Font::Bold)).collect();
            let more = (at.w - 4.0 - 2.0 * all.len() as f32 - names.iter().sum::<f32>()) / all.len() as f32;
            let mut bx = at.x + 3.0;
            for (&(name, act, on), nw) in all.iter().zip(names) {
                let b = rect(bx, at.y + 3.0, nw + more, 40.0);
                if on { p.filled(act, b, 10.0, c.strong, c.label) } else { p.clear(act, b, 10.0, ink) }
                p.text(b, name, 14.0, Font::Bold, if on { c.label } else { ink }, At::Middle);
                bx += b.w + 2.0;
            }
        }
        &Control::Switch(act, on) => {
            p.clear(act, at, 15.0, ink);
            let track = rect(at.x + 2.0, at.y + 7.0, 52.0, 30.0);
            if on { p.fill(track, 15.0, c.strong) } else { p.items.push(Item::Line(rect(track.x + 1.0, track.y + 1.0, 50.0, 28.0), 14.0, 2.0, c.edge)) }
            p.fill(rect(if on { track.x + 27.0 } else { track.x + 7.0 }, track.y + 6.0, 18.0, 18.0), 9.0, if on { c.label } else { c.edge });
        }
        Control::Key(k) => {
            p.fill(at, 9.0, c.stage);
            p.text(at, k, 15.0, Font::Bold, ink, At::Middle);
        }
        Control::Volume => {
            let volume = if p.app.set.muted { 0 } else { p.app.set.volume };
            let slide = rect(at.x, at.y, at.w - 46.0, 44.0);
            p.slider(slide, volume, c.strong, fade(ink, 0.22));
            p.text(rect(at.x + at.w - 36.0, at.y, 36.0, 44.0), &volume.to_string(), 15.0, Font::Bold, ink, At::Middle);
        }
        Control::Name => {
            p.items.push(Item::Line(rect(at.x + 1.0, at.y + 1.0, at.w - 2.0, at.h - 2.0), 11.0, 2.0, p.c.line));
            p.hit(Act::Name, at, 12.0);
            let (typing, name) = (p.app.typing(), &p.app.set.name);
            // The end stays in sight. shortcut: letters only go in and out at the end, until someone misses a caret.
            let mut shown = name.as_str();
            while p.width(shown, 15.0, Font::Bold) > at.w - 30.0 { shown = &shown[shown.chars().next().map_or(1, char::len_utf8)..] }
            let tx = at.x + 14.0;
            if shown.is_empty() { p.text(rect(tx, at.y, at.w - 28.0, at.h), "Pocketwide", 15.0, Font::Plain, soft, At::Line) }
            else { p.text(rect(tx, at.y, at.w - 26.0, at.h), shown, 15.0, Font::Bold, ink, At::Line) }
            if typing { p.fill(rect(tx + if shown.is_empty() { -2.0 } else { p.width(shown, 15.0, Font::Bold) + 1.0 }, at.y + 11.0, 2.0, 22.0), 0.0, ink) }
        }
        Control::Buttons(all) => {
            let mut bx = at.x;
            for &(name, act, main) in all {
                let b = rect(bx, at.y, p.width(name, 15.0, Font::Bold) + 36.0, 44.0);
                if main { p.filled(act, b, 12.0, c.strong, c.label) } else { p.outlined(act, b, 12.0, p.c.line, ink) }
                p.text(b, name, 15.0, Font::Bold, if main { c.label } else { ink }, At::Middle);
                bx += b.w + 8.0;
            }
        }
        Control::Themes => {
            let tw = (w - 20.0) / 3.0;
            for (i, (name, v)) in THEMES.into_iter().enumerate() {
                let r = rect(x + i as f32 * (tw + 10.0), at.y, tw, at.h);
                let act = Act::Pick(Pick::Theme, v);
                p.clear(act, r, 16.0, ink);
                if p.app.set.get(Pick::Theme) == v { p.items.push(Item::Line(rect(r.x + 1.5, r.y + 1.5, r.w - 3.0, r.h - 3.0), 14.5, 3.0, c.strong)) }
                let k = (tw - 16.0) / TILE.0;
                p.svg(rect(r.x + 8.0, r.y + 8.0, tw - 16.0, TILE.1 * k), TILE, art::theme(v));
                let ty = r.y + 16.0 + TILE.1 * k;
                p.text(rect(r.x + 4.0, ty, tw - 8.0, r.y + r.h - ty - 9.0), name, 15.0, Font::Bold, ink, At::Middle);
            }
        }
    }
    y + h
}

const THEMES: [(&str, u8); 3] = [("Light", 1), ("Dark", 2), ("Match Windows", 0)];

fn themes_height(p: &Sheet, w: f32) -> f32 {
    let tw = (w - 20.0) / 3.0;
    let name = (p.measure)(THEMES[2].0, 15.0, Font::Bold, tw - 8.0).1;
    16.0 + (tw - 16.0) * TILE.1 / TILE.0 + name + 9.0
}

/// A path without its middle, when it is too long for one line.
fn shorten(p: &Sheet, s: &str, w: f32) -> String {
    let all: Vec<char> = s.chars().collect();
    let cut = |keep: usize| -> String {
        if keep >= all.len() { return s.into() }
        let head = keep / 3;
        all[..head].iter().chain(['…'].iter()).chain(&all[all.len() - (keep - head)..]).collect()
    };
    (0..=all.len()).rev().map(cut).find(|t| p.width(t, 14.0, Font::Plain) <= w).unwrap_or_default()
}

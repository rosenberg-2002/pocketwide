//! The app's pictures and icons, as SVG that Direct2D draws. Paths are from the design's mockup.

use crate::ui::{Way, hex};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F as Color;

/// Rounded corners at the bottom, as the hills lie on the edge of a screen.
const MONITOR: &str = r##"<rect width="292" height="202" rx="10" fill="#BDEBF0"/><circle cx="196" cy="88" r="44" fill="#FFF3C9"/><path d="M0 134Q70 74 146 128T292 106V192a10 10 0 0 1-10 10H10a10 10 0 0 1-10-10z" fill="#2FA59A"/><path d="M0 164Q90 124 170 164T292 150V192a10 10 0 0 1-10 10H10a10 10 0 0 1-10-10z" fill="#155E63"/>"##;
const SCREEN: &str = r##"<rect width="96" height="194" rx="16" fill="#BDEBF0"/><circle cx="62" cy="72" r="24" fill="#FFF3C9"/><path d="M0 120Q28 82 54 112T96 100V178a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z" fill="#2FA59A"/><path d="M0 154Q34 126 60 150T96 146V178a16 16 0 0 1-16 16H16a16 16 0 0 1-16-16z" fill="#155E63"/>"##;

pub const PEEK: &str = include_str!("../assets/logo/peek.svg");
pub const ASLEEP: &str = include_str!("../assets/logo/peek-asleep.svg");
pub const CUT_OFF: &str = include_str!("../assets/logo/peek-lost.svg");
pub const NAME_DARK: &str = include_str!("../assets/logo/name-dark.svg");
pub const NAME_WHITE: &str = include_str!("../assets/logo/name-white.svg");

/// Colors of the drawings.
pub struct Ink { pub line: Color, pub off: Color, pub shade: &'static str, pub white: Color, pub bright: Color }

fn svg(w: f32, h: f32, body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">{body}</svg>"#)
}

/// An icon of one path in a square of `size`.
pub fn icon(path: &str, size: f32, width: f32, c: Color) -> String {
    svg(size, size, &format!(
        r#"<path d="{path}" fill="none" stroke="{}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"#, hex(c),
    ))
}

/// The phone, the PC's monitor and what connects them.
pub const SCENE: (f32, f32) = (580.0, 290.0);
pub fn scene(k: &Ink, way: Way, phone: bool, lit: bool) -> String {
    let (line, white) = (hex(k.line), hex(k.white));
    let mut b = String::new();
    if way == Way::Air && phone { b += &format!(r#"<path d="M140 64L258 24V226L140 196z" fill="{white}" fill-opacity=".55"/>"#) }
    b += &format!(
        r#"<path d="M362 236h84l10 34H352z" {}/><rect x="322" y="264" width="164" height="12" rx="6" fill="{line}"/>
        <rect x="246" y="12" width="316" height="226" rx="20" fill="{line}"/><rect x="258" y="24" width="292" height="202" rx="10" fill="{}"/>"#,
        k.shade, hex(k.off),
    );
    if lit { b += &format!(r#"<g transform="translate(258 24)">{MONITOR}</g>"#) }
    match way {
        Way::Cable => {
            let (d, x, y) = if phone { ("M99 262C99 300 210 292 222 244S232 200 250 200", 87, 238) } else { ("M36 280C120 296 206 290 222 244S232 200 250 200", 14, 266) };
            b += &format!(r#"<path d="{d}" fill="none" stroke="{line}" stroke-width="9" stroke-linecap="round"/><rect x="{x}" y="{y}" width="24" height="26" rx="5" fill="{white}"/>"#);
        }
        Way::Wifi => b += &format!(r#"<path d="M176 104q22 26 0 52M194 86q38 44 0 88M212 68q54 62 0 124" fill="none" stroke="{white}" stroke-width="10" stroke-linecap="round"/>"#),
        Way::Air => {}
    }
    b += &if phone {
        format!(r#"<rect x="44" y="30" width="110" height="208" rx="22" fill="{line}"/><g transform="translate(51 37)">{SCREEN}</g>"#)
    } else {
        format!(r#"<rect x="47" y="33" width="104" height="202" rx="20" fill="none" stroke="{line}" stroke-width="5" stroke-dasharray="13 11"/>"#)
    };
    svg(SCENE.0, SCENE.1, &b)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pic { Plug, Trust, Developer, Air, Lock, Get, Net }

/// A word on a help picture: middle or left x, middle y, size, text, on the bright color or soft.
pub type Word = (f32, f32, f32, &'static str, WordInk);
#[derive(Clone, Copy, PartialEq)]
pub enum WordInk { Dark, Soft, White, Left }

impl Pic {
    pub fn words(self) -> &'static [Word] {
        use WordInk::*;
        match self {
            Pic::Trust => &[(105.0, 149.0, 15.0, "Trust This", Dark), (105.0, 168.0, 15.0, "Computer?", Dark), (105.0, 208.0, 15.0, "Trust", Dark), (105.0, 249.0, 14.0, "Don’t Trust", Soft)],
            Pic::Developer => &[(30.0, 278.0, 14.5, "Developer", Left), (30.0, 296.0, 14.5, "Mode", Left)],
            Pic::Get => &[(105.0, 219.0, 17.0, "Get", White)],
            _ => &[],
        }
    }
}

/// What the person does, or sees on the iPhone.
pub const HELP: (f32, f32) = (210.0, 400.0);
pub fn help(k: &Ink, pic: Pic) -> String {
    let (line, white, bright) = (hex(k.line), hex(k.white), hex(k.bright));
    let mut b = String::new();
    if pic != Pic::Get {
        let h = if pic == Pic::Plug { 300 } else { 400 };
        b = format!(r##"<rect width="210" height="{h}" rx="38" fill="{line}"/><rect x="10" y="10" width="190" height="{}" rx="29" fill="#EFEDF1"/>"##, h - 20);
    }
    b += &match pic {
        Pic::Plug => format!(r##"<path d="M105 336V400" stroke="{line}" stroke-width="14"/><rect x="86" y="302" width="38" height="44" rx="9" fill="{white}"/><path d="M112 84L76 158h26l-8 58 40-78h-28z" fill="{bright}" stroke="#17161A" stroke-width="7" stroke-linejoin="round"/>"##),
        Pic::Trust => format!(r##"<rect x="22" y="118" width="166" height="158" rx="20" fill="#FFFFFF"/><rect x="34" y="190" width="142" height="36" rx="11" fill="{bright}"/>"##),
        Pic::Developer => {
            let rows: String = [(50, 80), (100, 104), (150, 64), (200, 92)].iter().map(|(y, w)| format!(
                r##"<rect x="22" y="{y}" width="166" height="42" rx="12" fill="#FFFFFF"/><rect x="36" y="{}" width="{w}" height="10" rx="5" fill="#C9C5CF"/>"##, y + 16)).collect();
            rows + &format!(r##"<rect x="16" y="258" width="178" height="58" rx="15" fill="{bright}"/><rect x="136" y="273" width="46" height="28" rx="14" fill="#17161A"/><circle cx="168" cy="287" r="10.5" fill="#FFFFFF"/>"##)
        }
        Pic::Air => {
            let tiles: String = [(24, 78, 76, 76, 20), (110, 78, 76, 76, 20), (110, 164, 34, 76, 14), (152, 164, 34, 76, 14), (24, 250, 76, 34, 14), (110, 250, 76, 34, 14)].iter()
                .map(|(x, y, w, h, r)| format!(r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="#FFFFFF"/>"##)).collect();
            format!(r##"<path d="M150 22q26 6 30 34M171 50l9 9 8-10" fill="none" stroke="#17161A" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>{tiles}<rect x="20" y="160" width="84" height="84" rx="22" fill="{bright}"/><path d="M40 184h32a4 4 0 0 1 4 4v18a4 4 0 0 1-4 4H40a4 4 0 0 1-4-4v-18a4 4 0 0 1 4-4zM84 196a4 4 0 0 1 4 4v18a4 4 0 0 1-4 4H52a4 4 0 0 1-4-4" fill="none" stroke="#17161A" stroke-width="4" stroke-linecap="round"/>"##)
        }
        Pic::Lock => format!(r##"<path d="M78 184v-22a27 27 0 0 1 54 0v22" fill="none" stroke="#17161A" stroke-width="11"/><rect x="61" y="180" width="88" height="72" rx="17" fill="#17161A"/><circle cx="105" cy="211" r="9" fill="{bright}"/><rect x="101" y="213" width="8" height="19" rx="4" fill="{bright}"/>"##),
        Pic::Get => format!(r##"<path d="M78 268h54l8 36H70z" {}/><rect x="50" y="298" width="110" height="12" rx="6" fill="{line}"/><rect y="92" width="210" height="180" rx="20" fill="{line}"/><rect x="10" y="102" width="190" height="160" rx="11" fill="#EFEDF1"/><rect x="71" y="116" width="68" height="68" rx="18" fill="{bright}"/><path d="M105 130v26M93 146l12 12 12-12M89 170h32" fill="none" stroke="#17161A" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><rect x="62" y="200" width="86" height="38" rx="12" fill="#17161A"/>"##, k.shade),
        Pic::Net => r##"<path d="M42 172q63-58 126 0M64 199q41-36 82 0M86 225q19-16 38 0" fill="none" stroke="#17161A" stroke-width="12" stroke-linecap="round"/><circle cx="105" cy="248" r="9" fill="#17161A"/>"##.into(),
    };
    svg(HELP.0, HELP.1, &b)
}

/// A small phone for the list.
pub fn phone(body: Color, screen: Color) -> String {
    svg(24.0, 40.0, &format!(r#"<rect width="24" height="40" rx="6" fill="{}"/><rect x="3" y="3" width="18" height="34" rx="3.5" fill="{}"/>"#, hex(body), hex(screen)))
}

/// A round sign of a check's result.
pub fn sign(fill: Option<Color>, edge: Color, dashed: bool, mark: &str, ink: Color) -> String {
    svg(22.0, 22.0, &format!(
        r#"<circle cx="11" cy="11" r="10" fill="{}" stroke="{}" stroke-width="2"{}/><path d="{mark}" fill="none" stroke="{}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
        fill.map_or("none".into(), hex), hex(edge), if dashed { r#" stroke-dasharray="4 4""# } else { "" }, hex(ink),
    ))
}

/// A small start window, for the choice of theme: 0 Windows' own, 1 light, 2 dark.
pub fn theme(v: u8) -> String {
    let (back, stage, bars, card, line) = if v == 2 { ("#17161A", "#54200F", "#57545F", "#17161A", "#57545F") } else { ("#FFFFFF", "#FF7A5C", "#C9C5CF", if v == 0 { "#17161A" } else { "#FFFFFF" }, "#C9C5CF") };
    let half = if v == 0 { r##"<path d="M94 0H151a9 9 0 0 1 9 9V75a9 9 0 0 1-9 9H66z" fill="#54200F"/>"## } else { "" };
    svg(160.0, 84.0, &format!(
        r#"<rect width="160" height="84" rx="9" fill="{back}"/><path d="M48 0H151a9 9 0 0 1 9 9V75a9 9 0 0 1-9 9H48z" fill="{stage}"/>{half}<g fill="{bars}"><rect x="10" y="13" width="28" height="7" rx="3.500"/><rect x="10" y="29" width="22" height="7" rx="3.500"/><rect x="10" y="45" width="25" height="7" rx="3.500"/></g><rect x="62" y="55" width="84" height="17" rx="6" fill="{card}"/><rect x="1" y="1" width="158" height="82" rx="8" fill="none" stroke="{line}" stroke-width="2"/>"#
    ))
}

pub const LIST: &str = "M4 6l2 2 3.500-4M4 13l2 2 3.500-4M4 20l2 2 3.500-4M13 6.500h7M13 13.500h7M13 20.500h7";
pub const CONTROL: &str = "M5 3l14 8-6.200 1.800L10 19z";
pub const TURN: &str = "M4 12a8 8 0 0 1 13.700-5.700L20 8.500M20 3.500v5h-5M20 12a8 8 0 0 1-13.700 5.700L4 15.500M4 20.500v-5h5";
pub const PHOTO: &str = "M4 7.500h3.500L9 5h6l1.500 2.500H20a1 1 0 0 1 1 1V18a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8.500a1 1 0 0 1 1-1zM12 16a3.200 3.200 0 1 0 0-6.400 3.200 3.200 0 0 0 0 6.400z";
pub const SETTINGS: &str = "M4 7h9M19 7h1M4 17h1M11 17h9M16 9.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5zM8 19.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5z";
pub const FULL: &str = "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5";
pub const WINDOW: &str = "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5";
pub const SILENT: &str = "M4 9.500v5h3.500L12 19V5L7.500 9.500zM16 9.500l5 5M21 9.500l-5 5";
pub const LOUD: &str = "M4 9.500v5h3.500L12 19V5L7.500 9.500zM15.500 9q2.600 3 0 6M18.500 6.500q5 5.500 0 11";
pub const HOME: &str = "M4 11l8-7 8 7v9h-5v-6H9v6H4z";
pub const CLOSE: &str = "M4 4l10 10M14 4L4 14";

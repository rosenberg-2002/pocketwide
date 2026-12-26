//! What the app remembers, as `name value` lines in settings.txt.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use crate::phone::data_dir;

/// A setting with a few choices, by number. 0 is the choice to start with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Windows' own, light, dark
    Theme,
    /// The way used last, cable, Wi-Fi, AirPlay
    First,
    /// Start the only phone found: no, yes
    Alone,
    /// The stream opens in: a window, fullscreen
    Stream,
    /// The buttons hide: normally, quickly, slowly
    Hide,
    /// Control is on when a stream starts: no, yes
    Grab,
    /// The mouse wheel moves: like on a PC, like a finger
    Wheel,
    /// The mouse wheel's speed: normal, slow, fast
    Pace,
    /// Pictures wait for the monitor in fullscreen: yes, no
    Rush,
}
const PICKS: [(&str, u8); 9] =
    [("theme", 3), ("first", 4), ("alone", 2), ("stream", 2), ("hide", 3), ("grab", 2), ("wheel", 2), ("pace", 3), ("rush", 2)];

/// The most letters in the name for AirPlay.
const LETTERS: usize = 24;
/// The name goes out as one label of an address together with 13 more bytes, and that ends at 63.
const BYTES: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub picks: [u8; PICKS.len()],
    /// The way used last, as in `Pick::First`.
    pub last: u8,
    /// What the iPhone calls this PC. Empty: Pocketwide.
    pub name: String,
    /// Where screenshots go. Empty: Pocketwide in Pictures.
    pub folder: String,
    pub volume: u8,
    pub muted: bool,
    /// Up to 40 Mbit/s instead of 6.
    pub sharp: bool,
    pub top: bool,
    pub speed: bool,
    /// Longer side of the picture in the window, in units of 1/96 inch. 0: pick one.
    pub long: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            picks: [0; PICKS.len()], last: 1, name: String::new(), folder: String::new(),
            volume: 100, muted: false, sharp: true, top: false, speed: false, long: 0,
        }
    }
}

impl Settings {
    pub fn get(&self, p: Pick) -> u8 { self.picks[p as usize] }
    pub fn on(&self, p: Pick) -> bool { self.get(p) == 1 }
    pub fn pick(&mut self, p: Pick, to: u8) { self.picks[p as usize] = if to < PICKS[p as usize].1 { to } else { 0 } }

    pub fn airplay_name(&self) -> &str {
        match self.name.trim() { "" => "Pocketwide", n => n }
    }

    /// Adds a letter to the AirPlay name if it fits.
    pub fn write_name(&mut self, c: char) {
        // A dot or backslash would split the address.
        if !c.is_control() && !".\\".contains(c) && self.name.chars().count() < LETTERS && self.name.len() + c.len_utf8() <= BYTES { self.name.push(c) }
    }

    pub fn shots(&self) -> PathBuf {
        if !self.folder.is_empty() { return PathBuf::from(&self.folder) }
        unsafe {
            let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) else { return PathBuf::new() };
            let dir = PathBuf::from(p.to_string().unwrap_or_default()).join("Pocketwide");
            CoTaskMemFree(Some(p.0 as _));
            dir
        }
    }

    pub fn shots_name(&self) -> String {
        if self.folder.is_empty() { return "Pictures > Pocketwide".into() }
        let dir = self.shots();
        dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into()
    }

    pub fn load() -> Self {
        let text = data_dir().ok().and_then(|d| std::fs::read_to_string(d.join("settings.txt")).ok());
        Self::read(&text.unwrap_or_default())
    }

    pub fn save(&self) {
        if let Ok(d) = data_dir() {
            // Whole or not at all, also when the PC goes off right now.
            let new = d.join("settings.new");
            let _ = std::fs::write(&new, self.write()).and_then(|_| std::fs::rename(new, d.join("settings.txt")));
        }
    }

    fn read(text: &str) -> Self {
        let mut s = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            match name {
                "name" => value.chars().for_each(|c| s.write_name(c)),
                "folder" => s.folder = value.into(),
                _ => {}
            }
            let Ok(n) = value.trim().parse::<u32>() else { continue };
            if let Some(i) = PICKS.iter().position(|p| p.0 == name) && n < PICKS[i].1 as u32 { s.picks[i] = n as u8 }
            match name {
                "last" => s.last = n.clamp(1, 3) as u8,
                "volume" => s.volume = n.min(100) as u8,
                "muted" => s.muted = n != 0,
                "sharp" => s.sharp = n != 0,
                "top" => s.top = n != 0,
                "speed" => s.speed = n != 0,
                "long" => s.long = n.min(10_000),
                _ => {}
            }
        }
        s
    }

    fn write(&self) -> String {
        let picks: String = PICKS.iter().zip(self.picks).map(|(p, v)| format!("{} {v}\n", p.0)).collect();
        format!(
            "{picks}last {}\nname {}\nfolder {}\nvolume {}\nmuted {}\nsharp {}\ntop {}\nspeed {}\nlong {}\n",
            self.last, self.name, self.folder,
            self.volume, self.muted as u8, self.sharp as u8, self.top as u8, self.speed as u8, self.long,
        )
    }
}

#[test]
fn settings_survive_a_restart_and_a_broken_file() {
    let s = Settings {
        picks: [2, 3, 1, 1, 2, 1, 1, 2, 1], last: 3, name: "Kim's 12 PC".into(), folder: r"D:\My shots".into(),
        volume: 35, muted: true, sharp: false, top: true, speed: true, long: 900,
    };
    assert_eq!(Settings::read(&s.write()), s);
    assert_eq!(Settings::read(&Settings::default().write()), Settings::default());
    assert_eq!(Settings::read("volume 900\ntop\nnonsense 3\nsharp x\ntheme 3\nhide 900"), Settings::default());
}

#[test]
fn airplay_name_stays_short() {
    let named = |n: &str| Settings::read(&format!("name {n}")).name;
    assert_eq!(named(&"a".repeat(90)).len(), LETTERS);
    assert!(named(&"\u{1F4F1}".repeat(90)).len() <= BYTES);
    assert_eq!(Settings::read("name   ").airplay_name(), "Pocketwide");
}

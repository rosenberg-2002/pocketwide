//! Hands what the AirPlay receiver gets to the picture and sound threads.

use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use crate::airplay::{self, Sink};
use crate::audio::Audio;
use crate::ui::{Device, Page, app};
use crate::video::{CONTROL, Frame, Msg};

#[derive(Default)]
pub struct Air {
    /// Decoder headers (Annex B) and whether it is HEVC.
    head: Mutex<(Vec<u8>, bool)>,
    /// Starts with the first sound after the person picked the phone.
    sound: Mutex<Option<Audio>>,
}

fn shown() -> bool {
    app(|a| a.page == Page::Live)
}

impl Sink for Air {
    fn phone(&self, name: Option<String>) {
        if name.is_none() {
            crate::send(Msg::Stop);
            *self.sound.lock().unwrap() = None;
        }
        app(|a| {
            // The phone's own Stop Mirroring brings the list back.
            if name.is_none() && matches!(a.page, Page::Live | Page::Busy(_)) { a.leave(Page::List) }
            a.found = name.into_iter().map(|name| Device { id: String::new(), name, about: "Connected and ready" }).collect();
        });
        crate::redraw();
    }

    fn busy(&self) -> bool {
        shown()
    }

    fn config(&self, description: Vec<u8>, hevc: bool) {
        let Some(head) = headers(&description, hevc) else { return crate::phone::log("airplay: unknown video header") };
        *self.head.lock().unwrap() = (head, hevc);
        crate::send(Msg::Start { hevc });
    }

    fn frame(&self, mut au: Vec<u8>) {
        let at = Instant::now();
        let (head, hevc) = &*self.head.lock().unwrap();
        start_codes(&mut au);
        if crate::video::has_keyframe(&au, *hevc) { au.splice(..0, head.iter().copied()); }
        crate::send(Msg::Frame(Frame { data: au, at, made: None }));
    }

    fn audio(&self, au: Vec<u8>) {
        if !shown() { return }
        let mut sound = self.sound.lock().unwrap();
        if sound.is_none() {
            *sound = Audio::start(airplay::ASC, airplay::RATE).inspect_err(|e| crate::phone::log(&format!("{e}; no sound"))).ok();
        }
        let Some(s) = &mut *sound else { return };
        s.packet(&au);
        if CONTROL.stats.load(Relaxed) { s.print() }
    }
}

/// Turns 4-byte lengths into start codes, which take the same room.
fn start_codes(au: &mut [u8]) {
    let mut at = 0;
    while at + 4 <= au.len() {
        let len = u32::from_be_bytes(au[at..at + 4].try_into().unwrap()) as usize;
        au[at..at + 4].copy_from_slice(&[0, 0, 0, 1]);
        at = at.saturating_add(4 + len);
    }
}

/// The parameter sets of an hvcC or avcC record, with start codes.
fn headers(d: &[u8], hevc: bool) -> Option<Vec<u8>> {
    let mut out = vec![];
    let mut at = if hevc { 23 } else { 6 };
    let mut take = |at: &mut usize, count: usize| -> Option<()> {
        for _ in 0..count {
            let len = u16::from_be_bytes([*d.get(*at)?, *d.get(*at + 1)?]) as usize;
            out.extend([0, 0, 0, 1]);
            out.extend(d.get(*at + 2..*at + 2 + len)?);
            *at += 2 + len;
        }
        Some(())
    };
    if hevc {
        for _ in 0..*d.get(22)? {
            let count = u16::from_be_bytes([*d.get(at + 1)?, *d.get(at + 2)?]) as usize;
            at += 3;
            take(&mut at, count)?;
        }
    } else {
        take(&mut at, (*d.get(5)? & 31) as usize)?;
        let count = *d.get(at)? as usize;
        at += 1;
        take(&mut at, count)?;
    }
    (!out.is_empty()).then_some(out)
}

#[test]
fn video_gets_start_codes() {
    let mut au = vec![0, 0, 0, 2, 0x26, 1, 0, 0, 0, 1, 7];
    start_codes(&mut au);
    assert_eq!(au, [0, 0, 0, 1, 0x26, 1, 0, 0, 0, 1, 7]);
    start_codes(&mut [255; 9]); // a wrong length must not crash

    let mut hvcc = vec![0; 22];
    hvcc.extend([2, 0x20, 0, 1, 0, 2, 0x40, 1, 0x21, 0, 1, 0, 1, 0x42]);
    assert_eq!(headers(&hvcc, true).unwrap(), [0, 0, 0, 1, 0x40, 1, 0, 0, 0, 1, 0x42]);
    assert!(headers(&hvcc[..30], true).is_none(), "cut short");
    let avcc = [1, 0, 0, 0, 0xff, 0xe1, 0, 1, 0x67, 1, 0, 1, 0x68];
    assert_eq!(headers(&avcc, false).unwrap(), [0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x68]);
}

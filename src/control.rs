//! Mouse and keyboard on the PC to touches and keys on the iPhone, through the service Xcode uses.

use std::sync::Mutex;
use std::time::Duration;

use idevice::RsdService as _;
use idevice::core_device::{
    ButtonState, IndigoHidClient, KeyboardUsage, MainKeyboardService, TOUCHSCREEN_STATE_CONTACT,
    TOUCHSCREEN_STATE_RELEASE, UniversalHidServiceClient,
};
use idevice::{ReadWrite, rsd::RsdHandshake, tcp::handle::AdapterHandle};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::phone::log;

/// A place on the upright phone's screen, 0 to 65535 each way.
pub type Spot = (u16, u16);

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Finger down or moved.
    Touch(Spot),
    Lift(Spot),
    /// Mouse wheel at a spot, and how far to move the finger.
    Wheel(Spot, (i32, i32)),
    /// All keys held now, as USB keyboard codes.
    Keys(Vec<u8>),
    Home,
}

static INPUT: Mutex<Option<UnboundedSender<Input>>> = Mutex::new(None);

pub fn send(i: Input) {
    if let Some(tx) = &*INPUT.lock().unwrap() { let _ = tx.send(i); }
}

/// Passes input on until the next call or `end`.
pub fn start(adapter: AdapterHandle, rsd: RsdHandshake) {
    let (tx, rx) = unbounded_channel();
    *INPUT.lock().unwrap() = Some(tx);
    let rt = tokio::runtime::Handle::current();
    // Its own thread, as idevice's keyboard calls cannot move between threads.
    std::thread::spawn(move || {
        rt.block_on(run(Hands { adapter, rsd, touch: None, keyboard: None, buttons: None }, rx));
    });
}

pub fn end() {
    *INPUT.lock().unwrap() = None;
}

async fn run(mut hands: Hands, mut rx: UnboundedReceiver<Input>) {
    let mut waiting = None;
    let mut down = false;
    let mut finger: Option<Spot> = None; // of the mouse wheel
    let mut last: Spot = (0, 0);
    // The iPhone misses what comes right after this. If it fails, the first touch tries again.
    let _ = hands.open().await;
    loop {
        let next = match waiting.take() {
            Some(i) => i,
            None if finger.is_some() => match tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
                Ok(Some(i)) => i,
                Ok(None) => break,
                Err(_) => {
                    let _ = hands.rest(finger.take().unwrap()).await;
                    continue;
                }
            },
            None => match rx.recv().await { Some(i) => i, None => break },
        };
        if let (Some(f), false) = (finger, matches!(next, Input::Wheel(..))) {
            let _ = hands.touch(false, f).await;
            finger = None;
        }
        let done = match next {
            Input::Touch(mut at) => {
                // Only the newest of several moves counts, but a swipe must start where it began.
                while down {
                    match rx.try_recv() {
                        Ok(Input::Touch(newer)) => at = newer,
                        Ok(other) => { waiting = Some(other); break }
                        Err(_) => break,
                    }
                }
                (down, last) = (true, at);
                hands.touch(true, at).await
            }
            Input::Lift(at) => {
                down = false;
                hands.touch(false, at).await
            }
            Input::Wheel(at, by) => {
                let from = match finger { Some(f) => f, None => {
                    let _ = hands.touch(true, at).await;
                    // The iPhone takes the first 10 points as the start of a drag and scrolls only after them.
                    let far = |v: u16, d: i32, points: i32| (v as i32 + d.signum() * 12 * 65_536 / points).clamp(3000, 62_500) as u16;
                    let start = (far(at.0, by.0, 393), far(at.1, by.1, 852));
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    let _ = hands.touch(true, start).await;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    start
                } };
                let mut r = Ok(());
                let mut to = from;
                for i in 1..=4 {
                    let part = |v: u16, d: i32| (v as i32 + d * i / 4).clamp(3000, 62_500) as u16;
                    to = (part(from.0, by.0), part(from.1, by.1));
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    r = hands.touch(true, to).await;
                }
                finger = Some(to);
                if [to.0, to.1].iter().any(|v| matches!(v, 3000 | 62_500)) {
                    // At the edge: lift, so that the next step starts at the mouse again.
                    let _ = hands.rest(to).await;
                    finger = None;
                }
                r
            }
            Input::Keys(held) => hands.keys(&held).await,
            Input::Home => hands.home().await,
        };
        if let Err(e) = done {
            log(&format!("control: {e}"));
            // Open the services again for the next one.
            (hands.touch, hands.keyboard, hands.buttons) = (None, None, None);
            crate::ui::app(|a| a.say("The iPhone did not take that. Try again."));
        }
    }
    // Leave nothing pressed.
    if let Some(at) = finger.or(down.then_some(last)) { let _ = hands.touch(false, at).await; }
    if hands.keyboard.is_some() { let _ = hands.keys(&[]).await; }
}

type Boxed = Box<dyn ReadWrite>;

struct Hands {
    adapter: AdapterHandle,
    rsd: RsdHandshake,
    touch: Option<UniversalHidServiceClient<Boxed>>,
    keyboard: Option<MainKeyboardService>,
    buttons: Option<IndigoHidClient<Boxed>>,
}

impl Hands {
    async fn open(&mut self) -> Result<&mut UniversalHidServiceClient<Boxed>, String> {
        if self.touch.is_none() {
            let c = UniversalHidServiceClient::connect_rsd(&mut self.adapter, &mut self.rsd).await;
            self.touch = Some(c.map_err(|e| format!("touch service: {e:?}"))?);
        }
        Ok(self.touch.as_mut().unwrap())
    }

    async fn touch(&mut self, down: bool, at: Spot) -> Result<(), String> {
        let state = if down { TOUCHSCREEN_STATE_CONTACT } else { TOUCHSCREEN_STATE_RELEASE };
        self.open().await?.send_touchscreen(state, at.0, at.1, None).await.map_err(|e| format!("touch: {e:?}"))
    }

    /// Lifts a finger that stood still for a moment. Without that the iPhone takes each step of the
    /// wheel as a flick, and the page flies on.
    async fn rest(&mut self, at: Spot) -> Result<(), String> {
        for i in 0..4 {
            // One point to the side and back, as the iPhone ignores news of a finger that did not move.
            self.touch(true, (at.0 ^ (i & 1) << 8, at.1)).await?;
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
        self.touch(false, at).await
    }

    async fn keys(&mut self, held: &[u8]) -> Result<(), String> {
        self.open().await?;
        let c = self.touch.as_mut().unwrap();
        // Made at the first key only: while the phone has a keyboard, it hides its own.
        if self.keyboard.is_none() {
            self.keyboard = Some(c.create_main_keyboard().await.map_err(|e| format!("keyboard: {e}"))?);
        }
        let held: Vec<_> = held.iter().filter_map(|&k| KeyboardUsage::new(k as u16).ok()).collect();
        c.set_main_keyboard_usages(self.keyboard.as_mut().unwrap(), held).await.map_err(|e| format!("keys: {e}"))
    }

    async fn home(&mut self) -> Result<(), String> {
        if self.buttons.is_none() {
            let c = IndigoHidClient::connect_rsd(&mut self.adapter, &mut self.rsd).await;
            self.buttons = Some(c.map_err(|e| format!("button service: {e:?}"))?);
        }
        let b = self.buttons.as_mut().unwrap();
        for (state, wait) in [(ButtonState::Down, 50), (ButtonState::Up, 0)] {
            b.send_button(0x0C, 0x40, state).await.map_err(|e| format!("home: {e:?}"))?;
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
        Ok(())
    }
}

/// Where on the upright phone a point of the shown picture is. `u`, `v`: 0 to 1 from the
/// picture's top left; `turns`: clockwise quarter turns it is shown with.
pub fn spot(u: f32, v: f32, turns: u32) -> Spot {
    let (x, y) = match turns % 4 { 0 => (u, v), 1 => (v, 1.0 - u), 2 => (1.0 - u, 1.0 - v), _ => (1.0 - v, u) };
    let n = |a: f32| (a.clamp(0.0, 1.0) * 65535.0).round() as u16;
    (n(x), n(y))
}

/// USB keyboard code of a Windows scan code. By place on the keyboard: the phone applies its own
/// layout. Left Ctrl is the iPhone's Command, so that Ctrl+C copies.
pub fn usage(scan: u8, extended: bool) -> Option<u8> {
    if extended {
        return Some(match scan {
            0x1C => 0x58, 0x1D => 0xE4, 0x35 => 0x54, 0x38 => 0xE6, 0x47 => 0x4A, 0x48 => 0x52, 0x49 => 0x4B, 0x4B => 0x50,
            0x4D => 0x4F, 0x4F => 0x4D, 0x50 => 0x51, 0x51 => 0x4E, 0x52 => 0x49, 0x53 => 0x4C,
            _ => return None,
        });
    }
    // Scan codes 0x01 to 0x58 in order; 0 where there is none.
    const CODES: [u8; 0x58] = [
        0x29, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x2B, // Esc 1..0 - = Backspace Tab
        0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x28, 0xE3, // Q..P [ ] Enter Ctrl
        0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x35, 0xE1, 0x31, // A..L ; ' ` Shift backslash
        0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0xE5, 0x55, 0xE2, 0x2C, 0x39, // Z../ Shift * Alt Space Caps
        0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x53, 0x47, // F1..F10 NumLock ScrollLock
        0x5F, 0x60, 0x61, 0x56, 0x5C, 0x5D, 0x5E, 0x57, 0x59, 0x5A, 0x5B, 0x62, 0x63, // number pad
        0, 0, 0x64, 0x44, 0x45, // <> F11 F12
    ];
    CODES.get((scan as usize).wrapping_sub(1)).copied().filter(|&c| c != 0)
}

#[test]
fn keys_land_on_the_right_codes() {
    // Scan codes of A, Z, 1, Enter, space, left Ctrl, F12, number pad 0, and the right arrow.
    let all = [(0x1E, 0x04), (0x2C, 0x1D), (0x02, 0x1E), (0x1C, 0x28), (0x39, 0x2C), (0x1D, 0xE3), (0x58, 0x45), (0x52, 0x62)];
    for (scan, code) in all { assert_eq!(usage(scan, false), Some(code), "{scan:#x}") }
    assert_eq!((usage(0x4D, true), usage(0, false), usage(0x54, false), usage(0xFF, false)), (Some(0x4F), None, None, None));
}

#[test]
fn touches_follow_the_turned_picture() {
    const M: u16 = 65535;
    // The phone's top left corner is at the top right after one turn clockwise, and so on.
    assert_eq!([spot(0., 0., 0), spot(1., 0., 1), spot(1., 1., 2), spot(0., 1., 3)], [(0, 0); 4]);
    assert_eq!([spot(1., 0., 0), spot(1., 1., 1), spot(0., 1., 2), spot(0., 0., 3)], [(M, 0); 4]);
    assert_eq!(spot(9., -9., 0), (M, 0));
}

//! Shows an iPhone's screen on the PC over its USB cable, Wi-Fi or AirPlay, with sound.
//! This file holds the window: mouse, keyboard, and the thread that talks to the phone.
#![windows_subsystem = "windows"]

mod air;
mod airplay;
mod art;
mod audio;
mod check;
mod control;
mod mf;
mod phone;
mod scan;
mod settings;
mod ui;
mod video;
mod wifi;

use settings::{Pick, Settings};

use std::os::windows::process::CommandExt as _;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use control::Input;
use phone::{Phone, Step, Trouble, log};
use ui::{Act, Device, Page, Way, app};
use video::{CONTROL, Msg};

/// Smallest size of the window's inside, in units of 1/96 inch: with help to read, and while
/// mirroring.
pub const MIN: (i32, i32) = (340, 560);
pub const MIN_LIVE: (i32, i32) = (320, 240);
/// From the picture thread: the upright picture's size changed (wparam x lparam).
pub const WM_FIT: u32 = WM_APP;
const NAME: PCWSTR = w!("Pocketwide");
const LOOKING: &str = "Looking for your iPhone on Wi-Fi";

static PICTURE: OnceLock<Sender<Msg>> = OnceLock::new();
static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static NET: LazyLock<tokio::runtime::Runtime> =
    LazyLock::new(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name(NET_THREAD).build().expect("network threads"));
const NET_THREAD: &str = "network";

/// Something that runs until the person goes elsewhere: a search for phones, or one phone's stream.
#[derive(Default)]
struct Session {
    quit: AtomicBool,
    wake: tokio::sync::Notify,
}

fn main() {
    std::panic::set_hook(Box::new(|p| {
        log(&format!("crash: {p}"));
        // One failed network task, say from an odd message, ends only itself. Without any of the
        // other threads the window would stay open but dead.
        if std::thread::current().name() != Some(NET_THREAD) { fatal("Something went wrong and Pocketwide has to close.") }
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    if let Err(e) = run(ui::WAYS.into_iter().find(|w| has(way_flag(*w))), has("--stats")) {
        log(&format!("window: {e}"));
        let text = HSTRING::from(format!("The app could not start.\n\n{e}\n\nUpdating the graphics driver may help."));
        unsafe { MessageBoxW(None, &text, NAME, MB_ICONERROR); }
    }
}

/// Tells the person that the app can't go on, and ends it.
fn fatal(why: &str) -> ! {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Relaxed) { loop { std::thread::park() } }
    log(why);
    let text = HSTRING::from(format!("{why}\n\nOpen the log file? It helps when you report the problem."));
    // On its own thread: here, the box would let the broken window run on.
    let _ = std::thread::spawn(move || unsafe {
        if MessageBoxW(None, &text, NAME, MB_ICONERROR | MB_YESNO | MB_TOPMOST | MB_SETFOREGROUND) == IDYES { open_log() }
    }).join();
    std::process::exit(1)
}

/// False if the app is open already; its window is in front now.
fn only_one() -> Result<bool> {
    unsafe {
        // Ten seconds, as closing takes up to three and a slow PC needs a while to open.
        for _ in 0..100 {
            let one = CreateMutexW(None, false, w!("Local\\pocketwide"))?; // held until the app ends
            if GetLastError() != ERROR_ALREADY_EXISTS { return Ok(true) }
            let _ = CloseHandle(one);
            // One that is still opening or already closing is hidden.
            if let Ok(first) = FindWindowW(w!("pocketwide"), None) && IsWindowVisible(first).as_bool() {
                if IsIconic(first).as_bool() { let _ = ShowWindow(first, SW_RESTORE); }
                let _ = SetForegroundWindow(first);
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(false)
    }
}

fn way_flag(w: Way) -> &'static str {
    match w { Way::Cable => "--cable", Way::Wifi => "--wifi", Way::Air => "--airplay" }
}

fn run(way: Option<Way>, stats: bool) -> Result<()> {
    unsafe {
        if !only_one()? { return Ok(()) }
        // Not earlier: this starts a new log file.
        log(&format!("pocketwide {} on Windows build {}", env!("CARGO_PKG_VERSION"), check::build().unwrap_or(0)));
        let hwnd = open_window()?;
        let (tx, rx) = channel();
        let _ = PICTURE.set(tx);
        let raw = hwnd.0 as isize;
        let picture = std::thread::spawn(move || video::run(HWND(raw as _), rx, stats));
        apply_volume();
        stay_on_top(hwnd);
        follow_windows(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        look(way.unwrap_or_else(|| app(|a| {
            let first = match a.set.get(Pick::First) { 0 => a.set.last, v => v };
            ui::WAYS[first as usize - 1]
        })), true);
        SetTimer(Some(hwnd), 1, 200, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        stop(Page::List);
        send(Msg::Quit);
        let _ = picture.join();
        // Lets the phone know that mirroring ended, so its screen-sharing sign goes away.
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && ONE.try_lock().is_err() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}

pub fn send(m: Msg) {
    if let Some(p) = PICTURE.get() { let _ = p.send(m); }
}

/// Draws the window again, once for however many times this is called meanwhile.
pub fn redraw() {
    if !CONTROL.dirty.swap(true, Relaxed) { send(Msg::Redraw) }
}

// ---- the phone

/// Held by the session that talks to the phone, so a new one waits until the old one is gone.
static ONE: Mutex<()> = Mutex::new(());

/// Ends what runs now, shows `page` and runs `job` once the old one is gone.
fn start<F: Future<Output = ()>>(page: Page, job: impl FnOnce(Arc<Session>) -> F + Send + 'static) {
    let s = Arc::new(Session::default());
    stop(page);
    *SESSION.lock().unwrap() = Some(s.clone());
    std::thread::spawn(move || {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        NET.block_on(job(s));
    });
}

/// Lists the phones that can be reached this way. None is shown until the person picks it, or
/// `fresh` lets the app do that: not after Disconnect, or the stream would start again at once.
fn look(way: Way, fresh: bool) {
    app(|a| {
        (a.way, a.missing) = (way, None);
        a.alone = fresh && a.set.on(Pick::Alone);
        a.found.clear();
    });
    start(Page::List, move |s| async move {
        let search = async {
            match way { Way::Cable => find_cable(&s).await, Way::Wifi => find_wifi(&s).await, Way::Air => receive(&s).await }
        };
        tokio::select! { _ = s.stopped() => {}, _ = search => {} }
    });
}

/// The person picked phone `i` of the list.
fn pick(i: usize) {
    let Some((way, id)) = app(|a| Some((a.way, a.found.get(i)?.id.clone()))) else { return };
    if way == Way::Air {
        // It sends already; just show it.
        app(|a| a.page = Page::Live);
        redraw();
    } else {
        start(Page::Busy("Connecting"), move |s| async move { session(&s, way == Way::Wifi, &id).await });
    }
}

/// Runs the setup check and shows the results as they come.
/// `save`: looks closer and writes what it found to a file.
fn check_setup(save: bool) {
    app(|a| (a.checks, a.saved) = (check::NONE, save.then(|| "Scanning for the log file. This takes up to a minute.".into())));
    start(Page::Check, move |s| async move {
        let me = s.clone();
        let set = move |i: usize, found| {
            app(|a| if !me.quit.load(Relaxed) { a.checks[i] = found });
            redraw();
        };
        if !save {
            tokio::select! { _ = s.stopped() => {}, _ = check::run(set) => {} }
            return;
        }
        let file = tokio::select! { _ = s.stopped() => return, r = scan::run(set) => r };
        app(|a| a.saved = Some(match &file {
            Ok(f) => format!("Saved: {}", f.display()),
            Err(e) => format!("Windows did not let Pocketwide save the file. {e}"),
        }));
        redraw();
        if let Ok(f) = file {
            // Explorer needs the quotes right after the comma.
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", f.display())).spawn();
        }
    });
}

/// The button of row `i` in the results: opens what fixes it, or a help page that goes back to the
/// results once it is done.
fn fix(i: usize) {
    if i == check::VIDEO && mf::missing() { return open(ui::WINDOWS_PARTS) }
    if let Some((_, url)) = check::CHECKS[i].link { return open(url) }
    let words = app(|a| a.checks[i].1);
    let Some(trouble) = check::how(i, words) else { return };
    start(Page::Help(trouble.clone()), move |s| async move {
        let solved = async {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if phone::solved(&trouble).await { break }
            }
        };
        tokio::select! { _ = s.stopped() => return, _ = solved => {} }
        if !s.quit.load(Relaxed) { check_setup(false) }
    });
    app(|a| a.from_check = true);
    redraw();
}

fn stop(page: Page) {
    let old = SESSION.lock().unwrap().take();
    if let Some(s) = old {
        s.quit.store(true, Relaxed);
        s.wake.notify_one();
    }
    app(|a| a.leave(page));
    control::end();
    CONTROL.locked.store(false, Relaxed);
    send(Msg::Stop);
    redraw();
}

impl Session {
    async fn stopped(&self) {
        while !self.quit.load(Relaxed) { self.wake.notified().await }
    }

    /// Puts phones, or why there are none, in the list.
    fn list(&self, found: Vec<Device>, missing: Option<Trouble>) {
        let new = app(|a| {
            if self.quit.load(Relaxed) || (&a.found, &a.missing) == (&found, &missing) { return false }
            (a.found, a.missing) = (found, missing);
            true
        });
        if !new { return }
        redraw();
        // shortcut: a second phone that shows up a moment later is too late, until someone owns two.
        let alone = app(|a| {
            let known = a.found.len() == 1 && (a.way == Way::Air || phone::wifi_ids().contains(&a.found[0].id));
            known && std::mem::take(&mut a.alone)
        });
        if alone { pick(0) }
    }
}

async fn find_cable(s: &Session) {
    let mut names = Default::default();
    loop {
        match phone::plugged(&mut names).await {
            Ok(all) => s.list(
                all.into_iter().map(|(id, name)| Device { id, name, about: "Plugged in and ready" }).collect(),
                Some(Trouble::NoPhone),
            ),
            Err(t) => s.list(vec![], Some(t)),
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn find_wifi(s: &Arc<Session>) {
    let mut names = Default::default();
    let known = Arc::new(Mutex::new(Default::default()));
    // When each phone was last on the network.
    let seen = Arc::new(Mutex::new(Vec::<(String, Instant)>::new()));
    let mut first = true;
    loop {
        let cable = phone::plugged(&mut names).await.unwrap_or_default();
        let ids = phone::wifi_ids();
        let show = {
            let (s, seen) = (s.clone(), seen.clone());
            move |searched: bool| {
                let on: Vec<String> = seen.lock().unwrap().iter().map(|x| x.0.clone()).collect();
                let mut all: Vec<Device> = on.iter()
                    .map(|id| Device { id: id.clone(), name: phone::wifi_name(id), about: "On your Wi-Fi and ready" })
                    .collect();
                // One with a key is probably about to show up on the network; give it a moment.
                all.extend(cable.iter().filter(|c| !on.contains(&c.0) && (searched || !ids.contains(&c.0))).map(|(id, name)| Device {
                    id: id.clone(), name: name.clone(), about: "On the cable. Start sets up Wi-Fi",
                }));
                let missing = if ids.is_empty() { Some(Trouble::WifiSetup) } else { searched.then_some(Trouble::NotOnWifi) };
                s.list(all, missing);
            }
        };
        show(!first);
        let (known, seen_, s_) = (known.clone(), seen.clone(), s.clone());
        let _ = tokio::task::spawn_blocking(move || phone::on_wifi(Duration::from_secs(4), &known, |id| {
            let mut seen = seen_.lock().unwrap();
            seen.retain(|x| x.0 != id);
            seen.push((id, Instant::now()));
            seen.sort();
            drop(seen);
            if !s_.quit.load(Relaxed) { show(!first) }
            s_.quit.load(Relaxed)
        })).await;
        seen.lock().unwrap().retain(|x| x.1.elapsed() < Duration::from_secs(12));
        first = false;
    }
}

/// AirPlay: waits for phones to connect. They show up in the list, and send from then on.
async fn receive(s: &Session) {
    CONTROL.upright.store(0, Relaxed); // the phone turns the picture itself
    CONTROL.extra.store(0, Relaxed);
    CONTROL.display.0.store(0, Relaxed);
    let Ok(data_dir) = phone::data_dir() else { return };
    if mf::missing() { return s.list(vec![], Some(Trouble::NoDecoder)) }
    let config = airplay::Config { name: app(|a| a.set.airplay_name().into()), hevc: video::has_decoder(), data_dir };
    match airplay::Server::start(config, Arc::new(air::Air::default())).await {
        Ok(_server) => {
            s.list(vec![], Some(Trouble::AirPlay));
            std::future::pending().await // until this is dropped, which hangs up
        }
        Err(e) => {
            log(&e);
            s.list(vec![], Some(Trouble::Other(e)));
        }
    }
}

async fn session(s: &Session, wifi: bool, id: &str) {
    log(if wifi { "start over Wi-Fi" } else { "start over the cable" });
    let quit = || s.quit.load(Relaxed);
    let show = |page: Page| {
        app(|a| {
            if quit() { return }
            // While someone reads how to fix the Wi-Fi, keep the page and search on quietly.
            let reading = matches!(a.page, Page::Help(_)) && page == Page::Busy(LOOKING);
            // After a break the last picture stays until the phone is back or has to be unlocked.
            if a.lost {
                a.locked = page == Page::Help(Trouble::Locked);
                CONTROL.locked.store(a.locked, Relaxed);
                if matches!(page, Page::Busy(_) | Page::Help(Trouble::Locked | Trouble::NoPhone | Trouble::NotOnWifi | Trouble::Other(_))) { return }
                a.leave(page);
            } else if !reading { a.page = page }
        });
        redraw();
    };
    let tell = |step: Step| show(match step {
        Step::Busy(what) => Page::Busy(what),
        Step::Help(t) => Page::Help(t),
    });
    while !quit() {
        let phone = tokio::select! {
            _ = s.stopped() => return,
            r = async {
                if !video::has_decoder() { return Err(Trouble::NoDecoder) }
                Phone::connect(wifi, id, LOOKING, &tell).await
            } => r,
        };
        match phone {
            Ok(phone) => {
                let r = mirror(s, phone).await;
                log(&format!("ended: {r:?}"));
                if quit() { return }
                if app(|a| {
                    (a.lost, a.control, a.menu) = (a.page == Page::Live, false, false);
                    a.lost
                }) { send(Msg::Lost) } else { send(Msg::Stop) }
                show(Page::Busy("Connecting"));
            }
            Err(t) => {
                log(&format!("{t:?}"));
                show(Page::Help(t));
                tokio::select! { _ = s.stopped() => {}, _ = tokio::time::sleep(Duration::from_millis(1500)) => {} }
            }
        }
    }
}

async fn mirror(s: &Session, mut phone: Phone) -> std::result::Result<(), String> {
    let mut sound = audio::Audio::start(audio::CONFIG, audio::RATE).inspect_err(|e| log(&format!("{e}; no sound"))).ok();
    if let Some((w, h)) = phone.display().await {
        log(&format!("display {w}x{h}"));
        CONTROL.display.0.store(w, Relaxed);
        CONTROL.display.1.store(h, Relaxed);
    }
    phone.watch(&CONTROL.upright, &CONTROL.locked);
    phone.control();
    while !s.quit.load(Relaxed) {
        send(Msg::Start { hevc: true });
        let sharp = app(|a| a.set.sharp);
        phone
            .stream(
                sharp,
                &CONTROL.want_key,
                &s.wake,
                || s.quit.load(Relaxed) || app(|a| a.set.sharp) != sharp,
                |data, made| send(Msg::Frame(video::Frame { data, at: Instant::now(), made: Some(made) })),
                |aac| {
                    let Some(sound) = &mut sound else { return };
                    sound.packet(aac);
                    if CONTROL.stats.load(Relaxed) { sound.print() }
                },
            )
            .await?;
    }
    Ok(())
}

// ---- the window

fn open_window() -> Result<HWND> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(module.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("pocketwide"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let px = |v: i32| v * GetDpiForSystem() as i32 / 96;
        CreateWindowExW(
            Default::default(), class.lpszClassName, NAME, WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, px(960), px(640), None, None, Some(module.into()), None,
        )
    }
}

extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static DRAG: AtomicBool = AtomicBool::new(false);
    /// The mouse button holds a finger on the phone.
    static TOUCH: AtomicBool = AtomicBool::new(false);
    static KEYS: Mutex<Vec<u8>> = Mutex::new(vec![]);
    let control = app(|a| a.control && a.page == Page::Live);
    static MOUSE: Mutex<(i32, i32)> = Mutex::new((-1, -1));
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                // Windows also sends this when only the window moved.
                if std::mem::replace(&mut *MOUSE.lock().unwrap(), (x, y)) == (x, y) { return LRESULT(0) }
                if TOUCH.load(Relaxed) {
                    if let Some(p) = on_phone(hwnd, x, y, true) { control::send(Input::Touch(p)) }
                    return LRESULT(0);
                }
                app(|a| {
                    a.moved = Instant::now();
                    a.hover = a.at(x as f32, y as f32);
                    if a.hover != a.pressed { a.pressed = None }
                });
                if DRAG.load(Relaxed) { drag_volume(x) }
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                redraw();
            }
            WM_MOUSELEAVE => {
                *MOUSE.lock().unwrap() = (-1, -1);
                app(|a| {
                    (a.hover, a.pressed) = (None, None);
                    a.moved -= Duration::from_secs(2); // hide soon
                });
                redraw();
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let hit = app(|a| {
                    a.focus = None;
                    a.moved = Instant::now();
                    a.at(x as f32, y as f32)
                });
                match hit {
                    Some(Act::Volume) => {
                        DRAG.store(true, Relaxed);
                        SetCapture(hwnd);
                        drag_volume(x);
                    }
                    // Works when the button comes up, so that one can still slide off it.
                    Some(act) => app(|a| a.pressed = Some(act)),
                    None if app(|a| std::mem::take(&mut a.menu)) => {}
                    None if control => if let Some(p) = on_phone(hwnd, x, y, false) {
                        TOUCH.store(true, Relaxed);
                        SetCapture(hwnd);
                        app(|a| a.moved -= Duration::from_secs(9)); // nothing in the way of the finger
                        control::send(Input::Touch(p));
                    },
                    None if msg == WM_LBUTTONDBLCLK && app(|a| a.page == Page::Live) => toggle_fullscreen(hwnd),
                    None => {}
                }
                redraw();
            }
            WM_LBUTTONUP if DRAG.swap(false, Relaxed) => {
                let _ = ReleaseCapture();
                app(|a| a.set.save());
            }
            WM_LBUTTONUP if TOUCH.swap(false, Relaxed) => {
                if let Some(p) = on_phone(hwnd, x, y, true) { control::send(Input::Lift(p)) }
                let _ = ReleaseCapture();
            }
            WM_LBUTTONUP => {
                if let Some(act) = app(|a| a.pressed.take()) { click(hwnd, act) }
                redraw();
            }
            WM_CAPTURECHANGED => {
                DRAG.store(false, Relaxed);
                if TOUCH.swap(false, Relaxed) {
                    let at = *MOUSE.lock().unwrap();
                    if let Some(p) = on_phone(hwnd, at.0, at.1, true) { control::send(Input::Lift(p)) }
                }
            }
            WM_RBUTTONDOWN if control => control::send(Input::Home),
            WM_MOUSEWHEEL if control => {
                let mut at = POINT { x, y }; // of the screen, unlike the other messages
                let _ = ScreenToClient(hwnd, &mut at);
                let by = (wp.0 >> 16) as i16 as i32;
                let by = app(|a| match a.set.get(Pick::Pace) { 1 => by / 2, 2 => by * 2, _ => by } * if a.set.on(Pick::Wheel) { -1 } else { 1 });
                if let (Some(p), Some(q)) = (on_phone(hwnd, at.x, at.y, false), on_phone(hwnd, at.x, at.y + by, true)) {
                    control::send(Input::Wheel(p, (q.0 as i32 - p.0 as i32, q.1 as i32 - p.1 as i32)));
                }
            }
            WM_KILLFOCUS => if !std::mem::take(&mut *KEYS.lock().unwrap()).is_empty() { control::send(Input::Keys(vec![])) },
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP if control && !for_the_app(wp.0 as u16) => {
                let mut held = KEYS.lock().unwrap();
                let before = held.clone();
                if let Some(k) = control::usage((lp.0 >> 16) as u8, lp.0 >> 24 & 1 == 1) {
                    held.retain(|&h| h != k);
                    if lp.0 >> 31 & 1 == 0 { held.push(k) }
                    // Holding a key sends it again and again; the phone repeats by itself.
                    if before.len() != held.len() { control::send(Input::Keys(held.clone())) }
                }
            }
            WM_MOUSEWHEEL if app(|a| a.page == Page::Live) => change_volume(((wp.0 >> 16) as i16).signum() as i32 * 5),
            WM_MOUSEWHEEL => scroll(-((wp.0 >> 16) as i16 as f32) * 0.8),
            WM_SETTINGCHANGE => follow_windows(hwnd),
            WM_CHAR => {
                app(|a| if a.typing() {
                    match char::from_u32(wp.0 as u32) {
                        Some('\u{8}') => { a.set.name.pop(); }
                        Some(c) => a.set.write_name(c),
                        None => {} // half of a letter beyond the first 65536
                    }
                    a.set.save();
                });
                redraw();
            }
            WM_KEYDOWN => key(hwnd, VIRTUAL_KEY(wp.0 as u16)),
            WM_TIMER => tick(hwnd),
            WM_FIT if app(|a| a.page == Page::Live) => fit_window(hwnd, wp.0 as i32, lp.0 as i32),
            WM_SIZE => redraw(),
            WM_EXITSIZEMOVE => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                app(|a| if a.page == Page::Live {
                    a.set.long = (r.right.max(r.bottom) as f32 / ui::scale(hwnd)) as u32;
                    a.set.save();
                });
            }
            WM_GETMINMAXINFO => {
                let r = smallest(hwnd);
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: r.right - r.left, y: r.bottom - r.top };
            }
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_PAINT => {
                redraw();
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_ERASEBKGND => return LRESULT(1),
            // Not destroyed yet: the picture thread still draws in it until `run` has stopped it.
            WM_CLOSE => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

/// Keys that work in the app also while the keyboard belongs to the phone.
fn for_the_app(k: u16) -> bool {
    match VIRTUAL_KEY(k) {
        VK_F8 | VK_F11 => true,
        VK_F4 => (unsafe { GetKeyState(VK_MENU.0 as i32) }) < 0,
        VK_ESCAPE => app(|a| a.fullscreen),
        _ => false,
    }
}

/// The place on the phone's screen under a point in the window. None beside the picture, unless
/// `near` moves it to the edge.
fn on_phone(hwnd: HWND, x: i32, y: i32, near: bool) -> Option<control::Spot> {
    let (shape, turns) = *CONTROL.view.lock().unwrap();
    if shape.0 == 0 { return None }
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    let r = video::fit(r.right, r.bottom, shape);
    let (u, v) = ((x - r.left) as f32 / (r.right - r.left).max(1) as f32, (y - r.top) as f32 / (r.bottom - r.top).max(1) as f32);
    (near || (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then(|| control::spot(u, v, turns))
}

fn toggle_control() {
    app(|a| {
        if a.way == Way::Air {
            return a.say("AirPlay only sends picture and sound. Use Cable or Wi-Fi to control the phone.");
        }
        a.control ^= true;
        log(if a.control { "control on" } else { "control off" });
        (a.menu, a.focus) = (false, None);
        a.say(if a.control { "Your mouse is now a finger. F8 to stop." } else { "Control is off." });
    });
    redraw();
}

fn smallest(hwnd: HWND) -> RECT {
    let (min, s) = (if app(|a| a.page == Page::Live) { MIN_LIVE } else { MIN }, ui::scale(hwnd));
    outer(hwnd, (min.0 as f32 * s) as i32, (min.1 as f32 * s) as i32)
}

/// Five times a second: draw again when something should appear or go away.
fn tick(hwnd: HWND) {
    static LAST: Mutex<Option<(bool, bool, bool, bool, String)>> = Mutex::new(None);
    let locked = CONTROL.locked.load(Relaxed);
    let (live, now) = app(|a| {
        a.locked = locked;
        (a.page == Page::Live, (a.controls_shown(), a.toast_shown().is_some(), locked, a.lost, a.speed.clone()))
    });
    unsafe {
        // Controller input goes to the phone, so Windows would think the PC is idle.
        SetThreadExecutionState(if live { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
        let mut at = POINT::default();
        if live && !(now.0 || now.2 || now.3) && GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == hwnd {
            let _ = ScreenToClient(hwnd, &mut at);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            if at.x >= 0 && at.y >= 0 && at.x < r.right && at.y < r.bottom {
                SetCursor(None);
            }
        }
    }
    if !live && !app(|a| a.fullscreen) && !unsafe { IsIconic(hwnd) }.as_bool() {
        // A window made small while mirroring may be too small to read help in.
        let (mut r, min) = (RECT::default(), smallest(hwnd));
        let _ = unsafe { GetWindowRect(hwnd, &mut r) };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (nw, nh) = (w.max(min.right - min.left), h.max(min.bottom - min.top));
        if (w, h) != (nw, nh) {
            let _ = unsafe { SetWindowPos(hwnd, None, 0, 0, nw, nh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }
    static WAS_LIVE: AtomicBool = AtomicBool::new(false);
    if WAS_LIVE.swap(live, Relaxed) != live {
        let (full, want, grab) = app(|a| (a.fullscreen, live && a.set.on(Pick::Stream), live && !a.control && a.way != Way::Air && a.set.on(Pick::Grab)));
        // The start window goes back to a window.
        if if live { want && !full } else { full } { toggle_fullscreen(hwnd) }
        if grab { toggle_control() }
    }
    if LAST.lock().unwrap().replace(now.clone()) != Some(now) { redraw() }
}

fn key(hwnd: HWND, k: VIRTUAL_KEY) {
    let (live, prefs, typing, focus) = app(|a| (a.page == Page::Live, a.page == Page::Settings, a.typing(), a.focus));
    if typing && !matches!(k, VK_TAB) {
        // Everything else comes as WM_CHAR.
        if matches!(k, VK_RETURN | VK_ESCAPE) { app(|a| a.focus = None) }
        return redraw();
    }
    match k {
        VK_ESCAPE if prefs => click(hwnd, Act::Close),
        VK_UP | VK_RIGHT if focus == Some(Act::Volume) => change_volume(5),
        VK_DOWN | VK_LEFT if focus == Some(Act::Volume) => change_volume(-5),
        VK_TAB => app(|a| {
            let n = a.hits.len();
            if n == 0 { return a.moved = Instant::now() } // shows the controls; Tab again moves
            let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let now = a.focus.and_then(|f| a.hits.iter().position(|h| h.0 == f));
            let next = match (now, back) {
                (None, false) => 0,
                (None, true) => n - 1,
                (Some(i), false) => (i + 1) % n,
                (Some(i), true) => (i + n - 1) % n,
            };
            a.focus = Some(a.hits[next].0);
            // Scrolls it into view.
            let mut r = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut r) };
            let (s, h, at) = (ui::scale(hwnd), r.bottom as f32, a.hits[next].1);
            let by = if at.y < 70.0 * s { at.y - 70.0 * s } else { (at.y + at.h + 24.0 * s - h).max(0.0) };
            if !a.focus.is_some_and(ui::stays) { a.scroll = (a.scroll + by / s).clamp(0.0, a.reach) }
        }),
        VK_RETURN | VK_SPACE => if let Some(act) = app(|a| a.focus) { click(hwnd, act) },
        VK_ESCAPE => {
            let done = app(|a| std::mem::take(&mut a.menu) || a.focus.take().is_some());
            if !done && app(|a| a.fullscreen) { toggle_fullscreen(hwnd) }
        }
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if !live => scroll(match k { VK_UP => -60.0, VK_DOWN => 60.0, VK_PRIOR => -400.0, _ => 400.0 }),
        VK_F8 if live => toggle_control(),
        VK_F11 => toggle_fullscreen(hwnd),
        VK_UP if live => change_volume(5),
        VK_DOWN if live => change_volume(-5),
        VK_M if live => click(hwnd, Act::Mute),
        VK_R if live => click(hwnd, Act::Turn),
        VK_S if live => click(hwnd, Act::Shot),
        _ => return,
    }
    redraw();
}

fn click(hwnd: HWND, act: Act) {
    match act {
        // The results are of all three ways, so nothing has to run again.
        Act::Way(way) if app(|a| a.page == Page::Check) => app(|a| a.way = way),
        Act::Way(way) => {
            app(|a| a.set.last = way as u8 + 1);
            look(way, app(|a| a.way) != way);
        }
        Act::Check | Act::Again => check_setup(false),
        Act::Scan => check_setup(true),
        Act::Fix(i) => fix(i as usize),
        Act::Device(i) => pick(i as usize),
        Act::Back | Act::Close => look(app(|a| a.way), false),
        Act::Settings => {
            start(Page::Settings, |_| async {});
            app(|a| (a.part, a.asked, a.told) = (0, None, None));
        }
        Act::Part(i) => app(|a| (a.part, a.scroll, a.asked, a.told) = (i, 0.0, None, None)),
        Act::Pick(what, to) => {
            app(|a| a.set.pick(what, to));
            if what == Pick::Theme { follow_windows(hwnd) }
        }
        Act::Name => app(|a| a.focus = Some(Act::Name)),
        Act::OpenShots => {
            let dir = app(|a| a.set.shots());
            let _ = std::fs::create_dir_all(&dir);
            open(&dir.to_string_lossy());
        }
        Act::PickShots => if let Some(dir) = pick_folder(hwnd) { app(|a| a.set.folder = dir) },
        Act::Licences => if let Ok(d) = phone::data_dir() {
            let file = d.join("licences.txt");
            if std::fs::write(&file, LICENCES).is_ok() { open(&file.to_string_lossy()) }
        },
        Act::Forget | Act::Reset => app(|a| (a.asked, a.told) = (Some(act), None)),
        Act::Keep => app(|a| a.asked = None),
        Act::Sure => {
            let what = app(|a| { a.told = a.asked.take(); a.told });
            if what == Some(Act::Forget) { phone::forget() }
            if what == Some(Act::Reset) {
                app(|a| a.set = Settings::default());
                apply_volume();
                stay_on_top(hwnd);
                follow_windows(hwnd);
            }
        }
        Act::Control => toggle_control(),
        Act::Homescreen => control::send(Input::Home),
        Act::Link => {
            let page = app(|a| a.page.clone());
            let trouble = match page { Page::Help(t) => Some(t), _ => app(|a| a.missing.clone()) };
            if let Some(t) = trouble
                && let Some((_, url)) = ui::advice(&t).link { open(url) }
        }
        Act::OpenLog => open_log(),
        Act::Report => open("https://github.com/rosenberg-2002/pocketwide/issues"),
        Act::Versions => open("https://github.com/rosenberg-2002/pocketwide/releases"),
        Act::Mute => {
            app(|a| a.set.muted ^= true);
            apply_volume();
        }
        Act::Volume => {}
        Act::Turn => { CONTROL.extra.fetch_add(1, Relaxed); }
        Act::Shot => send(Msg::Shot),
        Act::Menu => app(|a| a.menu ^= true),
        Act::CloseMenu => app(|a| a.menu = false),
        Act::Sharp | Act::Light => {
            app(|a| a.set.sharp = act == Act::Sharp);
            if let Some(s) = &*SESSION.lock().unwrap() { s.wake.notify_one() }
        }
        Act::Top => {
            app(|a| a.set.top ^= true);
            stay_on_top(hwnd);
        }
        Act::Speed => app(|a| a.set.speed ^= true),
        Act::Full => toggle_fullscreen(hwnd),
    }
    app(|a| a.set.save());
}

/// What the exe contains besides its own code.
const LICENCES: &str = concat!(
    "Pocketwide is free software under the GNU General Public License, version 3.\r\n\r\n",
    "===== idevice =====\r\n", include_str!("../licenses/idevice.txt"),
    "\r\n===== FFmpeg (sound decoder) =====\r\n", include_str!("../licenses/ffmpeg-LGPL-2.1.txt"),
    "\r\n===== Gabarito font =====\r\n", include_str!("../licenses/Gabarito-OFL.txt"),
    "\r\n===== Figtree font =====\r\n", include_str!("../licenses/Figtree-OFL.txt"),
    "\r\n", include_str!("../licenses/rust-crates.txt"),
    "\r\n", include_str!("../licenses/runtime.txt"),
    "\r\n===== GNU General Public License =====\r\n", include_str!("../LICENSE"),
);

/// Windows' own window to choose a folder. None when it was closed.
fn pick_folder(hwnd: HWND) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let window: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        window.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        window.Show(Some(hwnd)).ok()?;
        let path = window.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let dir = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as _));
        dir
    }
}

fn open_log() {
    if let Ok(d) = phone::data_dir() { open(&d.join("log.txt").to_string_lossy()) }
}

fn open(what: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL); }
}

fn scroll(by: f32) {
    app(|a| a.scroll = (a.scroll + by).clamp(0.0, a.reach));
    redraw();
}

/// Puts the chosen theme on, which may be Windows' own, and takes over whether Windows moves things.
fn follow_windows(hwnd: HWND) {
    let (mut light, mut size, mut motion) = (1u32, 4u32, windows::core::BOOL(1));
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD, None, Some((&raw mut light).cast()), Some(&mut size),
        );
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut motion).cast()), Default::default());
        let dark = app(|a| {
            a.dark = match a.set.get(Pick::Theme) { 0 => light == 0, v => v == 2 };
            a.motion = motion.as_bool();
            a.dark
        });
        // Windows wants 0x00BBGGRR.
        let turned = |c: u32| (c & 0xff) << 16 | c & 0xff00 | c >> 16;
        for (what, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32), (DWMWA_CAPTION_COLOR, turned(ui::rail(dark))),
            (DWMWA_TEXT_COLOR, turned(if dark { 0xFAF8F5 } else { 0x17161A })),
        ] {
            let _ = DwmSetWindowAttribute(hwnd, what, (&raw const value).cast(), 4); // Windows 10 has no such colors
        }
    }
    redraw();
}

fn drag_volume(x: i32) {
    app(|a| if let Some((_, r)) = a.hits.iter().find(|h| h.0 == Act::Volume) {
        a.set.volume = r.percent(x as f32);
        a.set.muted = false;
    });
    apply_volume();
}

fn change_volume(by: i32) {
    app(|a| {
        a.set.volume = (a.set.volume as i32 + by).clamp(0, 100) as u8;
        a.set.muted = false;
        a.moved = Instant::now();
        a.set.save();
    });
    apply_volume();
}

fn apply_volume() {
    audio::VOLUME.store(app(|a| if a.set.muted { 0 } else { a.set.volume as u32 }), Relaxed);
    redraw();
}

fn stay_on_top(hwnd: HWND) {
    let place = if app(|a| a.set.top) { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe { let _ = SetWindowPos(hwnd, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
}

/// The window around an inside of `w` x `h` pixels.
fn outer(hwnd: HWND, w: i32, h: i32) -> RECT {
    let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
    let _ = unsafe { AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, Default::default(), (ui::scale(hwnd) * 96.0) as u32) };
    r
}

fn monitor(hwnd: HWND) -> MONITORINFO {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) };
    info
}

/// Gives the window the shape of the picture, so that no black bars show. Only when the picture
/// first appears or turns; after that the person resizes it as they like.
fn fit_window(hwnd: HWND, pw: i32, ph: i32) {
    unsafe {
        if app(|a| a.fullscreen) || IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() { return }
        let area = monitor(hwnd).rcWork;
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let frame = outer(hwnd, 0, 0);
        let (fw, fh) = (frame.right - frame.left, frame.bottom - frame.top);
        let long = match app(|a| a.set.long) { 0 => ah as f32 * 0.8, l => l as f32 * ui::scale(hwnd) };
        let (w, h) = inside((pw, ph), long, (aw - fw, ah - fh));
        let mut now = RECT::default();
        let _ = GetWindowRect(hwnd, &mut now);
        let (w, h) = (w + fw, h + fh);
        // Around the same middle, but fully on the screen.
        let x = ((now.left + now.right - w) / 2).clamp(area.left, (area.right - w).max(area.left));
        let y = ((now.top + now.bottom - h) / 2).clamp(area.top, (area.bottom - h).max(area.top));
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// A size with the picture's shape whose longer side is `long`, but no larger than `most`.
fn inside((pw, ph): (i32, i32), long: f32, most: (i32, i32)) -> (i32, i32) {
    let s = (long / pw.max(ph) as f32).min(most.0 as f32 / pw as f32).min(most.1 as f32 / ph as f32);
    ((pw as f32 * s).round() as i32, (ph as f32 * s).round() as i32)
}

#[test]
fn window_takes_the_shape_of_the_picture() {
    assert_eq!(inside((1178, 2556), 1278.0, (2500, 1300)), (589, 1278));
    assert_eq!(inside((2556, 1178), 9000.0, (1278, 1300)), (1278, 589));
}

fn toggle_fullscreen(hwnd: HWND) {
    /// Where the window was before.
    static BEFORE: Mutex<Option<WINDOWPLACEMENT>> = Mutex::new(None);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let frame = WS_OVERLAPPEDWINDOW.0 as isize;
        let before = BEFORE.lock().unwrap().take();
        app(|a| a.fullscreen = before.is_none());
        let flags = SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOOWNERZORDER;
        if let Some(place) = before {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | frame);
            let _ = SetWindowPlacement(hwnd, &place);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
        } else {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut place);
            *BEFORE.lock().unwrap() = Some(place);
            let r = monitor(hwnd).rcMonitor;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !frame);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
        }
    }
    redraw();
}

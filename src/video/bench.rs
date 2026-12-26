//! Measures the way from a frame's arrival to the monitor, without a phone:
//! sh build.sh test --release bench -- --ignored --nocapture
//! Opens a window for a few seconds, on the monitor and at the size that a stream would have.

use super::*;
use std::sync::Mutex;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: (u32, u32) = (1184, 2560);
/// Pictures in the test stream, which is played again and again.
const COUNT: usize = 60;

/// A moving pattern with noise in it, encoded by Windows. Every picture is an access unit in Annex B.
fn stream() -> Vec<Vec<u8>> {
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let noise: Vec<u8> = (0..w * h).scan(1u32, |s, _| { *s = s.wrapping_mul(1664525).wrapping_add(1013904223); Some((*s >> 28) as u8) }).collect();
    unsafe {
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        mf::MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, (MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER).0 as u32, std::ptr::null(), &output, &mut list, &mut count).unwrap();
        assert!(count > 0, "Windows has no HEVC encoder here");
        let mft: IMFTransform = (*list).take().unwrap().ActivateObject().unwrap();
        let kind = |sub: &GUID| {
            let mt: IMFMediaType = mf::make(|out| mf::MFCreateMediaType(out)).unwrap();
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
            mt.SetGUID(&MF_MT_SUBTYPE, sub).unwrap();
            mt.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64).unwrap();
            mt.SetUINT64(&MF_MT_FRAME_RATE, 60 << 32 | 1).unwrap();
            mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1).unwrap();
            mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).unwrap();
            mt
        };
        let out = kind(&MFVideoFormat_HEVC);
        out.SetUINT32(&MF_MT_AVG_BITRATE, 20_000_000).unwrap();
        mft.SetOutputType(0, &out, 0).unwrap();
        mft.SetInputType(0, &kind(&MFVideoFormat_NV12), 0).unwrap();
        let room = mft.GetOutputStreamInfo(0).unwrap().cbSize.max(4 << 20);
        let sample = |bytes: usize| {
            let buf: IMFMediaBuffer = mf::make(|out| mf::MFCreateMemoryBuffer(bytes as u32, out)).unwrap();
            let s: IMFSample = mf::make(|out| mf::MFCreateSample(out)).unwrap();
            s.AddBuffer(&buf).unwrap();
            (s, buf)
        };
        let mut all = vec![];
        let drain = |all: &mut Vec<Vec<u8>>| loop {
            let (s, buf) = sample(room as usize);
            let mut o = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(s.clone())), ..Default::default() }];
            let mut status = 0;
            let r = mft.ProcessOutput(0, &mut o, &mut status);
            ManuallyDrop::drop(&mut o[0].pSample);
            if r.is_err() { return }
            let (mut p, mut len) = (std::ptr::null_mut(), 0);
            buf.Lock(&mut p, None, Some(&mut len)).unwrap();
            all.push(std::slice::from_raw_parts(p, len as usize).to_vec());
            buf.Unlock().unwrap();
        };
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).unwrap();
        for n in 0..COUNT {
            let bytes = w * h * 3 / 2;
            let (s, buf) = sample(bytes);
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).unwrap();
            let nv12 = std::slice::from_raw_parts_mut(p, bytes);
            for y in 0..h {
                for x in 0..w { nv12[y * w + x] = (((x + y + n * 12) / 5 % 160) as u8 + 40).wrapping_add(noise[y * w + x]) }
            }
            nv12[w * h..].fill(110);
            buf.Unlock().unwrap();
            buf.SetCurrentLength(bytes as u32).unwrap();
            s.SetSampleTime(n as i64 * FRAME_100NS).unwrap();
            s.SetSampleDuration(FRAME_100NS).unwrap();
            mft.ProcessInput(0, &s, 0).unwrap();
            drain(&mut all);
        }
        mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).unwrap();
        drain(&mut all);
        all
    }
}

struct Chain(IDXGISwapChain1);
unsafe impl Send for Chain {}
/// The swap chain and its pictures on their way to the monitor: number and arrival.
static UNDER_WAY: Mutex<(Option<Chain>, Vec<(u32, Instant)>)> = Mutex::new((None, vec![]));

pub fn presented(chain: &IDXGISwapChain1, at: Instant) {
    let mut u = UNDER_WAY.lock().unwrap();
    u.0.get_or_insert_with(|| Chain(chain.clone()));
    u.1.push((unsafe { chain.GetLastPresentCount() }.unwrap(), at));
}

/// Asks Windows all the time which picture the monitor shows. Gives, for each picture that it
/// showed, the time from its arrival (ms), and the monitor's refresh number.
/// shortcut: with tearing allowed the times are up to one refresh too short, as Windows
/// only tells the refresh that was already going on.
fn watch(until: &std::sync::atomic::AtomicBool) -> Vec<(f32, u32, i64)> {
    let mut all = vec![];
    let mut last = 0;
    while !until.load(Relaxed) {
        std::thread::sleep(Duration::from_micros(500));
        let mut u = UNDER_WAY.lock().unwrap();
        let mut s = DXGI_FRAME_STATISTICS::default();
        unsafe {
            let Some(c) = &u.0 else { continue };
            if c.0.GetFrameStatistics(&mut s).is_err() || s.PresentCount == last { continue }
            last = s.PresentCount;
            let (mut now, mut per_s) = (0, 0);
            QueryPerformanceCounter(&mut now).unwrap();
            QueryPerformanceFrequency(&mut per_s).unwrap();
            let on = Instant::now() - Duration::from_secs_f64((now - s.SyncQPCTime).max(0) as f64 / per_s as f64);
            if let Some(&(_, at)) = u.1.iter().find(|x| x.0 == last) {
                let ms = if on > at { (on - at).as_secs_f32() } else { -(at - on).as_secs_f32() } * 1000.0;
                all.push((ms, s.PresentRefreshCount, s.SyncQPCTime * 1_000_000 / per_s));
            }
            u.1.retain(|x| x.0 > last);
        }
    }
    all
}

#[test]
#[ignore]
fn bench() {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    unsafe { mf::MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).unwrap() };
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let t = Instant::now();
    let all = stream();
    println!("{} pictures, {} kB, in {:?}; keyframes {}", all.len(), all.iter().map(Vec::len).sum::<usize>() / 1000, t.elapsed(), all.iter().filter(|a| has_keyframe(a, true)).count());
    let set = |k: &str| std::env::var(k).is_ok();
    // The picture thread and the window, as in the app.
    let (send_hwnd, hwnd) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let full = std::env::var("BENCH_FULL").is_ok();
        let (style, r) = if full { (WS_POPUP, (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))) } else { (WS_POPUP, (100, 100, 509, 1104)) };
        let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOPMOST, windows::core::w!("STATIC"), None, style | WS_VISIBLE, r.0, r.1, r.2, r.3, None, None, None, None).unwrap();
        send_hwnd.send(h.0 as isize).unwrap();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
    });
    let raw = hwnd.recv().unwrap();
    app(|a| {
        a.fullscreen = set("BENCH_FULL");
        a.set.pick(Pick::Rush, set("BENCH_RUSH") as u8);
    });
    app(|a| (a.page, a.set.speed) = (Page::Busy("Connecting"), set("BENCH_LABEL")));
    let (tx, rx) = std::sync::mpsc::channel();
    let picture = std::thread::spawn(move || run(HWND(raw as _), rx, true));
    tx.send(Msg::Start { hevc: true }).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let end = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = std::thread::spawn({ let end = end.clone(); move || watch(&end) });
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) }; // stands for the phone
    // Other programs that use every processor core.
    if set("BENCH_BUSY") {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            let end = end.clone();
            std::thread::spawn(move || while !end.load(Relaxed) { std::hint::spin_loop() });
        }
    }
    let start = Instant::now();
    for n in 0..COUNT * 7 {
        // Not a multiple of the monitor's rate, like the phone.
        let due = start + Duration::from_nanos(16_683_000) * n as u32;
        while let Some(left) = due.checked_duration_since(Instant::now()) { if left.as_millis() > 2 { std::thread::sleep(left - Duration::from_millis(2)) } else { std::hint::spin_loop() } }
        tx.send(Msg::Frame(Frame { data: all[n % all.len()].clone(), at: Instant::now(), made: None })).unwrap();
    }
    std::thread::sleep(Duration::from_millis(100));
    tx.send(Msg::Quit).unwrap();
    picture.join().unwrap();
    end.store(true, Relaxed);
    let all = watcher.join().unwrap().split_off(60); // without the start
    let mut ms: Vec<f32> = all.iter().map(|x| x.0).collect();
    ms.sort_by(f32::total_cmp);
    let mut stay = std::collections::BTreeMap::new();
    for w in all.windows(2) { *stay.entry(w[1].1 - w[0].1).or_insert(0) += 1 }
    let mut each: Vec<f32> = all.windows(2).map(|w| (w[1].2 - w[0].2) as f32 / 1000.0).collect();
    each.sort_by(f32::total_cmp);
    println!("TIMES each picture stayed: p5 {:.1} ms, p25 {:.1}, median {:.1}, p75 {:.1}, p95 {:.1}", each[each.len() / 20], each[each.len() / 4], each[each.len() / 2], each[each.len() * 3 / 4], each[each.len() * 19 / 20]);
    println!("RESULT arrival to monitor: median {:.1} ms, p90 {:.1}, p99 {:.1}, max {:.1}; {} of {} seen; refreshes on screen {stay:?}",
        ms[ms.len() / 2], ms[ms.len() * 9 / 10], ms[ms.len() * 99 / 100], ms[ms.len() - 1], ms.len(), COUNT * 7 - 60);
}

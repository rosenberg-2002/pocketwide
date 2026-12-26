//! HEVC in, picture on screen. One thread decodes on the GPU, draws and presents each frame
//! the moment it arrives, so nothing ever queues between the cable and the monitor.
//! Decoder setup follows ZenLink's decoder.rs (GPL-3.0, Zenvy Zenshiro).

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::LazyLock;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[cfg(test)]
mod bench;

use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE, HMODULE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, PostMessageW};
use windows::core::{GUID, Error, HSTRING, Interface, Result, s};

use crate::settings::Pick;
use crate::mf;
use crate::phone::log;
use crate::ui::{Page, Painter, Way, app};

const FRAME_100NS: i64 = 166_667;

/// One access unit and when its last packet arrived.
pub struct Frame {
    pub data: Vec<u8>,
    pub at: Instant,
    /// When the phone made it, on a clock with 24,000 ticks a second.
    pub made: Option<u32>,
}

pub enum Msg {
    /// A new stream begins, HEVC or H.264.
    Start { hevc: bool },
    Frame(Frame),
    Stop,
    /// The connection broke: like `Stop`, but the last picture stays.
    Lost,
    Redraw,
    /// Save the current picture as a file.
    Shot,
    Quit,
}

/// Shared with the window and the network thread.
#[derive(Default)]
pub struct Control {
    /// Quarter turns clockwise that put the phone's current app upright.
    pub upright: AtomicU32,
    /// Extra quarter turns the person asked for.
    pub extra: AtomicU32,
    /// Size of the phone's display, 0 when unknown.
    pub display: (AtomicU32, AtomicU32),
    /// Set until a keyframe arrives.
    pub want_key: AtomicBool,
    pub locked: AtomicBool,
    /// A `Msg::Redraw` is on its way.
    pub dirty: AtomicBool,
    /// Upright size of the picture on screen and the turns it is shown with, for the mouse.
    pub view: std::sync::Mutex<((i32, i32), u32)>,
    /// Print measurements.
    pub stats: AtomicBool,
}

pub static CONTROL: LazyLock<Control> = LazyLock::new(Control::default);

impl Control {
    fn turns(&self) -> u32 {
        (self.upright.load(Relaxed) + self.extra.load(Relaxed)) % 4
    }
}

pub fn run(hwnd: HWND, msgs: Receiver<Msg>, stats: bool) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = mf::MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
    }
    CONTROL.stats.store(stats, Relaxed);
    let mut live = None;
    let (mut worked, mut tries) = (false, 0);
    loop {
        let start = Instant::now();
        let Err(e) = draw(hwnd, &msgs, &mut live) else { return };
        // The graphics device goes away when its driver updates or the PC switches GPUs.
        log(&format!("picture: {e}; starting it again"));
        if start.elapsed() > Duration::from_secs(10) { (worked, tries) = (true, 0) }
        tries += 1;
        // A driver update takes up to a minute. On a PC where it never worked, there is no use in waiting.
        if tries == if worked { 120 } else { 10 } {
            crate::fatal("Pocketwide can’t show a picture with this PC’s graphics card. Updating the graphics driver may help.");
        }
        std::thread::sleep(Duration::from_millis(500));
        // What came meanwhile is old, except for whether something streams.
        for m in msgs.try_iter() {
            match m {
                Msg::Quit => return,
                Msg::Start { hevc } => live = Some(hevc),
                Msg::Stop | Msg::Lost => live = None,
                _ => {}
            }
        }
        CONTROL.dirty.store(false, Relaxed);
    }
}

/// A picture this old is decoded, as the next one builds on it, but not shown.
const LATE: Duration = Duration::from_millis(100);
/// So far behind, the PC is too slow to catch up: go on from a new keyframe.
const TOO_LATE: Duration = Duration::from_secs(1);

/// Returns at `Msg::Quit`. `live` keeps the running stream's kind (HEVC?) across restarts.
fn draw(hwnd: HWND, msgs: &Receiver<Msg>, live: &mut Option<bool>) -> Result<()> {
    let ctl = &*CONTROL;
    let mut screen = Screen::new(hwnd)?;
    let mut decoder = None;
    if let Some(hevc) = *live {
        decoder = Some(Decoder::new(&screen.device, hevc)?);
        ctl.want_key.store(true, Relaxed);
    }
    let mut last: Option<Picture> = None;
    let mut log_ = Log::new();
    let mut have_key = false;
    // No picture of the current stream yet.
    let mut fresh = true;
    // Since when there is nothing to decode from.
    let mut stuck = Some(Instant::now());
    screen.show(None, 0)?;
    while let Ok(msg) = msgs.recv() {
        match msg {
            Msg::Quit => return Ok(()),
            Msg::Start { hevc } => {
                *live = Some(hevc);
                (have_key, fresh, stuck) = (false, true, Some(Instant::now()));
                log_ = Log::new(); // a break is not a slow minute
                decoder = Some(Decoder::new(&screen.device, hevc)?);
                ctl.want_key.store(true, Relaxed);
            }
            Msg::Stop => {
                *live = None;
                (decoder, last) = (None, None);
                app(|a| a.speed.clear());
            }
            Msg::Lost => {
                (*live, decoder) = (None, None);
                screen.show(last.as_ref(), ctl.turns())?;
            }
            Msg::Redraw => {
                // Cleared first: a change from here on asks for its own redraw.
                ctl.dirty.store(false, Relaxed);
                screen.show(last.as_ref(), ctl.turns())?;
            }
            Msg::Shot => {
                let said = match &last {
                    Some(p) => screen.save(p, ctl.turns()).inspect_err(|e| log(&format!("screenshot: {e}"))),
                    None => continue,
                };
                app(|a| {
                    let said = if said.is_ok() { format!("Screenshot saved in {}", a.set.shots_name()) } else { "The screenshot could not be saved".into() };
                    a.say(&said);
                });
                screen.show(last.as_ref(), ctl.turns())?;
            }
            Msg::Frame(frame) => {
                let (Some(d), Some(hevc)) = (&mut decoder, *live) else { continue };
                let air = app(|a| a.way == Way::Air);
                if have_key && !air && frame.at.elapsed() > TOO_LATE {
                    log("too slow for this picture; asking for a new keyframe");
                    app(|a| if a.set.sharp { a.say("This PC can’t keep up. Try the Lighter picture quality.") });
                    have_key = false;
                    ctl.want_key.store(true, Relaxed);
                }
                if !have_key {
                    if !has_keyframe(&frame.data, hevc) {
                        // AirPlay can't be asked for a keyframe; it only sends one at the start.
                        if air && stuck.is_some_and(|s| s.elapsed() > Duration::from_secs(3)) {
                            stuck = None;
                            app(|a| a.say("The picture stopped. Stop Screen Mirroring on your iPhone and start it again."));
                            crate::redraw();
                        }
                        continue;
                    }
                    have_key = true;
                    d.p3 = is_p3(&frame.data);
                    ctl.want_key.store(false, Relaxed);
                }
                match d.decode(&frame.data) {
                    Ok(Some(p)) => {
                        let decoded = Instant::now();
                        if last.is_none() || fresh {
                            fresh = false;
                            app(|a| {
                                a.lost = false;
                                if matches!(a.page, Page::Busy(_) | Page::Help(_)) {
                                    a.page = Page::Live;
                                    a.moved = Instant::now(); // show the controls once
                                }
                            });
                        }
                        if frame.at.elapsed() < LATE {
                            screen.show(Some(&p), ctl.turns())?;
                            log_.shown(&frame, decoded, &p);
                            #[cfg(test)]
                            bench::presented(&screen.chain, frame.at);
                        } else {
                            crate::redraw(); // comes after everything that waits now
                        }
                        last = Some(p);
                    }
                    Ok(None) => log_.empty += 1,
                    Err(e) => {
                        log(&format!("decoder: {e}; asking for a new keyframe"));
                        decoder = Some(Decoder::new(&screen.device, hevc)?);
                        (have_key, stuck) = (false, Some(Instant::now()));
                        ctl.want_key.store(true, Relaxed);
                    }
                }
                log_.every_second();
            }
        }
    }
    Ok(())
}

/// Does this Annex B access unit hold a slice to start from? HEVC: NAL types 16 to 23, H.264: 5.
pub fn has_keyframe(au: &[u8], hevc: bool) -> bool {
    let key = |b: u8| if hevc { (16..=23).contains(&((b >> 1) & 0x3f)) } else { b & 0x1f == 5 };
    au.windows(4).any(|w| w[..3] == [0, 0, 1] && key(w[3]))
}

#[test]
fn finds_keyframes() {
    assert!(has_keyframe(&[0, 0, 0, 1, 0x46, 1, 0x50, 0, 0, 0, 1, 19 << 1, 1], true));
    assert!(!has_keyframe(&[0, 0, 0, 1, 0x46, 1, 0x50, 0, 0, 0, 1, 1 << 1, 1], true));
    assert!(has_keyframe(&[0, 0, 0, 1, 0x65, 1], false) && !has_keyframe(&[0, 0, 0, 1, 0x41, 1], false));
}

/// A decoded picture, still in the decoder's own GPU texture (no copy).
struct Picture {
    tex: ID3D11Texture2D,
    slice: u32,
    /// The visible part; decoders pad to whole blocks.
    crop: RECT,
    full_range: bool,
    p3: bool,
    /// Keeps the decoder from reusing the texture.
    _sample: IMFSample,
}

impl Picture {
    /// Size after turning.
    fn upright(&self, turns: u32) -> (i32, i32) {
        let (w, h) = (self.crop.right - self.crop.left, self.crop.bottom - self.crop.top);
        if turns % 2 == 1 { (h, w) } else { (w, h) }
    }
}

struct Decoder {
    mft: IMFTransform,
    _manager: IMFDXGIDeviceManager,
    crop: RECT,
    /// Black is 0 instead of 16. The phone differs by quality.
    full_range: bool,
    /// Colors are Display P3, not sRGB. The decoder does not tell, so the caller sets it.
    p3: bool,
    time: i64,
}

fn codec(hevc: bool) -> GUID {
    if hevc { MFVideoFormat_HEVC } else { MFVideoFormat_H264 }
}

/// All decoders that Windows has for this kind.
fn decoders(hevc: bool) -> Result<Vec<IMFActivate>> {
    unsafe {
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: codec(hevc) };
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER;
        mf::MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, flags.0 as u32, &input, std::ptr::null(), &mut list, &mut count)?;
        if list.is_null() {
            return Ok(vec![]);
        }
        let all = std::slice::from_raw_parts_mut(list, count as usize).iter_mut().filter_map(Option::take).collect();
        CoTaskMemFree(Some(list as _));
        Ok(all)
    }
}

/// False on PCs without Microsoft's HEVC Video Extensions.
pub fn has_decoder() -> bool {
    decoders(true).is_ok_and(|d| !d.is_empty())
}

impl Decoder {
    fn new(device: &ID3D11Device, hevc: bool) -> Result<Self> {
        unsafe {
            let mut token = 0;
            let manager: IMFDXGIDeviceManager = mf::make(|out| mf::MFCreateDXGIDeviceManager(&mut token, out))?;
            manager.ResetDevice(device, token)?;

            let mft = decoders(hevc)?
                .iter()
                .find_map(|a| a.ActivateObject::<IMFTransform>().ok())
                .ok_or_else(|| Error::new(E_FAIL, "no video decoder"))?;
            let attrs = mft.GetAttributes()?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;

            let mt: IMFMediaType = mf::make(|out| mf::MFCreateMediaType(out))?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &codec(hevc))?;
            // Any size works here; the real one arrives with the first frame.
            mt.SetUINT64(&MF_MT_FRAME_SIZE, (1920 << 32) | 1080)?;
            mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mft.SetInputType(0, &mt, 0)?;
            let mut me = Self { mft, _manager: manager, crop: RECT::default(), full_range: false, p3: false, time: 0 };
            let _ = me.pick_output(); // may only be known after the first frame
            me.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            me.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(me)
        }
    }

    fn pick_output(&mut self) -> Result<()> {
        unsafe {
            for i in 0.. {
                let mt = self.mft.GetOutputAvailableType(0, i)?;
                if mt.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                self.mft.SetOutputType(0, &mt, 0)?;
                let size = mt.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let mut area = MFVideoArea::default();
                let bytes = std::slice::from_raw_parts_mut(
                    (&raw mut area).cast::<u8>(),
                    size_of::<MFVideoArea>(),
                );
                let _ = mt.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None);
                self.crop = if area.Area.cx > 0 {
                    let (x, y) = (area.OffsetX.value as i32, area.OffsetY.value as i32);
                    RECT { left: x, top: y, right: x + area.Area.cx, bottom: y + area.Area.cy }
                } else {
                    RECT { left: 0, top: 0, right: (size >> 32) as i32, bottom: size as u32 as i32 }
                };
                // The lighter stream does not say that its last rows and columns are only padding.
                let (w, h) = (CONTROL.display.0.load(Relaxed) as i32, CONTROL.display.1.load(Relaxed) as i32);
                if w > 0 && h > 0 {
                    self.crop.right = self.crop.right.min(w & !1);
                    self.crop.bottom = self.crop.bottom.min(h & !1);
                }
                self.full_range = mt.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).is_ok_and(|r| r == MFNominalRange_0_255.0 as u32);
                break;
            }
            Ok(())
        }
    }

    /// Feeds one access unit; returns the newest picture that came out.
    fn decode(&mut self, data: &[u8]) -> Result<Option<Picture>> {
        unsafe {
            let buf: IMFMediaBuffer = mf::make(|out| mf::MFCreateMemoryBuffer(data.len() as u32, out))?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let sample: IMFSample = mf::make(|out| mf::MFCreateSample(out))?;
            sample.AddBuffer(&buf)?;
            self.time += FRAME_100NS;
            sample.SetSampleTime(self.time)?;
            sample.SetSampleDuration(FRAME_100NS)?;
            let mut newest = None;
            if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
                if e.code() != MF_E_NOTACCEPTING {
                    return Err(e);
                }
                newest = self.output()?;
                self.mft.ProcessInput(0, &sample, 0)?;
            }
            Ok(self.output()?.or(newest))
        }
    }

    fn output(&mut self) -> Result<Option<Picture>> {
        let mut newest = None;
        loop {
            let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
            let mut status = 0;
            let r = unsafe { self.mft.ProcessOutput(0, &mut out, &mut status) };
            let [out] = out;
            let sample = ManuallyDrop::into_inner(out.pSample);
            drop(ManuallyDrop::into_inner(out.pEvents));
            match r {
                Ok(()) => {
                    let Some(sample) = sample else { continue };
                    unsafe {
                        let buf: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
                        let mut raw = std::ptr::null_mut();
                        buf.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                        newest = Some(Picture {
                            tex: ID3D11Texture2D::from_raw(raw),
                            slice: buf.GetSubresourceIndex()?,
                            crop: self.crop,
                            full_range: self.full_range,
                            p3: self.p3,
                            _sample: sample,
                        });
                    }
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(newest),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.pick_output()?,
                Err(e) => return Err(e),
            }
        }
    }
}

struct Screen {
    hwnd: HWND,
    device: ID3D11Device,
    video: ID3D11VideoDevice,
    ctx: ID3D11VideoContext,
    chain: IDXGISwapChain1,
    /// Windows can show a picture in the middle of a refresh.
    can_tear: bool,
    /// Window size of the last drawn frame.
    drawn: (u32, u32),
    /// Upright size of the last picture.
    shape: (i32, i32),
    painter: Painter,
    colors: Colors,
    /// The picture at this window size, before its colors are changed.
    wide: Option<((u32, u32), ID3D11Texture2D)>,
    /// Scaler for (input w, h, output w, h).
    scaler: Option<((u32, u32, u32, u32), ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)>,
}

fn tearing(can: bool) -> DXGI_SWAP_CHAIN_FLAG { if can { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) } }

impl Screen {
    fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let (mut device, mut ctx) = (None, None);
            // Default adapter: the one that drives the main monitor, so frames never cross GPUs.
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
            let (device, ctx) = (device.unwrap(), ctx.unwrap());
            let _ = ctx.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true);
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            let name = adapter.GetDesc()?.Description;
            log(&format!("GPU: {}", String::from_utf16_lossy(&name).trim_end_matches('\0')));
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let mut can_tear = windows::core::BOOL(0);
            if let Ok(f) = factory.cast::<IDXGIFactory5>() {
                let _ = f.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&raw mut can_tear).cast(), 4);
            }
            let can_tear = can_tear.as_bool();
            let (w, h) = client_size(hwnd);
            let chain = factory.CreateSwapChainForHwnd(
                &device,
                hwnd,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 3,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    Flags: tearing(can_tear).0 as u32,
                    ..Default::default()
                },
                None,
                None,
            )?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            Ok(Self {
                hwnd,
                video: device.cast()?,
                ctx: ctx.cast()?,
                painter: Painter::new(&device)?,
                colors: Colors::new(&device)?,
                device,
                chain,
                can_tear,
                drawn: (w, h),
                shape: (0, 0),
                wide: None,
                scaler: None,
            })
        }
    }

    /// Draws the picture, if there is one, and the app's controls over it.
    fn show(&mut self, p: Option<&Picture>, turns: u32) -> Result<()> {
        unsafe {
            let (w, h) = client_size(self.hwnd);
            if (w, h) != self.drawn {
                self.chain.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, tearing(self.can_tear))?;
                self.drawn = (w, h);
            }
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            // An AirPlay phone already sends while it waits in the list. Not drawn, but decoded, as
            // its only sure keyframe is the first picture.
            let live = app(|a| a.page == Page::Live);
            if !live { self.shape = (0, 0) }
            if let Some(p) = p.filter(|_| live) {
                let shape = p.upright(turns);
                *CONTROL.view.lock().unwrap() = (shape, turns);
                if std::mem::replace(&mut self.shape, shape) != shape {
                    let _ = PostMessageW(Some(self.hwnd), crate::WM_FIT, WPARAM(shape.0 as _), LPARAM(shape.1 as _));
                }
                self.draw(p, turns, &back, (w, h))?;
            }
            self.painter.paint(&back.cast()?, self.hwnd, w, h)?;
            drop(back); // ResizeBuffers fails while anything holds the buffer
            // Interval 0 on a flip chain: shown at the next refresh, a newer frame replaces a
            // waiting one, no tearing and no queue. In fullscreen the person can choose not to wait for the refresh.
            let now = self.can_tear && app(|a| a.fullscreen && a.set.on(Pick::Rush));
            self.chain.Present(0, if now { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) }).ok()?;
            if app(|a| a.moving()) {
                std::thread::sleep(Duration::from_millis(7));
                crate::redraw();
            }
            Ok(())
        }
    }

    /// `blit` with the colors put right.
    fn draw(&mut self, p: &Picture, turns: u32, to: &ID3D11Texture2D, size: (u32, u32)) -> Result<()> {
        if !p.p3 {
            return self.blit(p, turns, to, size);
        }
        if self.wide.as_ref().is_none_or(|w| w.0 != size) {
            let mut tex = None;
            unsafe {
                self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                    ..Default::default()
                }, None, Some(&mut tex))?;
            }
            self.wide = Some((size, tex.unwrap()));
        }
        let wide = self.wide.as_ref().unwrap().1.clone();
        self.blit(p, turns, &wide, size)?;
        self.colors.p3_to_srgb(&self.device, &wide, to, size)
    }

    /// Scales and turns the picture into `to`, with black around it.
    fn blit(&mut self, p: &Picture, turns: u32, to: &ID3D11Texture2D, (w, h): (u32, u32)) -> Result<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            p.tex.GetDesc(&mut desc);
            let key = (desc.Width, desc.Height, w, h);
            if self.scaler.as_ref().is_none_or(|s| s.0 != key) {
                self.scaler = Some(self.make_scaler(key)?);
            }
            let (_, enumr, vp) = self.scaler.as_ref().unwrap();

            // BT.709, full or studio range.
            let space = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: if p.full_range { 0x24 } else { 0x14 } };
            self.ctx.VideoProcessorSetStreamColorSpace(vp, 0, &space);
            let dest = fit(w as i32, h as i32, p.upright(turns));
            self.ctx.VideoProcessorSetStreamSourceRect(vp, 0, true, Some(&p.crop));
            self.ctx.VideoProcessorSetStreamDestRect(vp, 0, true, Some(&dest));
            self.ctx.VideoProcessorSetStreamRotation(
                vp, 0, turns != 0, D3D11_VIDEO_PROCESSOR_ROTATION(turns as i32),
            );

            let mut input = None;
            self.video.CreateVideoProcessorInputView(
                &p.tex,
                enumr,
                &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: p.slice },
                    },
                },
                Some(&mut input),
            )?;
            let mut output = None;
            self.video.CreateVideoProcessorOutputView(
                to,
                enumr,
                &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut output),
            )?;
            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            }];
            let r = self.ctx.VideoProcessorBlt(vp, output.as_ref().unwrap(), 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            r
        }
    }

    /// Saves the picture at the phone's own resolution, without the controls.
    fn save(&mut self, p: &Picture, turns: u32) -> Result<()> {
        unsafe {
            let (w, h) = p.upright(turns);
            let (w, h) = (w as u32, h as u32);
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let (mut drawn, mut read) = (None, None);
            self.device.CreateTexture2D(&desc, None, Some(&mut drawn))?;
            (desc.BindFlags, desc.Usage, desc.CPUAccessFlags) = (0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32);
            self.device.CreateTexture2D(&desc, None, Some(&mut read))?;
            let (drawn, read) = (drawn.unwrap(), read.unwrap());
            self.draw(p, turns, &drawn, (w, h))?;
            let ctx = self.device.GetImmediateContext()?;
            ctx.CopyResource(&read, &drawn);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut bgr = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), w as usize * 4);
                bgr.extend(row.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
            }
            ctx.Unmap(&read, 0);
            write_png(w, h, &bgr)
        }
    }

    fn make_scaler(
        &self,
        key: (u32, u32, u32, u32),
    ) -> Result<((u32, u32, u32, u32), ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)> {
        unsafe {
            let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
            let enumr = self.video.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: key.0,
                InputHeight: key.1,
                OutputFrameRate: rate,
                OutputWidth: key.2,
                OutputHeight: key.3,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            })?;
            let vp = self.video.CreateVideoProcessor(&enumr, 0)?;
            self.ctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // No driver "enhancements": they cost time and change the picture.
            self.ctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            let rgb = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 }; // full range
            self.ctx.VideoProcessorSetOutputColorSpace(&vp, &rgb);
            Ok((key, enumr, vp))
        }
    }
}

fn write_png(w: u32, h: u32, bgr: &[u8]) -> Result<()> {
    unsafe {
        let dir = app(|a| a.set.shots());
        std::fs::create_dir_all(&dir)?;
        let t = GetLocalTime();
        let name = format!(
            "{}-{:02}-{:02} {:02}.{:02}.{:02}.{:03}.png",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds,
        );
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let file = wic.CreateStream()?;
        file.InitializeFromFilename(&HSTRING::from(dir.join(name).as_path()), GENERIC_WRITE.0)?;
        let png = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        png.Initialize(&file, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        png.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
        frame.WritePixels(h, w * 3, bgr)?;
        frame.Commit()?;
        png.Commit()
    }
}

/// Turns Display P3 colors, which the iPhone sends, into sRGB, which Windows expects.
/// Takes 1.2 ms a frame at 2560x1440 on a Ryzen 5 5600H's graphics; Direct2D's own effect took 1.5.
struct Colors {
    corners: ID3D11VertexShader,
    pixels: ID3D11PixelShader,
}

const SHADER: &str = "
Texture2D<float4> picture : register(t0);
float4 corners(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1); // one triangle over everything
}
float4 pixels(float4 at : SV_Position) : SV_Target {
    float3 c = picture.Load(int3(at.xy, 0)).rgb;
    c = c <= 0.04045 ? c / 12.92 : pow(abs(c + 0.055) / 1.055, 2.4);
    c = saturate(float3(
        dot(c, float3(1.2249, -0.2249, 0)),
        dot(c, float3(-0.0420, 1.0420, 0)),
        dot(c, float3(-0.0196, -0.0786, 1.0982))));
    return float4(c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055, 1);
}";

impl Colors {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let compile = |name, target| unsafe {
            let mut code = None;
            D3DCompile(SHADER.as_ptr().cast(), SHADER.len(), None, None, None, name, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, None)?;
            let code: ID3DBlob = code.unwrap();
            Ok::<_, windows::core::Error>(std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec())
        };
        let (mut corners, mut pixels) = (None, None);
        unsafe {
            device.CreateVertexShader(&compile(s!("corners"), s!("vs_4_0"))?, None, Some(&mut corners))?;
            device.CreatePixelShader(&compile(s!("pixels"), s!("ps_4_0"))?, None, Some(&mut pixels))?;
        }
        Ok(Self { corners: corners.unwrap(), pixels: pixels.unwrap() })
    }

    /// Both textures are `size` large.
    fn p3_to_srgb(&self, device: &ID3D11Device, from: &ID3D11Texture2D, to: &ID3D11Texture2D, size: (u32, u32)) -> Result<()> {
        unsafe {
            let ctx = device.GetImmediateContext()?;
            let (mut input, mut output) = (None, None);
            device.CreateShaderResourceView(from, None, Some(&mut input))?;
            device.CreateRenderTargetView(to, None, Some(&mut output))?;
            ctx.OMSetRenderTargets(Some(&[output]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.corners, None);
            ctx.PSSetShader(&self.pixels, None);
            ctx.PSSetShaderResources(0, Some(&[input]));
            ctx.Draw(3, 0);
            // Let go of both, as the video processor writes to one and the window owns the other.
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
            Ok(())
        }
    }
}

/// Whether the stream's header names Display P3 (primaries 12, sRGB curve 13, BT.709 matrix 1).
/// shortcut: looks for these 24 bits anywhere near the start instead of reading the whole header;
/// parse the SPS if a stream is ever mistaken.
fn is_p3(data: &[u8]) -> bool {
    let mut last = 0u32;
    data.iter().take(200).any(|&b| (0..8).rev().any(|i| {
        last = last << 1 | (b >> i & 1) as u32;
        last & 0xff_ffff == 0x0c_0d01
    }))
}

#[test]
fn knows_the_colors_of_both_qualities() {
    // Ends of the headers an iPhone 15 sends.
    assert!(is_p3(&[0xf5, 0x55, 0x52, 0x9a, 0x86, 0x06, 0x80, 0x80, 0x40]));
    assert!(!is_p3(&[0xf5, 0x55, 0x52, 0x9b, 0x81, 0x01, 0x01, 0x00, 0x40]));
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    (r.right.max(1) as u32, r.bottom.max(1) as u32)
}

/// The largest centered rectangle in a `w` x `h` window with the picture's shape.
pub fn fit(w: i32, h: i32, (pw, ph): (i32, i32)) -> RECT {
    let s = (w as f64 / pw as f64).min(h as f64 / ph as f64);
    let (dw, dh) = ((pw as f64 * s).round() as i32, (ph as f64 * s).round() as i32);
    let (x, y) = ((w - dw) / 2, (h - dh) / 2);
    RECT { left: x, top: y, right: x + dw, bottom: y + dh }
}

#[test]
fn picture_keeps_its_shape() {
    assert_eq!(fit(2560, 1440, (2556, 1179)), RECT { left: 0, top: 129, right: 2560, bottom: 1310 });
    assert_eq!(fit(1000, 1000, (500, 1000)), RECT { left: 250, top: 0, right: 750, bottom: 1000 });
}

/// Measured numbers, for "Show frame rate" and `--stats`.
struct Log {
    since: Instant,
    last: Option<Instant>,
    decode: Vec<f32>,
    total: Vec<f32>,
    gaps: Vec<f32>,
    /// The same gaps by the phone's clock: longer when it sends fewer pictures.
    made: Vec<f32>,
    last_made: Option<u32>,
    /// How much later than this second's fastest picture each one came, and that picture.
    late: Vec<f32>,
    fastest: Option<(Instant, u32)>,
    bytes: usize,
    size: (i32, i32),
    /// Access units that gave no picture right away.
    empty: u32,
    minute: Minute,
}

/// For the log file: shows when a long stream slows down, and whether the phone did it.
struct Minute {
    since: Instant,
    pictures: usize,
    /// Between two pictures, by the phone's clock.
    made: Vec<f32>,
}

impl Minute {
    fn new() -> Self {
        Self { since: Instant::now(), pictures: 0, made: vec![] }
    }

    /// `secs`: how long it has run.
    fn line(&mut self, secs: f32) -> Option<String> {
        if secs < 60.0 { return None }
        self.made.sort_by(f32::total_cmp);
        let phone = self.made.get(self.made.len() / 2).map(|m| format!(", sent {m:.0} ms apart by the phone")).unwrap_or_default();
        Some(format!("{:.0} fps in the last minute{phone}", self.pictures as f32 / secs))
    }
}

#[test]
fn a_slow_phone_shows_in_the_log() {
    let mut m = Minute { pictures: 1800, made: vec![33.3; 1799], ..Minute::new() };
    assert_eq!(m.line(59.0), None);
    assert_eq!(m.line(60.0).unwrap(), "30 fps in the last minute, sent 33 ms apart by the phone");
    assert_eq!(Minute { pictures: 3600, ..Minute::new() }.line(60.0).unwrap(), "60 fps in the last minute"); // AirPlay
}

impl Log {
    fn new() -> Self {
        Self { since: Instant::now(), last: None, decode: vec![], total: vec![], gaps: vec![], made: vec![], last_made: None, late: vec![], fastest: None, bytes: 0, size: (0, 0), empty: 0, minute: Minute::new() }
    }

    fn shown(&mut self, f: &Frame, decoded: Instant, p: &Picture) {
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        self.decode.push(ms(decoded - f.at));
        self.total.push(ms(f.at.elapsed()));
        if let Some(l) = self.last.replace(f.at) {
            self.gaps.push(ms(f.at - l));
        }
        if let (Some(b), Some(a)) = (f.made, std::mem::replace(&mut self.last_made, f.made)) {
            self.made.push(b.wrapping_sub(a) as f32 / 24.0);
            let (at, made) = *self.fastest.get_or_insert((f.at, b));
            let late = (f.at - at).as_secs_f64() * 1000.0 - b.wrapping_sub(made) as f64 / 24.0;
            if late < 0.0 { self.fastest = Some((f.at, b)) }
            self.late.push(late.max(0.0) as f32);
        }
        self.bytes += f.data.len();
        self.size = (p.crop.right - p.crop.left, p.crop.bottom - p.crop.top);
    }

    fn every_second(&mut self) {
        let secs = self.since.elapsed().as_secs_f32();
        if secs < 1.0 {
            return;
        }
        let pct = |v: &mut Vec<f32>, q: f32| {
            v.sort_by(f32::total_cmp);
            v.get(((v.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0)
        };
        app(|a| a.speed = format!(
            "{:.0} fps · {} × {} · {:.0} Mbit/s",
            self.total.len() as f32 / secs, self.size.0, self.size.1, self.bytes as f32 * 8e-6 / secs,
        ));
        if CONTROL.stats.load(Relaxed) { println!(
            "{}x{} {:.1} fps {:.1} Mbit/s | arrival to decoded {:.1} ms, to presented {:.1} ms (p99 {:.1}) | frame gap {:.1} ms (p90 {:.1}, max {:.1}) | made by the phone {:.1} ms apart (p90 {:.1}, max {:.1}), came {:.1} ms after the fastest (p90 {:.1}, max {:.1}) | late {}",
            self.size.0, self.size.1, self.total.len() as f32 / secs, self.bytes as f32 * 8e-6 / secs,
            pct(&mut self.decode, 0.5), pct(&mut self.total, 0.5), pct(&mut self.total, 0.99),
            pct(&mut self.gaps, 0.5), pct(&mut self.gaps, 0.9), pct(&mut self.gaps, 1.0),
            pct(&mut self.made, 0.5), pct(&mut self.made, 0.9), pct(&mut self.made, 1.0),
            pct(&mut self.late, 0.5), pct(&mut self.late, 0.9), pct(&mut self.late, 1.0), self.empty,
        ) }
        self.minute.pictures += self.total.len();
        self.minute.made.append(&mut self.made);
        if let Some(line) = self.minute.line(self.minute.since.elapsed().as_secs_f32()) {
            log(&line);
            self.minute = Minute::new();
        }
        let minute = std::mem::replace(&mut self.minute, Minute::new());
        *self = Self { last: self.last, last_made: self.last_made, minute, ..Self::new() };
    }
}

/// Needs a graphics card, like the app itself.
#[test]
fn p3_colors_become_srgb() {
    unsafe {
        let (mut device, mut ctx) = (None, None);
        D3D11CreateDevice(
            None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None,
            D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx),
        ).unwrap();
        let (device, ctx) = (device.unwrap(), ctx.unwrap());
        let colors = Colors::new(&device).unwrap();
        // Blue, green, red: gray stays, a P3 orange gets stronger, and P3 red is past sRGB's red.
        let from: [[u8; 4]; 3] = [[128, 128, 128, 255], [64, 53, 239, 255], [0, 0, 255, 255]];
        let to = [[128, 128, 128], [54, 3, 255], [0, 0, 255]];
        let make = |usage, bind: D3D11_BIND_FLAG, cpu: D3D11_CPU_ACCESS_FLAG, data: Option<&[[u8; 4]; 3]>| {
            let mut t = None;
            let data = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr().cast(), SysMemPitch: 12, SysMemSlicePitch: 0 });
            device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
                Width: 3, Height: 1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: usage, BindFlags: bind.0 as u32, CPUAccessFlags: cpu.0 as u32, MiscFlags: 0,
            }, data.as_ref().map(|d| d as _), Some(&mut t)).unwrap();
            t.unwrap()
        };
        let none = D3D11_CPU_ACCESS_FLAG(0);
        let a = make(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, none, Some(&from));
        let b = make(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, none, None);
        let read = make(D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ, None);
        colors.p3_to_srgb(&device, &a, &b, (3, 1)).unwrap();
        ctx.CopyResource(&read, &b);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
        let got = *map.pData.cast::<[[u8; 4]; 3]>();
        for (g, t) in got.iter().zip(to) {
            assert!(g.iter().zip(t).all(|(&g, t): (_, i32)| (g as i32 - t).abs() <= 2), "{got:?}");
        }
    }
}

/// Needs a graphics card, HEVC support and a recording that starts with a keyframe:
/// POCKETWIDE_HEVC=file sh build.sh test --release catches_up -- --ignored
#[test]
#[ignore]
fn catches_up_when_the_pc_is_too_slow() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let au = std::fs::read(std::env::var("POCKETWIDE_HEVC").unwrap()).unwrap();
    let hwnd = unsafe { CreateWindowExW(Default::default(), windows::core::w!("STATIC"), None, WS_POPUP, 0, 0, 400, 800, None, None, None, None) }.unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let raw = hwnd.0 as isize;
    let picture = std::thread::spawn(move || run(HWND(raw as _), rx, false));
    let send = |old: u64| {
        let at = Instant::now() - Duration::from_millis(old);
        tx.send(Msg::Frame(Frame { data: au.clone(), at, made: None })).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    };
    let asks = || CONTROL.want_key.load(Relaxed);
    let toast = || app(|a| a.toast_shown().map(str::to_owned));
    app(|a| a.page = Page::Busy("Connecting"));
    tx.send(Msg::Start { hevc: true }).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(asks());
    send(0);
    assert!(!asks() && app(|a| a.page == Page::Live));
    send(200); // late, but decoded
    assert!(!asks() && toast().is_none());
    tx.send(Msg::Frame(Frame { data: vec![0, 0, 0, 1, 1 << 1, 1], at: Instant::now() - Duration::from_secs(2), made: None })).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(asks() && toast().unwrap().contains("keep up"));
    send(0);
    assert!(!asks());
    tx.send(Msg::Quit).unwrap();
    picture.join().unwrap();
}

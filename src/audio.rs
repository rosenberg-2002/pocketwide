//! AAC-ELD from the phone to the PC's default sound output (WASAPI, event driven).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
use windows::core::{Owned, Result, w};

/// 0 to 100.
pub static VOLUME: AtomicU32 = AtomicU32::new(100);

/// AudioSpecificConfig of the phone's sound: AAC-ELD, 48 kHz stereo, 480-sample frames.
pub const CONFIG: [u8; 4] = [0xF8, 0xE6, 0x50, 0x00];
pub const RATE: i32 = 48_000;
/// Samples (both channels) in one packet: 10 ms.
const PACKET: usize = 960;
/// Packets queued before sound starts, and the most it may grow to.
const START: usize = 4;
const MOST: usize = 10;

#[repr(C)]
struct Aac([u8; 0]);

// native/aac.c
unsafe extern "C" {
    fn aac_open(config: *const u8, len: i32, rate: i32) -> *mut Aac;
    fn aac_decode(d: *mut Aac, data: *const u8, len: i32, out: *mut i16, room: i32) -> i32;
    fn aac_close(d: *mut Aac);
}

struct Decoder {
    aac: *mut Aac,
    pcm: Vec<i16>,
}

// One thread uses it at a time.
unsafe impl Send for Decoder {}

impl Decoder {
    fn new(config: [u8; 4], rate: i32) -> Option<Self> {
        let aac = unsafe { aac_open(config.as_ptr(), config.len() as i32, rate) };
        (!aac.is_null()).then(|| Self { aac, pcm: vec![0; 8192] })
    }

    /// Both channels, alternating. Empty for a damaged packet.
    fn decode(&mut self, packet: &[u8]) -> &[i16] {
        let n = unsafe {
            aac_decode(self.aac, packet.as_ptr(), packet.len() as i32, self.pcm.as_mut_ptr(), self.pcm.len() as i32)
        };
        &self.pcm[..n.max(0) as usize]
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { aac_close(self.aac) }
    }
}

/// Sound waiting for the output. It starts short to stay close to the picture, and grows by
/// one packet each time the cable delivers too late, so a gap does not keep coming back.
struct Queue {
    pcm: VecDeque<i16>,
    playing: bool,
    /// Samples to keep queued.
    target: usize,
    /// Position between two samples, 0 to 1.
    phase: f64,
    /// Blocks played so far.
    blocks: u32,
    /// Slow average of the queue length, to follow the phone's clock.
    level: f32,
    /// Times the sound was interrupted: ran empty, or was cut to catch up.
    gaps: u32,
}

impl Default for Queue {
    fn default() -> Self {
        Self { pcm: VecDeque::new(), playing: false, target: START * PACKET, phase: 0.0, blocks: 0, level: 0.0, gaps: 0 }
    }
}

impl Queue {
    fn push(&mut self, pcm: &[i16]) {
        self.pcm.extend(pcm);
        if self.pcm.len() > 3 * self.target {
            self.pcm.drain(..self.pcm.len() - self.target);
            self.gaps += 1;
        }
    }

    fn pull(&mut self, out: &mut [i16]) {
        out.fill(0);
        self.blocks = self.blocks.saturating_add(1);
        let starting = !self.playing;
        if starting {
            if self.pcm.len() < self.target {
                return;
            }
            self.pcm.drain(..self.pcm.len() - self.target);
            self.level = self.target as f32;
            self.playing = true;
        }
        self.level += (self.pcm.len() as f32 - self.level) * 0.005;
        // The phone's clock and the PC's differ slightly. Play up to 0.3 % faster or slower to
        // keep the queue near its target, instead of cutting a piece out now and then.
        let off = (self.level - self.target as f32) / PACKET as f32;
        let rate = if off.abs() < 1.0 { 1.0 } else { 1.0 + (off * 0.001).clamp(-0.003, 0.003) as f64 };
        let frames = out.len() / 2;
        // Smooth interpolation reads one sample before and two after each position.
        let ready = self.pcm.len() / 2;
        let need = (self.phase + frames as f64 * rate) as usize + 4;
        let empty = ready < need;
        let count = if empty { ready.saturating_sub(4).min(frames) } else { frames };
        for i in 0..count {
            let at = self.phase + i as f64 * rate;
            let (n, t) = (at as usize, at.fract() as f32);
            // Fade in and out, since a hard edge is heard as a click.
            let gain = match (starting, empty) {
                (_, true) => 1.0 - i as f32 / count as f32,
                (true, _) => i as f32 / count as f32,
                _ => 1.0,
            };
            for c in 0..2 {
                let s = |k: usize| self.pcm[((n + k).min(ready - 1)) * 2 + c] as f32;
                out[i * 2 + c] = (cubic(s(0), s(1), s(2), s(3), t) * gain).round() as i16;
            }
        }
        let end = self.phase + count as f64 * rate;
        self.phase = end.fract();
        self.pcm.drain(..(end as usize).min(ready) * 2);
        if empty {
            self.playing = false;
            self.gaps += 1;
            // The first two seconds are uneven while the picture starts; that says nothing.
            if self.blocks > 200 {
                self.target = (self.target + PACKET).min(MOST * PACKET);
            }
        }
    }
}

/// Catmull-Rom curve from `b` to `c`; exactly `b` at t = 0.
fn cubic(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

#[test]
fn speeding_up_adds_no_clicks() {
    let (mut q, mut out, mut heard) = (Queue::default(), [0; 1024], vec![]);
    let tone = |i: usize| (10_000.0 * (i as f64 * 0.1).sin()) as i16;
    let all: Vec<i16> = (0..400_000).flat_map(|i| [tone(i); 2]).collect();
    for block in all.chunks(1026) {
        q.push(block); // more than is played, so the queue must speed up
        q.pull(&mut out);
        if q.playing { heard.extend(out.iter().step_by(2).map(|&s| s as i32)) }
    }
    let bend = heard[1024..].windows(3).map(|w| (w[0] - 2 * w[1] + w[2]).abs()).max().unwrap();
    assert!(q.gaps == 0 && q.phase != 0.0 && bend < 110, "bend {bend}"); // the pure tone bends by 100
}

#[test]
fn queue_waits_then_plays_samples_unchanged() {
    let (mut q, mut out) = (Queue::default(), [9; PACKET]);
    for i in 0..START {
        q.pull(&mut out);
        assert_eq!(out, [0; PACKET]);
        q.push(&[100 + i as i16; PACKET]);
    }
    q.pull(&mut out); // fades in
    q.pull(&mut out);
    assert_eq!(out[..PACKET - 2], [101; PACKET - 2]); // plays one sample ahead
}

#[test]
fn queue_grows_after_a_gap_and_stays_bounded() {
    let (mut q, mut out) = (Queue { blocks: 1000, ..Default::default() }, [0; PACKET]);
    for _ in 0..50 {
        while !q.playing {
            q.push(&[5; PACKET]);
            q.pull(&mut out);
        }
        while q.playing {
            q.pull(&mut out);
        }
    }
    assert_eq!((q.gaps, q.target), (50, MOST * PACKET));
    for _ in 0..100 {
        q.push(&[5; PACKET]);
    }
    assert!(q.pcm.len() <= 3 * q.target);
}

#[test]
fn queue_follows_a_phone_clock_that_runs_fast_or_slow() {
    for ppm in [-300i64, 300] {
        let (mut q, mut out, mut owed) = (Queue::default(), [0; PACKET], 0i64);
        for _ in 0..START {
            q.push(&[5; PACKET]);
        }
        for _ in 0..60_000 {
            owed += (PACKET as i64 / 2) * (1_000_000 + ppm);
            let frames = owed / 1_000_000;
            owed -= frames * 1_000_000;
            q.push(&vec![5; frames as usize * 2]);
            q.pull(&mut out);
        }
        assert_eq!(q.gaps, 0, "{ppm} ppm over ten minutes");
    }
}

pub struct Audio {
    decoder: Decoder,
    /// Packets since the last `print`.
    packets: u32,
    since: Instant,
    queue: Arc<Mutex<Queue>>,
}

impl Audio {
    /// `config`: AudioSpecificConfig of AAC-ELD with 480-sample frames.
    pub fn start(config: [u8; 4], rate: i32) -> std::result::Result<Self, String> {
        let decoder = Decoder::new(config, rate).ok_or("the sound decoder did not start")?;
        let queue = Arc::new(Mutex::new(Queue::default()));
        let q = queue.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                // Real-time priority, so a busy PC cannot starve the sound.
                let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut 0);
            }
            // The other owner of the queue is the `Audio`: stop when it is gone.
            let mut said = String::new();
            while Arc::strong_count(&q) > 1 {
                // Ends when the output device changes (headset plugged in or out): use the new one.
                if let Err(e) = play(&q, rate as u32) {
                    let e = format!("sound output: {e}; trying again");
                    // A PC without speakers would fill the log.
                    if e != said { crate::phone::log(&e) }
                    said = e;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        Ok(Self { decoder, packets: 0, since: Instant::now(), queue })
    }

    pub fn packet(&mut self, aac: &[u8]) {
        self.queue.lock().unwrap().push(self.decoder.decode(aac));
        self.packets += 1;
    }

    /// Every five seconds, for `--stats`.
    pub fn print(&mut self) {
        if self.since.elapsed().as_secs() < 5 { return }
        let q = self.queue.lock().unwrap();
        println!("sound: {} packets/s, {} ms queued, {} gaps", self.packets / 5, q.pcm.len() / 96, q.gaps);
        (self.packets, self.since) = (0, Instant::now());
    }
}

fn play(queue: &Arc<Mutex<Queue>>, rate: u32) -> Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let default = || -> Result<String> {
            let id = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?;
            let text = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0 as _));
            Ok(text)
        };
        let ours = default()?;
        let client: IAudioClient =
            devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // Duration 0: the smallest buffer Windows' shared mode allows.
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &format, None)?;
        let event = Owned::new(CreateEventW(None, false, false, None)?);
        client.SetEventHandle(*event)?;
        let size = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        // Windows' own volume for this app, the same one as in its volume mixer.
        let volume: ISimpleAudioVolume = client.GetService()?;
        volume.SetMute(false, std::ptr::null())?;
        let (mut set, mut checked) = (u32::MAX, Instant::now());
        client.Start()?;
        while Arc::strong_count(queue) > 1 {
            let want = VOLUME.load(Relaxed);
            if set != want {
                set = want;
                // Squared, since ears hear loudness that way.
                volume.SetMasterVolume((want as f32 / 100.0).powi(2), std::ptr::null())?;
            }
            if checked.elapsed() > Duration::from_secs(1) {
                checked = Instant::now();
                if default()? != ours { return Ok(()) }
            }
            if WaitForSingleObject(*event, 500) != WAIT_OBJECT_0 {
                client.GetCurrentPadding()?; // reports a lost device
                continue;
            }
            let free = size - client.GetCurrentPadding()?;
            if free > 0 {
                let p = render.GetBuffer(free)?;
                let out = std::slice::from_raw_parts_mut(p.cast::<i16>(), free as usize * 2);
                queue.lock().unwrap().pull(out);
                render.ReleaseBuffer(free, 0)?;
            }
        }
        Ok(())
    }
}

/// ZenLink's test file, encoded the way the phone does it: 440 Hz left, 660 Hz right, each at 0.45
/// of full loudness, with a quieter sweep and some noise.
#[cfg(test)]
fn test_packets() -> Vec<&'static [u8]> {
    let data = include_bytes!("../native/tones.zlau");
    let n = data[4] as usize;
    assert_eq!(data[5..5 + n], CONFIG);
    let (mut rest, mut packets) = (&data[9 + n..], vec![]);
    while rest.len() > 2 {
        let len = u16::from_le_bytes([rest[0], rest[1]]) as usize;
        packets.push(&rest[2..2 + len]);
        rest = &rest[2 + len..];
    }
    packets
}

#[test]
fn decodes_sound_at_the_right_pitch_and_loudness() {
    let mut d = Decoder::new(CONFIG, RATE).unwrap();
    let mut pcm = vec![];
    for p in test_packets() {
        let out = d.decode(p);
        assert_eq!(out.len(), PACKET);
        pcm.extend(out.iter().map(|&s| s as f64 / 32768.0));
    }
    assert!(d.decode(&[]).is_empty() && d.decode(&[0xff; 40]).len() <= PACKET); // damaged packets
    let tone = |side: usize, hz: f64| {
        // A whole number of periods of both tones, after the decoder has settled.
        let part = pcm.chunks(2).skip(4800).take(48_000 / 2).enumerate();
        let (re, im) = part.fold((0.0, 0.0), |(re, im), (i, s)| {
            let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin_cos();
            (re + s[side] * cos, im + s[side] * sin)
        });
        re.hypot(im) * 2.0 / 24_000.0
    };
    assert!((tone(0, 440.0) - 0.45).abs() < 0.05 && tone(0, 660.0) < 0.1, "left {} {}", tone(0, 440.0), tone(0, 660.0));
    assert!((tone(1, 660.0) - 0.45).abs() < 0.05 && tone(1, 440.0) < 0.1, "right {} {}", tone(1, 660.0), tone(1, 440.0));
}

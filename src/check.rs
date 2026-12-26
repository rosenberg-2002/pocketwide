//! "Check my setup": what each way needs, and what this PC and the iPhone say about it.
//! Anything that cannot be found out stays "can't tell yet". It never counts as passed.

use std::time::Duration;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_NOSOCKET};
use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwPolicy2, NET_FW_PROFILE_TYPE2, NetFwPolicy2};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::core::{Interface, PWSTR, w};

use crate::phone::{self, Trouble};
use crate::scan::{note, why};
use crate::ui::{APPLE_APP, HEVC, Way, Way::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Wait,
    /// Can't tell yet.
    Unsure,
    Bad,
    /// Not right, but streaming works.
    Note,
    Ok,
}
use Mark::*;

/// A result and, when the table's own words don't fit, better ones.
pub type Found = (Mark, &'static str);

pub struct Check {
    pub name: &'static str,
    on: &'static [Way],
    /// About the iPhone, not the PC.
    pub phone: bool,
    /// Ways that work without it.
    spare: &'static [Way],
    say: &'static str,
    /// Button and what it opens. The iPhone's rows open a help page instead, see `how`.
    pub link: Option<(&'static str, &'static str)>,
}

const ALL: &[Way] = &[Cable, Wifi, Air];
const APPLE: &[Way] = &[Cable, Wifi];

const fn row(name: &'static str, on: &'static [Way], phone: bool, say: &'static str) -> Check {
    Check { name, on, phone, spare: &[], say, link: None }
}

pub const WINDOWS: usize = 0;
pub const GRAPHICS: usize = 1;
pub const VIDEO: usize = 2;
pub const DRIVER: usize = 3;
pub const SOUND: usize = 4;
pub const NETWORK: usize = 5;
pub const FIREWALL: usize = 6;
pub const PLUGGED: usize = 7;
pub const TRUST: usize = 8;
pub const IOS: usize = 9;
pub const DEVELOPER: usize = 10;
pub const FILES: usize = 11;
pub const SETUP: usize = 12;
pub const NEARBY: usize = 13;
pub const MIRRORING: usize = 14;
pub const COUNT: usize = 15;

/// Windows' own page with the list of allowed apps. Changing it is the person's to do.
const ALLOWED_APPS: &str = r"shell:::{4026492F-2F69-46B8-B9BF-5654FC07E423}\pageConfigureApps";

pub const CHECKS: [Check; COUNT] = [
    row("Windows version", ALL, false, "This Windows is too old. Run Windows Update."),
    row("Graphics card", ALL, false, "Update the graphics driver."),
    Check { spare: &[Air], link: Some(("Get it", HEVC)), ..row("Video add-on", ALL, false, "Missing. Costs US$0.99 or similar in the Microsoft Store.") },
    Check { link: Some(("Get it", APPLE_APP)), ..row("Apple’s cable driver", APPLE, false, "Get Apple’s free Apple Devices app and open it.") },
    Check { spare: ALL, ..row("Sound", ALL, false, "No speakers found, so no sound") },
    row("Network connection", &[Wifi, Air], false, "Connect this PC to your home network."),
    Check { link: Some(("Open settings", ALLOWED_APPS)), ..row("Windows Firewall", &[Air], false, "It blocks iPhones. Tick Pocketwide in the list of allowed apps.") },
    row("Plugged in", APPLE, true, "Connect the iPhone with its cable."),
    row("Unlocked and trusts this PC", APPLE, true, "Tap Trust on the iPhone."),
    row("iOS 27 or later", APPLE, true, "Update it in Settings, General, Software Update."),
    row("Developer Mode", APPLE, true, "It’s off. Turn it on in the iPhone’s settings."),
    Check { spare: APPLE, ..row("Apple’s developer files", APPLE, true, "Pocketwide adds them when you start") },
    Check { spare: &[Wifi], ..row("Wi-Fi set up", &[Wifi], true, "Set up when you press Start") },
    row("Found on this Wi-Fi", &[Wifi], true, "Not found. Unlock it and use the same Wi-Fi as this PC."),
    row("Screen Mirroring", &[Air], true, "Known once you start it on the iPhone"),
];

pub type Results = [Found; COUNT];
pub const NONE: Results = [(Wait, ""); COUNT];

/// What the list shows for one way: which check, its result and the words that go with it.
pub fn rows(way: Way, found: &Results) -> Vec<(usize, Mark, &'static str)> {
    CHECKS.iter().enumerate().filter(|(i, c)| {
        // The cable is only needed until Wi-Fi is set up.
        c.on.contains(&way) && !(way == Wifi && matches!(*i, DRIVER | PLUGGED) && found[SETUP].0 == Ok)
    }).map(|(i, c)| {
        let (mark, words) = found[i];
        let mark = if mark == Bad && c.spare.contains(&way) { Note } else { mark };
        let words = match mark {
            Note if i == VIDEO => "Missing, but AirPlay works without it",
            Bad | Note if words.is_empty() => c.say,
            Unsure if i == MIRRORING => c.say,
            Bad | Note | Unsure => words,
            _ => "",
        };
        (i, mark, words)
    }).collect()
}

/// The way as a whole, and how many things need fixing.
pub fn total(way: Way, found: &Results) -> (Mark, usize) {
    let rows = rows(way, found);
    let has = |m| rows.iter().filter(|r| r.1 == m).count();
    (if has(Wait) > 0 { Wait } else if has(Bad) > 0 { Bad } else if has(Unsure) > 0 { Unsure } else { Ok }, has(Bad))
}

/// The help page behind "Show how".
pub fn how(i: usize, words: &str) -> Option<Trouble> {
    Some(match i {
        TRUST if words == LOCKED => Trouble::Locked,
        TRUST => Trouble::Trust,
        DEVELOPER => Trouble::DeveloperMode,
        NEARBY => Trouble::NotOnWifi,
        _ => return None,
    })
}
pub const LOCKED: &str = "Unlock the iPhone.";

/// Runs all checks and tells `set` each result as it comes. About five seconds.
pub async fn run(set: impl Fn(usize, Found) + Send + Sync + Clone + 'static) {
    let pc = { let set = set.clone(); tokio::task::spawn_blocking(move || this_pc(&set)) };
    set(MIRRORING, (Unsure, ""));

    let mut names = Default::default();
    let plugged = tokio::time::timeout(Duration::from_secs(6), phone::plugged(&mut names)).await;
    let plugged = plugged.unwrap_or(Err(Trouble::NoAppleApp));
    set(DRIVER, (if plugged.is_err() { Bad } else { Ok }, ""));
    let id = plugged.ok().and_then(|p| p.into_iter().next()).map(|p| p.0);
    set(PLUGGED, (if id.is_some() { Ok } else { Unsure }, ""));

    let ready = phone::wifi_ids();
    let nearby = match &id {
        Some(id) if !ready.contains(id) => {
            set(SETUP, (Note, ""));
            set(NEARBY, (Note, "Known after the Wi-Fi setup"));
            None
        }
        _ if ready.is_empty() => {
            set(SETUP, (Unsure, "Needs the cable once"));
            set(NEARBY, (Unsure, ""));
            None
        }
        _ => {
            set(SETUP, (Ok, ""));
            let set = set.clone();
            Some(tokio::task::spawn_blocking(move || {
                let mut any = false;
                phone::on_wifi(Duration::from_secs(4), &Default::default(), |_| { any = true; true });
                set(NEARBY, (if any { Ok } else { Bad }, ""));
            }))
        }
    };
    // Whatever the iPhone leaves unanswered stays "can't tell".
    let answered = std::sync::Mutex::new([false; COUNT]);
    let told = |i: usize, f: Found| { answered.lock().unwrap()[i] = true; set(i, f) };
    if let Some(id) = &id {
        if tokio::time::timeout(Duration::from_secs(12), phone::inspect(id, &told)).await.is_err() {
            note(PLUGGED, "the iPhone did not answer the last question within 12 seconds");
        }
    }
    let answered = *answered.lock().unwrap();
    for i in [TRUST, IOS, DEVELOPER, FILES] {
        if !answered[i] { set(i, (Unsure, "")) }
    }
    if let Some(n) = nearby { let _ = n.await; }
    let _ = pc.await;
}

fn this_pc(set: &impl Fn(usize, Found)) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = crate::mf::MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
    }
    // 1809: the first with everything the app calls.
    set(WINDOWS, (match build() { None => Unsure, Some(b) if b < 17763 => Bad, _ => Ok }, ""));
    set(GRAPHICS, match hevc_in_hardware() {
        Some(true) => (Ok, ""),
        Some(false) => (Note, "It can’t decode this video by itself, so it may stutter"),
        None => (Bad, ""),
    });
    set(VIDEO, match crate::video::has_decoder() {
        true => (Ok, ""),
        false if crate::mf::missing() => (Bad, "Add Windows’ free Media Feature Pack first."),
        false => (Bad, ""),
    });
    let speakers = unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole))
    };
    if let Err(e) = &speakers { why(SOUND, "finding speakers")(e) }
    set(SOUND, (if speakers.is_ok() { Ok } else { Bad }, ""));
    // Sends nothing: only asks Windows which way to an address outside this PC it would take (one
    // that is kept free for examples).
    let route = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.connect("192.0.2.1:9")?; s.local_addr() });
    if let Err(e) = &route { why(NETWORK, "finding a way out")(e) }
    set(NETWORK, (if route.is_ok_and(|a| !a.ip().is_loopback() && !a.ip().is_unspecified()) { Ok } else { Bad }, ""));
    set(FIREWALL, firewall());
}

pub fn build() -> Option<u32> {
    windows::core::link!("ntdll.dll" "system" fn RtlGetVersion(v: *mut OSVERSIONINFOW) -> i32);
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    (unsafe { RtlGetVersion(&mut v) } == 0).then_some(v.dwBuildNumber)
}

/// None: no usable graphics card at all.
pub fn hevc_in_hardware() -> Option<bool> {
    unsafe {
        let mut device = None;
        D3D11CreateDevice(
            None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, None,
        ).map_err(why(GRAPHICS, "DirectX 11")).ok()?;
        let video: ID3D11VideoDevice = device?.cast().map_err(why(GRAPHICS, "video decoding")).ok()?;
        Some(video.CheckVideoDecoderFormat(&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12).is_ok_and(|b| b.as_bool()))
    }
}

/// Only Windows' own firewall; one from another company can't be seen.
fn firewall() -> Found {
    let state = || unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL).ok()?;
        let now = policy.CurrentProfileTypes().ok()?;
        let on = [1, 2, 4].into_iter().filter(|p| now & p != 0)
            .any(|p| policy.get_FirewallEnabled(NET_FW_PROFILE_TYPE2(p)).is_ok_and(|b| b.as_bool()));
        if !on { return Some(Some(true)) }
        let exe = std::env::current_exe().ok()?.to_string_lossy().to_lowercase();
        Some(allowed(&firewall_rules()?, &exe, now))
    };
    match state() {
        Some(Some(true)) => (Ok, ""),
        Some(Some(false)) => (Bad, ""),
        Some(None) => (Note, "Windows will ask. Choose Allow."),
        None => (Unsure, ""),
    }
}

fn firewall_rules() -> Option<Vec<String>> {
    unsafe {
        let mut key = HKEY::default();
        let path = w!(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules");
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, None, KEY_READ, &mut key).ok().ok()?;
        let (mut all, mut name, mut data) = (vec![], vec![0u16; 16384], vec![0u16; 32768]);
        for i in 0.. {
            let (mut n, mut size) = (name.len() as u32, data.len() as u32 * 2);
            let r = RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr().cast()), Some(&mut size));
            if r.is_err() { break }
            all.push(String::from_utf16_lossy(&data[..size as usize / 2]).trim_end_matches('\0').to_owned());
        }
        let _ = RegCloseKey(key);
        Some(all)
    }
}

/// Whether incoming connections reach `exe` (lower case) in the network profiles `now`.
/// None: no rule yet, so Windows asks. A rule that blocks wins, as in Windows.
fn allowed(rules: &[String], exe: &str, now: i32) -> Option<bool> {
    let mut answer = None;
    for rule in rules {
        let (mut app, mut inward, mut active, mut allow, mut profiles) = (false, false, false, false, 0);
        for (k, v) in rule.split('|').filter_map(|p| p.split_once('=')) {
            match k {
                "App" => app = v.to_lowercase() == exe,
                "Dir" => inward = v == "In",
                "Active" => active = v == "TRUE",
                "Action" => allow = v == "Allow",
                "Profile" => profiles |= match v { "Domain" => 1, "Private" => 2, "Public" => 4, _ => 0 },
                _ => {}
            }
        }
        if !(app && inward && active && (profiles == 0 || profiles & now != 0)) { continue }
        if !allow { return Some(false) }
        answer = Some(true);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_rules_are_read_like_windows_does() {
        let rule = |action: &str, profile: &str, app: &str| format!("v2.31|Action={action}|Active=TRUE|Dir=In|Protocol=6|{profile}App={app}|Name=x|");
        let (yes, no) = (rule("Allow", "Profile=Public|", r"C:\A\Pocketwide.exe"), rule("Block", "", r"C:\A\Pocketwide.exe"));
        let exe = r"c:\a\pocketwide.exe";
        assert_eq!(allowed(&[], exe, 4), None);
        assert_eq!(allowed(&[yes.clone()], exe, 4), Some(true));
        assert_eq!(allowed(&[yes.clone()], exe, 2), None, "allowed on other networks only");
        assert_eq!(allowed(&[yes, no], exe, 4), Some(false), "blocking wins");
        assert_eq!(allowed(&[rule("Allow", "", r"C:\B\Pocketwide.exe")], exe, 4), None, "a copy elsewhere");
    }

    #[test]
    fn unknown_never_counts_as_ready() {
        let mut all = [(Ok, ""); COUNT];
        assert_eq!(total(Cable, &all), (Ok, 0));
        all[MIRRORING] = (Unsure, "");
        assert_eq!((total(Air, &all).0, total(Cable, &all).0), (Unsure, Ok));
        all[VIDEO] = (Bad, "");
        assert_eq!((total(Cable, &all), total(Air, &all).0), ((Bad, 1), Unsure), "AirPlay works without the add-on");
        all[DEVELOPER] = (Wait, "");
        assert_eq!(total(Wifi, &all).0, Wait);
        assert!(!rows(Wifi, &all).iter().any(|r| r.0 == DRIVER), "Wi-Fi is set up, so no cable");
        all[SETUP] = (Unsure, "");
        assert!(rows(Wifi, &all).iter().any(|r| r.0 == DRIVER));
    }

    /// Prints what this PC says: `sh build.sh test this_pc -- --ignored --nocapture`.
    /// Runs the whole check against the iPhone that is plugged in.
    #[test]
    #[ignore]
    fn with_a_phone() {
        let t = std::time::Instant::now();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(run(move |i, f| println!("{:.1} {}: {f:?}", t.elapsed().as_secs_f32(), CHECKS[i].name)));
        println!("{:.1} done", t.elapsed().as_secs_f32());
    }

    #[test]
    #[ignore]
    fn this_pc_answers() {
        this_pc(&|i, f| println!("{}: {f:?}", CHECKS[i].name));
    }
}

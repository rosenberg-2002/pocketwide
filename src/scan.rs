//! "Save log file" on the results page: checks all three ways again, tries the parts that can fail
//! outside the app, and writes what came of it to one file. No names, ids or addresses in there.

use std::fmt::{Debug, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use idevice::usbmuxd::UsbmuxdConnection;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwPolicy2, NET_FW_PROFILE_TYPE2, NetFwPolicy2};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{HSTRING, PCWSTR, w};

use crate::check::{self, CHECKS, Found, Mark, NONE, Results};
use crate::phone::{self, log};
use crate::ui::{WAYS, app};

const FILE: &str = "Pocketwide-scan.txt";

/// What the checks ran into, for the file.
static NOTES: Mutex<Vec<String>> = Mutex::new(vec![]);

pub fn note(row: usize, what: &str) {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{}: {what}", CHECKS[row].name));
}

/// For `map_err`: keeps the error that the list only shows as "can't tell" or "missing".
pub fn why<E: Debug>(row: usize, step: &str) -> impl FnOnce(E) + '_ {
    move |e| note(row, &format!("{step} failed: {:.400}", format!("{e:?}")))
}

/// Runs everything and writes the file. Each part has its own time limit, so one that hangs costs
/// only its own answer. Returns the file.
pub async fn run(set: impl Fn(usize, Found) + Send + Sync + Clone + 'static) -> Result<PathBuf, String> {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let found = Arc::new(Mutex::new(NONE));
    let keep = { let found = found.clone(); move |i: usize, f| { found.lock().unwrap()[i] = f; set(i, f) } };
    if tokio::time::timeout(Duration::from_secs(60), check::run(keep)).await.is_err() {
        note(check::WINDOWS, "the checks did not finish within 60 seconds");
    }
    apple_service().await;
    for (row, part) in [(check::DRIVER, usb as fn()), (check::DRIVER, programs), (check::GRAPHICS, graphics), (check::NETWORK, networks), (check::FIREWALL, firewall)] {
        limit(row, part).await;
    }
    limit(check::NEARBY, || {
        let mut n = 0;
        crate::wifi::find(Duration::from_secs(4), |_| { n += 1; false });
        note(check::NEARBY, &format!("{n} iPhones or iPads answer on this network, whether set up here or not"));
    }).await;
    limit(check::FILES, downloads).await;
    receiver().await;
    let found = *found.lock().unwrap();
    let notes = NOTES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let text = clean(&report(&found, &notes), &secrets());
    save(&text)
}

async fn limit(row: usize, part: impl FnOnce() + Send + 'static) {
    match tokio::time::timeout(Duration::from_secs(20), tokio::task::spawn_blocking(part)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => note(row, &format!("this part of the scan broke: {e}")),
        Err(_) => note(row, "this part of the scan did not finish within 20 seconds"),
    }
}

/// Apple's phone service, which Cable and the Wi-Fi setup talk to.
async fn apple_service() {
    let ask = async {
        let mut mux = UsbmuxdConnection::default().await.map_err(|e| format!("does not answer: {e:?}"))?;
        let all = mux.get_devices().await.map_err(|e| format!("answers, but does not list iPhones: {e:?}"))?;
        let usb = all.iter().filter(|d| d.connection_type == idevice::usbmuxd::Connection::Usb).count();
        Ok::<_, String>(format!("answers; {usb} iPhones on the cable, {} over the network", all.len() - usb))
    };
    let said = tokio::time::timeout(Duration::from_secs(6), ask).await;
    note(check::DRIVER, &format!("Apple's phone service {}", said.unwrap_or(Err("did not answer within 6 seconds".into())).unwrap_or_else(|e| e)));
}

/// AirPlay for a moment: can the port be opened and this PC be announced?
async fn receiver() {
    let Ok(data_dir) = phone::data_dir() else { return };
    let config = crate::airplay::Config { name: app(|a| a.set.airplay_name().into()), hevc: crate::video::has_decoder(), data_dir };
    let start = crate::airplay::Server::start(config, Arc::new(crate::air::Air::default()));
    note(check::MIRRORING, &match tokio::time::timeout(Duration::from_secs(15), start).await {
        Ok(Ok(_)) => "the receiver starts and Windows announces it".into(),
        Ok(Err(e)) => format!("the receiver does not start: {e}"),
        Err(_) => "the receiver did not start within 15 seconds".into(),
    });
}

/// Every Apple device Windows sees on USB now, also one without a working driver.
fn usb() {
    unsafe {
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        let mut n = 0;
        let r = CM_Get_Device_ID_List_SizeW(&mut n, w!("USB"), flags);
        let mut ids = vec![0u16; n as usize];
        if r != CR_SUCCESS || CM_Get_Device_ID_ListW(w!("USB"), &mut ids, flags) != CR_SUCCESS {
            return note(check::DRIVER, &format!("Windows does not list its USB devices ({})", r.0));
        }
        let mut any = false;
        for id in String::from_utf16_lossy(&ids).split('\0').filter(|id| id.to_uppercase().contains("VID_05AC")) {
            any = true;
            let (mut node, mut status, mut problem) = (0, Default::default(), Default::default());
            let there = CM_Locate_DevNodeW(&mut node, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS
                && CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == CR_SUCCESS;
            let (mut name, mut size) = ([0u16; 128], 256);
            let _ = CM_Get_DevNode_Registry_PropertyW(node, CM_DRP_SERVICE, None, Some(name.as_mut_ptr().cast()), &mut size, 0);
            let driver = String::from_utf16_lossy(&name);
            let driver = driver.trim_end_matches('\0');
            // The last part of the id is the serial number.
            note(check::PLUGGED, &format!("USB device {}: driver \"{driver}\", {}", id.rsplit_once('\\').map_or("Apple", |x| x.0),
                if there { format!("Windows' problem code {} (0 is fine)", problem.0) } else { "status unknown".into() }));
        }
        if !any { note(check::PLUGGED, "Windows sees no Apple device on USB. Then the cable only charges, the port is blocked, or nothing is plugged in") }
    }
}

/// Which of Apple's programs run.
fn programs() {
    let mut on = vec![];
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return note(check::DRIVER, "Windows does not list the programs") };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut p);
        while more.is_ok() {
            let name = String::from_utf16_lossy(&p.szExeFile);
            let name = name.trim_end_matches('\0').to_owned();
            let low = name.to_lowercase();
            if ["applemobiledevice", "appledevices", "itunes", "mdnsresponder"].iter().any(|a| low.starts_with(a)) && !on.contains(&name) { on.push(name) }
            more = Process32NextW(list, &mut p);
        }
        let _ = CloseHandle(list);
    }
    note(check::DRIVER, &if on.is_empty() { "none of Apple's programs run".into() } else { format!("running: {}", on.join(", ")) });
    for (what, key, value) in [
        ("The Microsoft Store is turned off", w!(r"SOFTWARE\Policies\Microsoft\WindowsStore"), w!("RemoveWindowsStore")),
        ("Apps from the Microsoft Store are turned off", w!(r"SOFTWARE\Policies\Microsoft\WindowsStore"), w!("DisableStoreApps")),
    ] {
        if policy(key, value) == Some(1) { note(check::VIDEO, &format!("{what} by this PC's administrator")) }
    }
}

fn policy(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut size)) }.is_ok().then_some(v)
}

fn graphics() {
    unsafe {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() { Ok(f) => f, Err(e) => return why(check::GRAPHICS, "DXGI")(e) };
        let mut i = 0;
        while let Ok(card) = factory.EnumAdapters1(i) {
            if let Ok(d) = card.GetDesc1() { note(check::GRAPHICS, &format!("card {i}: {}", String::from_utf16_lossy(&d.Description).trim_end_matches('\0'))) }
            i += 1;
        }
    }
    let _ = check::hevc_in_hardware();
}

/// Kinds of networks, without their names.
fn networks() {
    unsafe {
        let mut size = 64 * 1024;
        let mut room = vec![0u64; size as usize / 8];
        let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let r = GetAdaptersAddresses(2, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(first), &mut size); // 2: IPv4
        if r != 0 { return note(check::NETWORK, &format!("Windows does not list the network cards ({r})")) }
        let mut at = first;
        while let Some(a) = at.as_ref() {
            at = a.Next;
            if a.OperStatus.0 != 1 || a.IfType == 24 { continue } // off, or the PC itself
            let kind = match a.IfType { 6 => "Ethernet", 71 => "Wi-Fi", 23 | 131 => "VPN", _ => "other" };
            note(check::NETWORK, &format!("{kind} is on ({}), {} address, {} way to the internet", a.Description.to_string().unwrap_or_default(),
                if a.FirstUnicastAddress.is_null() { "no" } else { "has an" }, if a.FirstGatewayAddress.is_null() { "no" } else { "has a" }));
        }
    }
}

fn firewall() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let policy: INetFwPolicy2 = match CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL) { Ok(p) => p, Err(e) => return why(check::FIREWALL, "asking Windows Firewall")(e) };
        let now = policy.CurrentProfileTypes().unwrap_or(0);
        for (p, name) in [(1, "company"), (2, "private"), (4, "public")] {
            if now & p == 0 { continue }
            let yes = |r: windows::core::Result<windows::Win32::Foundation::VARIANT_BOOL>| r.map_or("unknown", |b| if b.as_bool() { "yes" } else { "no" });
            note(check::FIREWALL, &format!("{name} network: on {}, blocks everything from outside {}",
                yes(policy.get_FirewallEnabled(NET_FW_PROFILE_TYPE2(p))), yes(policy.get_BlockAllInboundTraffic(NET_FW_PROFILE_TYPE2(p)))));
        }
        note(check::FIREWALL, match policy.LocalPolicyModifyState().map(|s| s.0) {
            Ok(0) => "changes made on this PC count",
            Ok(1) => "the administrator's rules win over changes made on this PC",
            Ok(_) => "everything from outside is blocked, whatever the list of allowed apps says",
            Err(_) => "whether changes on this PC count is unknown",
        });
        note(check::FIREWALL, "one from another company can't be seen from here");
    }
}

/// The first start loads Apple's files and asks Apple to sign them for the phone.
fn downloads() {
    const NO_CONSOLE: u32 = 0x0800_0000;
    for (what, url) in [("Apple's files (GitHub)", format!("{}/BuildManifest.plist", phone::DDI_URL)), ("Apple's signing server", "http://gs.apple.com/TSS/controller?action=2".into())] {
        let r = std::process::Command::new("curl.exe").creation_flags(NO_CONSOLE)
            .args(["-sSI", "--max-time", "8", "-o", "NUL", "-w", "%{http_code}", &url]).output();
        note(check::FILES, &match r {
            Err(e) => format!("curl does not start: {e}"),
            Ok(o) if o.status.success() => format!("{what} can be reached (answer {})", String::from_utf8_lossy(&o.stdout)),
            Ok(o) => format!("{what} can't be reached: {}", String::from_utf8_lossy(&o.stderr).trim()),
        });
    }
}

fn report(found: &Results, notes: &[String]) -> String {
    let now = unsafe { GetLocalTime() };
    let mut s = format!("Pocketwide {} scan, {}-{:02}-{:02} {:02}:{:02}\nWindows build {}\n",
        env!("CARGO_PKG_VERSION"), now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, check::build().unwrap_or(0));
    for way in WAYS {
        let (mark, bad) = check::total(way, found);
        let sum = match mark { Mark::Bad => format!("{bad} to fix"), Mark::Ok => "ready".into(), _ => "not everything could be checked".into() };
        let _ = write!(s, "\n== {}: {sum}\n", way.name());
        for (i, m, words) in check::rows(way, found) {
            let m = match m { Mark::Ok => "ok  ", Mark::Bad => "FAIL", Mark::Note => "note", Mark::Unsure | Mark::Wait => "?   " };
            let _ = writeln!(s, "{m} {}{}{words}", CHECKS[i].name, if words.is_empty() { "" } else { ": " });
        }
    }
    s += "\n== Details\n";
    for n in notes { let _ = writeln!(s, "{n}"); }
    for (title, file) in [("Log since Pocketwide was opened", "log.txt"), ("Log of the time before", "log-before.txt")] {
        let text = phone::data_dir().ok().and_then(|d| std::fs::read(d.join(file)).ok()).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().collect();
        let _ = write!(s, "\n== {title}\n{}\n", lines[lines.len().saturating_sub(300)..].join("\n"));
    }
    s
}

/// Names that may turn up in an error or in the log.
fn secrets() -> Vec<String> {
    let mut all: Vec<String> = ["USERNAME", "COMPUTERNAME", "USERDOMAIN", "USERDNSDOMAIN"].iter().filter_map(|v| std::env::var(v).ok()).collect();
    all.push(app(|a| a.set.airplay_name().to_owned()));
    let files = phone::data_dir().ok().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    all.extend(files.filter(|f| f.path().extension().is_some_and(|e| e == "name")).filter_map(|f| std::fs::read_to_string(f.path()).ok()));
    all.extend(phone::wifi_ids());
    // Shorter ones would also hit normal words. The app's own name is no secret.
    all.retain(|s| s.trim().len() > 2 && !["iphone", "pocketwide", "workgroup"].contains(&s.trim().to_lowercase().as_str()));
    all.sort_by_key(|s| std::cmp::Reverse(s.len()));
    all
}

fn clean(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for s in secrets {
        let (s, low) = (s.trim().to_ascii_lowercase(), out.to_ascii_lowercase());
        let mut new = String::new();
        let mut from = 0;
        for (i, _) in low.match_indices(&s) {
            new += &out[from..i];
            new += "<name>";
            from = i + s.len();
        }
        out = new + &out[from..];
    }
    // Runs of letters and digits with the signs that ids and addresses are made of.
    let mut done = String::new();
    let mut word = String::new();
    for c in out.chars().chain(['\n']) {
        if c.is_ascii_alphanumeric() || "-:.%".contains(c) { word.push(c); continue }
        done += hide(&word).unwrap_or(&word);
        word.clear();
        done.push(c);
    }
    done.pop();
    done
}

fn hide(word: &str) -> Option<&'static str> {
    let host = word.split_once('%').map_or(word, |w| w.0).trim_matches(['.', ':']);
    let v4 = host.split(':').next()?;
    if v4.split('.').count() == 4 && v4.parse::<std::net::Ipv4Addr>().is_ok_and(|a| !a.is_loopback() && !a.is_unspecified()) { return Some("<address>") }
    if host.matches(':').count() > 1 && host.split(':').all(|p| p.len() <= 4 && p.chars().all(|c| c.is_ascii_hexdigit())) { return Some("<address>") }
    let hex = word.chars().filter(|c| c.is_ascii_hexdigit()).count();
    (hex >= 16 && word.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some("<id>")
}

/// On the desktop, where people find it. The app's own folder if that is closed to us.
fn save(text: &str) -> Result<PathBuf, String> {
    let desktop = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s
        })
    };
    let mut last = String::from("no folder to save in");
    for dir in desktop.map(PathBuf::from).into_iter().chain(phone::data_dir()) {
        let file = dir.join(FILE);
        // The mark at the front tells old programs that this is UTF-8.
        match std::fs::write(&file, format!("\u{feff}{}", text.replace('\n', "\r\n"))) {
            Ok(()) => return Ok(file),
            Err(e) => last = format!("{e}"),
        }
    }
    log(&format!("scan not saved: {last}"));
    Err(last)
}

#[test]
fn private_details_stay_out_of_the_file() {
    let secrets = ["Dana's iPhone".into(), "DANA-PC".to_string(), "dana".into()];
    let text = "wifi sign-in at 192.168.1.23:49152: Err\nhost dana-pc.local fe80::1c2d:3e4f%12 00008120-0011223344556677 \
        3f2504e0-4f89-11d3-9a0c-0305e82c3301 aa:bb:cc:dd:ee:ff C:\\Users\\Dana\\x DANA'S IPHONE";
    let out = clean(text, &secrets);
    for s in ["192.168", "fe80", "00008120", "3f2504e0", "aa:bb"] { assert!(!out.contains(s), "{s} in {out}") }
    assert!(!out.to_lowercase().contains("dana"), "{out}");
    let plain = "   12.34 GPU: AMD Radeon(TM) 60 fps · 1178 x 2556, error 0x80070005, code 10061, 127.0.0.1:27015, iOS 27.3.1, 18:21, é";
    assert_eq!(clean(plain, &secrets), plain);
}

#[test]
fn the_file_tells_each_way_and_why() {
    let mut found = [(Mark::Ok, ""); check::COUNT];
    found[check::DRIVER] = (Mark::Bad, "");
    let s = report(&found, &["Apple's cable driver: refused".into()]);
    assert!(s.contains("== Cable: 1 to fix") && s.contains("FAIL Apple’s cable driver: Get Apple") && s.contains("== AirPlay: ready") && s.contains("driver: refused"), "{s}");
}

/// The whole scan on this PC, and with the iPhone if it is plugged in: `sh build.sh test --release scan_here -- --ignored --nocapture`.
#[test]
#[ignore]
fn scan_here() {
    let file = tokio::runtime::Runtime::new().unwrap().block_on(run(|_, _| {})).unwrap();
    println!("{}\n{}", file.display(), std::fs::read_to_string(&file).unwrap());
}

//! The phone side: USB or Wi-Fi tunnel, Developer Disk Image, and the screen + sound stream.
//! Follows idevice's coredevice_stream.rs (MIT, Jackson Coxson) and ZenLink's
//! link.rs / mirror.rs (GPL-3.0, Zenvy Zenshiro).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::check;

use idevice::core_device::{
    CallInfoBlob, DisplayServiceClient, HevcDepacketizer, ReportBlock, RtpPacket,
    build_frame_ack, build_keyframe_request, build_rctl, build_receiver_report, build_screen_audio_offer,
    build_screen_video_offer, build_sdes, build_start_audio_parameters,
    build_start_video_parameters, is_rtcp,
};
use idevice::cryptexd::{Cryptex1Assets, install_ddi, installed_ddi};
use idevice::provider::{IdeviceProvider as _, UsbmuxdProvider};
use idevice::remote_pairing::{
    RemotePairingClient, RemotePairingLockdownService, RpPairingFile, RpPairingSocket, connect_tls_psk_tunnel_native,
};
use idevice::rsd::RsdHandshake;
use idevice::diagnostics_relay::DiagnosticsRelayClient;
use idevice::tcp::{adapter::Adapter, handle::AdapterHandle};
use idevice::usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection, UsbmuxdDevice};
use idevice::{
    IdeviceError, IdeviceService as _, RsdService as _, amfi::AmfiClient, core_device_proxy::CoreDeviceProxy,
    lockdown::LockdownClient,
    springboardservices::{InterfaceOrientation, SpringBoardServicesClient},
};

const NAME: &str = "Pocketwide";
const DISPLAY_SERVICE: &str = "com.apple.coredevice.displayservice";
pub const DDI_URL: &str = "https://raw.githubusercontent.com/doronz88/DeveloperDiskImage/main/PersonalizedImages/Xcode_iOS_DDI_Cryptex";
/// What Apple's own Device Hub sends as `clientSupportedFeatures`.
const CLIENT_FEATURES: u64 = 140;

fn err<E: std::fmt::Debug>(what: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("{what}: {:.400}", format!("{e:?}"))
}

/// For what the phone answers at once or, when it is locked or restarting, never.
async fn soon<T, E: std::fmt::Debug>(what: &str, f: impl Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(Duration::from_secs(20), f).await {
        Ok(r) => r.map_err(err(what)),
        Err(_) => Err(format!("{what}: the iPhone did not answer")),
    }
}

/// What the person has to do before mirroring can go on. The window explains each one.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Apple's phone service does not answer on this PC.
    NoAppleApp,
    NoPhone,
    Trust,
    Locked,
    OldIos(String),
    DeveloperMode,
    /// Wi-Fi needs the cable once.
    WifiSetup,
    NotOnWifi,
    /// Windows cannot decode HEVC.
    NoDecoder,
    Download,
    /// AirPlay starts on the iPhone.
    AirPlay,
    Other(String),
}

impl From<String> for Trouble {
    fn from(e: String) -> Self {
        Self::Other(e)
    }
}

pub enum Step {
    Busy(&'static str),
    Help(Trouble),
}

pub struct Phone {
    adapter: AdapterHandle,
    rsd: RsdHandshake,
    rsd_port: u16,
    /// Over Wi-Fi: the phone closes the tunnel when this goes.
    _control: Option<Control>,
    /// `watch`, which has its own hold on the connection.
    watching: Option<tokio::task::AbortHandle>,
}

impl Drop for Phone {
    /// Otherwise the phone stays connected and busy with questions after Disconnect.
    fn drop(&mut self) {
        if let Some(w) = &self.watching { w.abort() }
    }
}

type Control = RemotePairingClient<RpPairingSocket<tokio::net::TcpStream>>;

impl Phone {
    /// `id`: which phone, from `plugged` or `on_wifi`.
    pub async fn connect(wifi: bool, id: &str, looking: &'static str, tell: &dyn Fn(Step)) -> Result<Self, Trouble> {
        let cable = find_cable(id).await;
        let (adapter, rsd_port, control) = if wifi {
            match cable {
                Ok(dev) => {
                    prepare(&dev, tell).await?;
                    tell(Step::Busy("Setting up Wi-Fi"));
                    allow_wifi(&dev).await?;
                }
                Err(_) if wifi_key(id).await.is_some() => {}
                Err(Trouble::NoPhone) => return Err(Trouble::WifiSetup),
                Err(e) => return Err(e),
            }
            let key = wifi_key(id).await.ok_or(Trouble::WifiSetup)?;
            tell(Step::Busy(looking));
            let rt = tokio::runtime::Handle::current();
            let search = move || {
                let mut found = None;
                crate::wifi::find(Duration::from_secs(8), |addr| {
                    found = rt.block_on(sign_in(addr, key.clone())).map(|c| (addr, c));
                    found.is_some()
                });
                found
            };
            let (addr, mut control) = tokio::task::spawn_blocking(search)
                .await
                .map_err(err("search"))?
                .ok_or(Trouble::NotOnWifi)?;
            let (a, port) = wifi_tunnel(addr.ip(), &mut control).await?;
            (a, port, Some(control))
        } else {
            let dev = cable?;
            prepare(&dev, tell).await?;
            log("usb tunnel");
            let proxy = soon("USB tunnel", CoreDeviceProxy::connect(&over_cable(&dev)?)).await?;
            let port = proxy.tunnel_info().server_rsd_port;
            (proxy.create_software_tunnel().map_err(err("tunnel"))?, port, None)
        };
        let mut adapter = adapter.to_async_handle();
        log("rsd handshake");
        let rsd = handshake(&mut adapter, rsd_port).await?;
        let mut phone = Self { adapter, rsd, rsd_port, _control: control, watching: None };
        // A locked phone leaves later calls unanswered instead of refusing them.
        if soon("status", phone.locked()).await? {
            return Err(Trouble::Locked);
        }
        tell(Step::Busy("Opening your iPhone's screen"));
        phone.ensure_ddi(tell).await?;
        Ok(phone)
    }

    /// Width and height of the phone's display, upright.
    pub async fn display(&mut self) -> Option<(u32, u32)> {
        let ask = async {
            let mut lockdown = LockdownClient::connect_rsd(&mut self.adapter, &mut self.rsd).await.ok()?;
            let mut get = async |k| {
                lockdown.get_value(Some(k), Some("com.apple.mobile.iTunes")).await.ok()?.as_unsigned_integer()
            };
            Some((get("ScreenWidth").await? as u32, get("ScreenHeight").await? as u32))
        };
        tokio::time::timeout(Duration::from_secs(20), ask).await.ok()?
    }

    async fn locked(&mut self) -> Result<bool, String> {
        let mut lockdown = LockdownClient::connect_rsd(&mut self.adapter, &mut self.rsd).await.map_err(err("status"))?;
        Ok(is_locked(&mut lockdown).await)
    }

    /// The screen service is part of Apple's Developer Disk Image. Install it if it is missing.
    async fn ensure_ddi(&mut self, tell: &dyn Fn(Step)) -> Result<(), Trouble> {
        if self.rsd.services.contains_key(DISPLAY_SERVICE) {
            return Ok(());
        }
        log("installed ddi");
        if soon("cryptexd", installed_ddi(&mut self.adapter, &mut self.rsd)).await?.is_none() {
            tell(Step::Busy("First time only: downloading Apple's screen tool (20 MB)"));
            let files = tokio::task::spawn_blocking(ddi_files).await.map_err(err("download"))?;
            let [manifest, image, trustcache, info, root_hash] = files?;
            tell(Step::Busy("First time only: preparing your iPhone. Keep it unlocked"));
            let manifest: plist::Dictionary =
                plist::from_bytes(&manifest).map_err(err("BuildManifest"))?;
            let identity = idevice::tss::select_cryptex_build_identity(&manifest)
                .map_err(err("build identity"))?
                .clone();
            let assets = Cryptex1Assets::from_parts(image, trustcache, info, root_hash, identity);
            let done = tokio::time::timeout(Duration::from_secs(180), install_ddi(&mut self.adapter, &mut self.rsd, &assets)).await;
            done.map_err(|_| "install: the iPhone did not answer in time".to_string())
                .and_then(|r| r.map_err(err("install")))
                .inspect_err(|_| drop_old_ddi())?;
        }
        log("fresh handshake");
        // The service only shows up in a fresh handshake.
        self.rsd = handshake(&mut self.adapter, self.rsd_port).await?;
        if self.rsd.services.contains_key(DISPLAY_SERVICE) {
            Ok(())
        } else {
            Err("the screen service is missing after the setup".to_string().into())
        }
    }

    /// Lets the mouse and keyboard reach the phone.
    pub fn control(&self) {
        crate::control::start(self.adapter.clone(), self.rsd.clone());
    }

    /// Keeps two things about the phone up to date while it is connected. `turns`: the phone
    /// always sends its screen in portrait, so a landscape game arrives lying on its side; these
    /// clockwise quarter turns put it upright. `locked`: a locked phone sends no picture.
    /// Also says once when the phone gets hot.
    pub fn watch(&mut self, turns: &'static AtomicU32, locked: &'static AtomicBool) {
        let (mut adapter, mut rsd) = (self.adapter.clone(), self.rsd.clone());
        let task = tokio::spawn(async move {
            let mut relay = DiagnosticsRelayClient::connect_rsd(&mut adapter, &mut rsd).await.ok();
            let (mut asked, mut limited) = (None::<Instant>, None);
            loop {
                let board = SpringBoardServicesClient::connect_rsd(&mut adapter, &mut rsd).await;
                let status = LockdownClient::connect_rsd(&mut adapter, &mut rsd).await;
                let (Ok(mut board), Ok(mut status)) = (board, status) else { return };
                while let Ok(o) = board.get_interface_orientation().await {
                    match o {
                        InterfaceOrientation::Portrait => turns.store(0, Relaxed),
                        InterfaceOrientation::PortraitUpsideDown => turns.store(2, Relaxed),
                        InterfaceOrientation::LandscapeRight => turns.store(3, Relaxed),
                        InterfaceOrientation::LandscapeLeft => turns.store(1, Relaxed),
                        InterfaceOrientation::Unknown => {}
                    }
                    locked.store(is_locked(&mut status).await, Relaxed);
                    // The phone itself brings these numbers up to date every 20 seconds.
                    if let Some(r) = &mut relay && asked.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
                        asked = Some(Instant::now());
                        let battery = r.ioregistry(None, None, Some("AppleSmartBattery"));
                        match tokio::time::timeout(Duration::from_secs(2), battery).await {
                            Ok(Ok(Some(b))) => {
                                let now = heat_seconds(&b);
                                if got_hot(limited, now) {
                                    log("the iPhone is hot: it limits charging");
                                    crate::ui::app(|a| a.say("Your iPhone is getting hot. Give it a break to cool down."));
                                    crate::redraw();
                                    relay = None; // once is enough
                                }
                                limited = now;
                            }
                            _ => relay = None,
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        self.watching = Some(task.abort_handle());
    }

    /// Streams until `done` says so (asked each time `wake` rings) or the phone goes away.
    /// `on_frame` gets one HEVC access unit (Annex B), `on_audio` one AAC-ELD unit. `want_key`
    /// asks for a keyframe. `sharp` allows 40 Mbit/s, otherwise the phone stays under 6.
    pub async fn stream(
        &mut self,
        sharp: bool,
        want_key: &AtomicBool,
        wake: &tokio::sync::Notify,
        done: impl Fn() -> bool,
        mut on_frame: impl FnMut(Vec<u8>, u32),
        mut on_audio: impl FnMut(&[u8]),
    ) -> Result<(), String> {
        log("display service");
        let mut client = soon("display service", DisplayServiceClient::connect_rsd(&mut self.adapter, &mut self.rsd)).await?;
        log("bind udp");
        let audio = self.adapter.bind_udp(0).await.map_err(err("udp"))?;
        let video = self.adapter.bind_udp(0).await.map_err(err("udp"))?;
        let host = self.adapter.host_ip().to_string();
        let peer = self.adapter.peer_ip().to_string();
        let me = CallInfoBlob {
            client_version: 1,
            device_type: "Mac17,7".into(),
            framework_version: "2205.3.1".into(),
            os_version: "25F71".into(),
            ..Default::default()
        };
        let id = || uuid::Uuid::new_v4().to_string().to_uppercase();
        let session = uuid::Uuid::new_v4();
        // Sound first: it opens the session that the video joins.
        let offer = build_screen_audio_offer(&id(), &me).map_err(err("audio offer"))?;
        log("start sound");
        let answer = soon("start sound", client.start_media_stream(build_start_audio_parameters(
            &host, audio.local_port(), &peer, 50000, offer, CLIENT_FEATURES, session,
        ))).await?;
        let audio_rtcp = Rtcp::from(&answer);
        let ssrc = uuid::Uuid::new_v4().as_u128() as u32;
        let offer = build_screen_video_offer(&id(), &me, ssrc).map_err(err("video offer"))?;
        let offer = if sharp { high_bitrate(&offer)? } else { offer };
        log("start video");
        let answer = soon("start video", client.start_media_stream(build_start_video_parameters(
            &host, video.local_port(), &peer, 50001, offer, CLIENT_FEATURES, 1, session,
        ))).await?;
        let video_rtcp = Rtcp::from(&answer);
        log("receiving");
        let mut depack = HevcDepacketizer::new();
        let mut au = Vec::new();
        let mut screen = None; // SSRC of the picture; other SSRCs send stray packets
        let (mut video_seq, mut audio_seq, mut fir) = (0u32, 0u32, 0u8);
        let mut last_packet = Instant::now();
        let mut second = tokio::time::interval(Duration::from_secs(1));
        // The picture encoder steers by these; without them it drops frames and can smear.
        let (started, mut frames, mut first_seq) = (Instant::now(), 0u16, None);
        let mut feedback = tokio::time::interval(Duration::from_millis(50));
        let mut key_poll = tokio::time::interval(Duration::from_millis(100));
        let result = loop {
            tokio::select! {
                dg = video.recv() => {
                    let dg = match dg { Ok(d) => d, Err(e) => break Err(err("video")(e)) };
                    last_packet = Instant::now();
                    if is_rtcp(&dg.data) { continue }
                    let Some(p) = RtpPacket::parse(&dg.data) else { continue };
                    let known = video_rtcp.map(|r| r.theirs);
                    if p.ssrc != *screen.get_or_insert(known.unwrap_or(p.ssrc)) { continue }
                    video_seq = extend_seq(video_seq, p.sequence_number);
                    first_seq.get_or_insert(video_seq);
                    depack.push(p.sequence_number, p.timestamp, p.payload);
                    au.extend_from_slice(&depack.take_output());
                    if p.marker && !au.is_empty() {
                        on_frame(std::mem::take(&mut au), p.timestamp);
                    }
                    if let (true, Some(r)) = (p.marker, video_rtcp) {
                        frames = frames.wrapping_add(1);
                        let _ = video.send_to(r.port, build_frame_ack(r.ours, p.timestamp)).await;
                    }
                }
                dg = audio.recv() => {
                    let dg = match dg { Ok(d) => d, Err(e) => break Err(err("sound")(e)) };
                    last_packet = Instant::now();
                    if is_rtcp(&dg.data) { continue }
                    if let Some(p) = RtpPacket::parse(&dg.data) {
                        audio_seq = extend_seq(audio_seq, p.sequence_number);
                        if !p.payload.is_empty() { on_audio(p.payload) }
                    }
                }
                _ = feedback.tick() => if let (Some(first), Some(r)) = (first_seq, video_rtcp) {
                    let clock = started.elapsed().as_millis() as u16;
                    let report = build_rctl(r.ours, clock, frames, video_seq.wrapping_sub(first) as u16);
                    let _ = video.send_to(r.port, report).await;
                },
                _ = key_poll.tick() => if let (true, Some(r)) = (want_key.load(Relaxed), video_rtcp) {
                    fir = fir.wrapping_add(1);
                    let req = build_keyframe_request(r.ours, NAME, r.theirs, &[r.report(video_seq)], fir);
                    let _ = video.send_to(r.port, req).await;
                },
                _ = wake.notified() => if done() { break Ok(()) },
                _ = second.tick() => {
                    // A still screen sends no picture, but the sound never pauses.
                    if last_packet.elapsed() > Duration::from_secs(5) {
                        break Err("the iPhone stopped answering".into());
                    }
                    // Without these reports the phone ends the sound after about 20 s.
                    if let Some(r) = audio_rtcp {
                        let mut rr = build_receiver_report(r.ours, &[r.report(audio_seq)]);
                        rr.extend(build_sdes(r.ours, NAME));
                        let _ = audio.send_to(r.port, rr).await;
                    }
                }
            }
        };
        let told = tokio::time::timeout(Duration::from_secs(2), client.stop_media_stream()).await;
        log(match told { Ok(Ok(_)) => "the iPhone stopped sending", _ => "the iPhone did not confirm the stop" });
        result
    }
}

fn over_cable(dev: &UsbmuxdDevice) -> Result<UsbmuxdProvider, String> {
    Ok(dev.to_provider(UsbmuxdAddr::from_env_var().map_err(err("usbmuxd address"))?, NAME))
}

async fn cables() -> Result<Vec<UsbmuxdDevice>, Trouble> {
    let mut mux = UsbmuxdConnection::default().await.map_err(|_| Trouble::NoAppleApp)?;
    let mut devices = mux.get_devices().await.map_err(|_| Trouble::NoAppleApp)?;
    devices.retain(|d| d.connection_type == Connection::Usb);
    Ok(devices)
}

async fn find_cable(id: &str) -> Result<UsbmuxdDevice, Trouble> {
    cables().await?.into_iter().find(|d| d.udid == id).ok_or(Trouble::NoPhone)
}

/// Id and name of each phone on a cable. `known` keeps the names between calls.
pub async fn plugged(known: &mut HashMap<String, String>) -> Result<Vec<(String, String)>, Trouble> {
    let mut all = vec![];
    for dev in cables().await? {
        if !known.contains_key(&dev.udid) {
            let ask = async {
                let mut lockdown = LockdownClient::connect(&over_cable(&dev).ok()?).await.ok()?;
                lockdown.get_value(Some("DeviceName"), None).await.ok()?.as_string().map(str::to_owned)
            };
            if let Ok(Some(name)) = tokio::time::timeout(Duration::from_secs(3), ask).await {
                // For the Wi-Fi list, where a phone does not tell its name.
                if let Ok(d) = data_dir() { let _ = std::fs::write(d.join(format!("{}.name", dev.udid)), &name); }
                known.insert(dev.udid.clone(), name);
            }
        }
        let name = known.get(&dev.udid).cloned().unwrap_or("iPhone".into());
        all.push((dev.udid, name));
    }
    Ok(all)
}

/// The phones set up for Wi-Fi that are on the network now, by id. Looks for `wait` and tells
/// `each` one at once. `known`: which phone answered at an address before.
pub fn on_wifi(wait: Duration, known: &Mutex<HashMap<SocketAddr, String>>, mut each: impl FnMut(String) -> bool) {
    let rt = tokio::runtime::Handle::current();
    crate::wifi::find(wait, |addr| {
        let mut id = known.lock().unwrap().get(&addr).cloned();
        if id.is_none() {
            id = rt.block_on(async {
                for id in wifi_ids() {
                    if let Some(key) = wifi_key(&id).await && sign_in(addr, key).await.is_some() { return Some(id) }
                }
                None
            });
        }
        if let Some(id) = id {
            known.lock().unwrap().insert(addr, id.clone());
            return each(id);
        }
        false
    });
}

/// Phones that were set up for Wi-Fi.
pub fn wifi_ids() -> Vec<String> {
    let files = data_dir().ok().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    files.filter_map(|f| f.file_name().to_str()?.strip_suffix(".plist").map(str::to_owned)).collect()
}

/// Forgets the keys of all phones. Each then needs the cable once for Wi-Fi.
pub fn forget() {
    let Ok(d) = data_dir() else { return };
    for id in wifi_ids() {
        for end in ["plist", "name"] { let _ = std::fs::remove_file(d.join(format!("{id}.{end}"))); }
    }
}

pub fn wifi_name(id: &str) -> String {
    let name = data_dir().ok().and_then(|d| std::fs::read_to_string(d.join(format!("{id}.name"))).ok());
    name.unwrap_or("iPhone".into())
}

/// Over the cable: everything the phone must agree to before it can show its screen.
async fn prepare(dev: &UsbmuxdDevice, tell: &dyn Fn(Step)) -> Result<(), Trouble> {
    let provider = over_cable(dev)?;
    let mut lockdown = LockdownClient::connect(&provider).await.map_err(err("lockdown"))?;
    let known = match provider.get_pairing_file().await {
        Ok(pairing) => match lockdown.start_session(&pairing).await {
            Ok(_) => true,
            Err(IdeviceError::InvalidHostID) => false, // the phone was reset since
            Err(e) => return Err(err("lockdown session")(e).into()),
        },
        Err(_) => false,
    };
    if !known {
        trust(dev, tell).await?;
        // The next try starts over with the new pairing.
        return Box::pin(prepare(dev, tell)).await;
    }
    if is_locked(&mut lockdown).await {
        return Err(Trouble::Locked);
    }
    let version = lockdown.get_value(Some("ProductVersion"), None).await;
    let version = version.ok().and_then(|v| v.as_string().map(str::to_owned)).unwrap_or_default();
    log(&format!("iOS {version}"));
    if version.split('.').next().and_then(|m| m.parse().ok()).unwrap_or(0u32) < 27 {
        return Err(Trouble::OldIos(version));
    }
    let mut amfi = AmfiClient::connect(&provider).await.map_err(err("amfi"))?;
    if !amfi.get_developer_mode_status().await.map_err(err("Developer Mode status"))? {
        // iOS hides the switch until a developer tool asks for it.
        let _ = amfi.reveal_developer_mode_option_in_ui().await;
        return Err(Trouble::DeveloperMode);
    }
    Ok(())
}

/// For the setup check: tells `set` what a plugged in phone says about itself, without asking the
/// person anything. Stops at the first thing that hides the rest.
pub async fn inspect(id: &str, set: &(dyn Fn(usize, check::Found) + Sync)) -> Option<()> {
    use check::Mark::*;
    use crate::scan::{note, why};
    let dev = find_cable(id).await.map_err(why(check::PLUGGED, "finding it again")).ok()?;
    let provider = over_cable(&dev).ok()?;
    let mut lockdown = LockdownClient::connect(&provider).await.map_err(why(check::TRUST, "first contact")).ok()?;
    let version = lockdown.get_value(Some("ProductVersion"), None).await.map_err(why(check::IOS, "asking for the version")).ok()?.as_string()?.to_owned();
    note(check::IOS, &version);
    let new = version.split('.').next()?.parse::<u32>().ok()? >= 27;
    set(check::IOS, (if new { Ok } else { Bad }, ""));
    let trusted = match provider.get_pairing_file().await {
        std::result::Result::Ok(pairing) => lockdown.start_session(&pairing).await.map_err(why(check::TRUST, "using the saved trust")).is_ok(),
        Err(e) => { why(check::TRUST, "finding a saved trust")(e); false }
    };
    if !trusted {
        set(check::TRUST, (Bad, ""));
        return None;
    }
    if is_locked(&mut lockdown).await {
        set(check::TRUST, (Bad, check::LOCKED));
        return None;
    }
    set(check::TRUST, (Ok, ""));
    let mut amfi = AmfiClient::connect(&provider).await.map_err(why(check::DEVELOPER, "contact")).ok()?;
    let developer = amfi.get_developer_mode_status().await.map_err(why(check::DEVELOPER, "asking")).ok()?;
    if !developer { let _ = amfi.reveal_developer_mode_option_in_ui().await; }
    set(check::DEVELOPER, (if developer { Ok } else { Bad }, ""));
    if !(new && developer) { return None }
    let proxy = CoreDeviceProxy::connect(&provider).await.map_err(why(check::FILES, "opening the tunnel")).ok()?;
    let port = proxy.tunnel_info().server_rsd_port;
    let mut adapter = proxy.create_software_tunnel().map_err(why(check::FILES, "using the tunnel")).ok()?.to_async_handle();
    let rsd = handshake(&mut adapter, port).await.map_err(why(check::FILES, "talking through the tunnel")).ok()?;
    set(check::FILES, (if rsd.services.contains_key(DISPLAY_SERVICE) { Ok } else { Note }, ""));
    Some(())
}

/// How long the phone has limited charging because of heat. iOS does not tell its temperature.
/// shortcut: stays silent without the cable, as nothing charges then; use the power draw if needed.
fn heat_seconds(battery: &plist::Dictionary) -> Option<u64> {
    battery.get("ChargerData")?.as_dictionary()?.get("TimeChargingThermallyLimited")?.as_unsigned_integer()
}

/// The time only grows while the phone is hot. It stays where it was when the phone cools down.
fn got_hot(before: Option<u64>, now: Option<u64>) -> bool {
    matches!((before, now), (Some(b), Some(n)) if n > b)
}

#[test]
fn heat_shows_as_growing_time() {
    let read = |n: u64| {
        let charger = plist::Dictionary::from_iter([("TimeChargingThermallyLimited", plist::Value::from(n))]);
        heat_seconds(&plist::Dictionary::from_iter([("ChargerData", plist::Value::from(charger))]))
    };
    assert_eq!(read(25), Some(25));
    assert_eq!(heat_seconds(&plist::Dictionary::new()), None);
    assert!(got_hot(read(0), read(5)));
    assert!(!got_hot(read(205), read(205)), "cooled down again");
    assert!(!got_hot(None, read(205)), "hot earlier, maybe not now");
    assert!(!got_hot(read(205), read(0)), "plugged in again");
}

/// Whether something the setup check sent the person off to do is done.
pub async fn solved(t: &Trouble) -> bool {
    if *t == Trouble::NotOnWifi {
        let look = || {
            let mut any = false;
            on_wifi(Duration::from_secs(4), &Default::default(), |_| { any = true; true });
            any
        };
        return tokio::task::spawn_blocking(look).await.unwrap_or(false);
    }
    let Some(dev) = cables().await.ok().and_then(|d| d.into_iter().next()) else { return false };
    // Also asks "Trust This Computer?" when the phone does not trust this PC yet.
    match prepare(&dev, &|_| {}).await {
        Err(Trouble::DeveloperMode) => *t != Trouble::DeveloperMode,
        r => r.is_ok(),
    }
}

/// Asks the person to trust this PC, and waits for the answer.
async fn trust(dev: &UsbmuxdDevice, tell: &dyn Fn(Step)) -> Result<(), Trouble> {
    log("pairing");
    let mut mux = UsbmuxdConnection::default().await.map_err(|_| Trouble::NoAppleApp)?;
    let buid = mux.get_buid().await.map_err(err("this PC's id"))?;
    let mut lockdown = LockdownClient::connect(&over_cable(dev)?).await.map_err(err("lockdown"))?;
    let id = uuid::Uuid::new_v4().to_string().to_uppercase();
    tell(Step::Help(Trouble::Trust));
    let mut pairing = lockdown.pair(id, buid, Some(&this_pc())).await.map_err(|e| match e {
        IdeviceError::PasswordProtected => Trouble::Locked,
        IdeviceError::UserDeniedPairing | IdeviceError::PairingDialogResponsePending => Trouble::Trust,
        e => err("pairing")(e).into(),
    })?;
    pairing.udid = Some(dev.udid.clone());
    let record = pairing.serialize().map_err(err("pairing record"))?;
    mux.save_pair_record(&dev.udid, record).await.map_err(err("save pairing"))?;
    Ok(())
}

async fn is_locked(lockdown: &mut LockdownClient) -> bool {
    lockdown.get_value(Some("PasswordProtected"), None).await.ok().and_then(|v| v.as_boolean()) == Some(true)
}

/// Over the cable: gives this PC its own key to reach the phone over Wi-Fi.
async fn allow_wifi(dev: &UsbmuxdDevice) -> Result<(), String> {
    let path = data_dir()?.join(format!("{}.plist", dev.udid));
    let mut file = match RpPairingFile::read_from_file(&path).await {
        Ok(f) => f,
        Err(_) => RpPairingFile::generate(&this_pc()),
    };
    let mut client = RemotePairingLockdownService::connect(&over_cable(dev)?)
        .await
        .map_err(err("remote pairing service"))?
        .into_client(&this_pc())
        .map_err(err("remote pairing"))?;
    // Already trusted over the cable, so the phone asks nothing; the PIN is a formality.
    client.connect(&mut file, async || "000000".to_string()).await.map_err(err("Wi-Fi pairing"))?;
    file.write_to_file(path).await.map_err(err("save"))
}

async fn wifi_key(id: &str) -> Option<RpPairingFile> {
    RpPairingFile::read_from_file(data_dir().ok()?.join(format!("{id}.plist"))).await.ok()
}

/// Adds a line to the log file that people can attach to a bug report. No phone ids in here.
pub fn log(what: &str) {
    use std::io::Write as _;
    static FILE: LazyLock<Option<Mutex<std::fs::File>>> =
        LazyLock::new(|| {
            let path = data_dir().ok()?.join("log.txt");
            // People open the app again before they report what went wrong.
            let _ = std::fs::rename(&path, path.with_file_name("log-before.txt"));
            std::fs::File::create(path).ok().map(Mutex::new)
        });
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let line = format!("{:8.2} {what}", START.elapsed().as_secs_f32());
    println!("{line}");
    if let Some(f) = &*FILE { let _ = writeln!(f.lock().unwrap(), "{line}"); }
}

fn this_pc() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| NAME.into())
}

/// Only the phone that this PC was paired with accepts its key.
async fn sign_in(addr: SocketAddr, mut file: RpPairingFile) -> Option<Control> {
    let signed_in = async {
        let stream = tokio::net::TcpStream::connect(addr).await.map_err(err("connect"))?;
        let mut control = RemotePairingClient::new(RpPairingSocket::new(stream), &this_pc());
        control.attempt_pair_verify().await.map_err(err("verify"))?;
        control.validate_pairing(&mut file).await.map_err(err("validate"))?;
        Ok::<_, String>(control)
    };
    match tokio::time::timeout(Duration::from_secs(8), signed_in).await {
        Ok(Ok(control)) => Some(control),
        other => {
            let e = format!("{:?}", other.map(|r| r.err()));
            crate::scan::note(check::NEARBY, &format!("an iPhone here did not accept this PC's key: {e}"));
            log(&format!("wifi sign-in at {addr}: {e}"));
            None
        }
    }
}

/// iOS refuses the cable's tunnel over Wi-Fi, so ask the pairing service for its own.
async fn wifi_tunnel(addr: IpAddr, control: &mut Control) -> Result<(Adapter, u16), String> {
    log("wifi listener");
    let port = soon("Wi-Fi tunnel", control.create_tcp_listener()).await?;
    let data = soon("Wi-Fi tunnel connection", tokio::net::TcpStream::connect((addr, port))).await?;
    data.set_nodelay(true).map_err(err("nodelay"))?;
    ack_at_once(&data);
    let tunnel = soon("Wi-Fi tunnel", connect_tls_psk_tunnel_native(data, control.encryption_key())).await?;
    let ip = |a: &str| a.parse::<IpAddr>().map_err(err("tunnel address"));
    let (ours, theirs) = (ip(&tunnel.info.client_address)?, ip(&tunnel.info.server_address)?);
    let (mtu, port) = (tunnel.info.mtu as usize, tunnel.info.server_rsd_port);
    let mut adapter = Adapter::new(Box::new(tunnel.into_inner()), ours, theirs);
    adapter.set_mss(mtu.min(8192).saturating_sub(60)); // as idevice does for the cable
    Ok((adapter, port))
}

/// Windows waits up to 200 ms before it confirms small packets, and the phone holds the next
/// frame until then.
pub fn ack_at_once(s: &tokio::net::TcpStream) {
    use std::os::windows::io::AsRawSocket as _;
    use windows::Win32::Networking::WinSock::{SIO_TCP_SET_ACK_FREQUENCY, SOCKET, WSAIoctl};
    let (every, mut n) = (1u32, 0u32);
    unsafe {
        WSAIoctl(
            SOCKET(s.as_raw_socket() as usize), SIO_TCP_SET_ACK_FREQUENCY,
            Some((&raw const every).cast()), 4, None, 0, &mut n, None, None,
        );
    }
}

/// This user's folder for what the app keeps.
pub fn data_dir() -> Result<PathBuf, String> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?).join(NAME);
    std::fs::create_dir_all(&dir).map_err(err("app folder"))?;
    Ok(dir)
}

async fn handshake(adapter: &mut AdapterHandle, port: u16) -> Result<RsdHandshake, String> {
    let s = soon("RSD connect", adapter.connect(port)).await?;
    soon("RSD handshake", RsdHandshake::new(s)).await
}

/// The five image files, downloaded once. The phone itself checks
/// Apple's signature on them, so a tampered download is refused there.
fn ddi_files() -> Result<[Vec<u8>; 5], Trouble> {
    // A download goes on after Back, and Start again must not write into the same files.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = data_dir()?.join("ddi");
    std::fs::create_dir_all(&dir).map_err(err("ddi folder"))?;
    let mut out: [Vec<u8>; 5] = Default::default();
    let names = ["BuildManifest.plist", "Image.dmg", "Image.dmg.trustcache",
                 "Image.dmg.cryptex_info", "Image.dmg.root_hash"];
    for (name, data) in names.iter().zip(&mut out) {
        let (path, tmp) = (dir.join(name), dir.join(format!("{name}.part")));
        if !path.exists() {
            const NO_CONSOLE: u32 = 0x0800_0000;
            let ok = std::process::Command::new("curl.exe").creation_flags(NO_CONSOLE)
                // Slow is fine, but not standing still for half a minute.
                .args(["-sSfL", "--retry", "3", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30", "-o"]).arg(&tmp).arg(format!("{DDI_URL}/{name}"))
                .status().map_err(err("curl"))?.success();
            if !ok { return Err(Trouble::Download) }
            std::fs::rename(&tmp, &path).map_err(err("save"))?;
        }
        *data = std::fs::read(&path).map_err(err("read ddi"))?;
    }
    Ok(out)
}

/// After the iPhone refused the files: a newer iOS may need newer ones. Those of today stay, or
/// each try would download them again.
fn drop_old_ddi() {
    let Ok(dir) = data_dir().map(|d| d.join("ddi")) else { return };
    let made = dir.join("Image.dmg").metadata().and_then(|m| m.modified());
    if made.is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(24 * 3600))) {
        log("getting the files again next time");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Asks for AVConference's "nearby" mode. The default screen-sharing mode (5) is capped at
/// 6 Mbit/s by the phone, which smears moving games; mode 9 allows 40 Mbit/s in the same
/// 4:2:0 format that GPUs decode. (Mode 7 allows 60, but in 4:4:4.) Found by swipt-automation.
fn high_bitrate(offer: &[u8]) -> Result<Vec<u8>, String> {
    let mut offer: plist::Dictionary = plist::from_bytes(offer).map_err(err("offer"))?;
    offer.insert("avcMediaStreamNegotiatorMode".into(), plist::Value::Integer(9.into()));
    let mut out = Vec::new();
    plist::to_writer_binary(&mut out, &offer).map_err(err("offer"))?;
    Ok(out)
}

/// Where our RTCP goes, and both sides' stream ids.
#[derive(Clone, Copy)]
struct Rtcp { port: u16, ours: u32, theirs: u32 }

impl Rtcp {
    /// The answer names ids from the phone's side: LocalSSRC is the phone's.
    fn from(answer: &plist::Value) -> Option<Self> {
        let cfg = find(answer, "streamConfig")?;
        let num = |k| {
            let v = find(cfg, k)?;
            v.as_unsigned_integer().or_else(|| v.as_signed_integer().map(|i| i as u64))
        };
        Some(Self {
            port: num("SourcePort")? as u16,
            ours: num("RemoteSSRC")? as u32,
            theirs: num("LocalSSRC")? as u32,
        })
    }

    fn report(&self, highest_seq: u32) -> ReportBlock {
        ReportBlock { source_ssrc: self.theirs, highest_seq, ..Default::default() }
    }
}

fn find<'a>(v: &'a plist::Value, key: &str) -> Option<&'a plist::Value> {
    match v {
        plist::Value::Dictionary(d) => d.get(key).or_else(|| d.values().find_map(|x| find(x, key))),
        plist::Value::Array(a) => a.iter().find_map(|x| find(x, key)),
        _ => None,
    }
}

/// RFC 3550 extended highest sequence number.
fn extend_seq(highest: u32, seq: u16) -> u32 {
    if highest == 0 { return seq as u32 }
    let step = seq.wrapping_sub(highest as u16);
    if step < 0x8000 { highest.wrapping_add(step as u32) } else { highest }
}

/// Whether the phone gets hot, and why: prints its battery's own numbers every 5 seconds for a
/// minute. Only asks, changes nothing: sh build.sh test --release phone_heat -- --ignored --nocapture
#[test]
#[ignore]
fn phone_heat() {
    fn numbers(d: &plist::Dictionary, at: &str, out: &mut Vec<String>) {
        for (k, v) in d {
            let known = ["Temperature", "Amperage", "Voltage", "Watts", "Charging", "Capacity", "Load", "Power", "External"].iter().any(|w| k.contains(w));
            match v {
                plist::Value::Dictionary(d) => numbers(d, &format!("{at}{k}."), out),
                plist::Value::Integer(_) | plist::Value::Real(_) | plist::Value::Boolean(_) if known => out.push(format!("{at}{k}={}",
                    v.as_signed_integer().map(|i| i.to_string()).or(v.as_unsigned_integer().map(|i| (i as i64).to_string()))
                        .or(v.as_real().map(|r| r.to_string())).unwrap_or(format!("{:?}", v.as_boolean())))),
                _ => {}
            }
        }
    }
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dev = cables().await.unwrap().remove(0);
        let proxy = CoreDeviceProxy::connect(&over_cable(&dev).unwrap()).await.unwrap();
        let port = proxy.tunnel_info().server_rsd_port;
        let mut adapter = proxy.create_software_tunnel().unwrap().to_async_handle();
        let mut rsd = handshake(&mut adapter, port).await.unwrap();
        let mut relay = DiagnosticsRelayClient::connect_rsd(&mut adapter, &mut rsd).await.unwrap();
        for i in 0..12 {
            let mut out = vec![];
            let battery = relay.ioregistry(None, None, Some("AppleSmartBattery")).await.unwrap().unwrap();
            println!("limited by heat for {:?} s", heat_seconds(&battery));
            numbers(&battery, "", &mut out);
            println!("HEAT {} {}", i * 5, out.join(" "));
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

#[test]
fn nothing_stays_connected_after_disconnect() {
    use tokio::io::AsyncReadExt as _;
    static TURNS: AtomicU32 = AtomicU32::new(0);
    static LOCKED: AtomicBool = AtomicBool::new(false);
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let (ours, mut theirs) = tokio::io::duplex(1 << 16);
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let adapter = Adapter::new(Box::new(ours), ip("fd00::1"), ip("fd00::2")).to_async_handle();
        let service = |port| idevice::rsd::RsdService { port, entitlement: String::new(), uses_remote_xpc: false, features: None, service_version: None };
        let rsd = RsdHandshake {
            services: [("com.apple.springboardservices.shim.remote".to_string(), service(1))].into(),
            protocol_version: 0, properties: Default::default(), uuid: String::new(),
        };
        let mut phone = Phone { adapter, rsd, rsd_port: 0, _control: None, watching: None };
        phone.watch(&TURNS, &LOCKED);
        let mut some = [0; 4096];
        assert!(theirs.read(&mut some).await.unwrap() > 0, "it asks the phone");
        let watch = phone.watching.clone().unwrap();
        drop(phone);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(watch.is_finished(), "still asking");
    });
}

#[test]
fn sequence_numbers_wrap_and_ignore_late_packets() {
    assert_eq!(extend_seq(0, 5), 5);
    assert_eq!(extend_seq(6, 4), 6);
    assert_eq!(extend_seq(65535, 2), 65538);
}

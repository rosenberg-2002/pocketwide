//! The receiver: RTSP on port 7100, the mDNS adverts, and per SETUP the mirror (TCP),
//! audio (UDP) and timing (UDP) ports. One device mirrors at a time; a second one replaces it.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plist::{Dictionary, Value};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::AbortHandle;

use crate::airplay::fairplay::FairPlay;
use crate::airplay::identity::Identity;
use crate::airplay::info::{Receiver, PORT};
use crate::airplay::pair::PairVerify;
use crate::airplay::{mirror, session_key, stream_key_iv, Sink};

pub struct Config {
    pub name: String,
    pub hevc: bool,
    /// Holds airplay.txt.
    pub data_dir: PathBuf,
}

/// Session keys from SETUP, for the audio stream.
#[derive(Clone, Copy)]
pub struct AudioKeys {
    pub key: [u8; 16],
    pub iv: [u8; 16],
}

#[derive(Default)]
struct Streams {
    /// The device mirroring now (its address).
    client: Option<String>,
    /// RTSP connections by peer, to end a replaced device's session.
    rtsp: HashMap<String, AbortHandle>,
    mirror: Option<AbortHandle>,
    video: Vec<AbortHandle>,
    audio: Vec<AbortHandle>,
    timing: Option<AbortHandle>,
}

impl Streams {
    fn close(&mut self) {
        // The listener and the live connections: a replaced device must not keep feeding frames.
        for h in self
            .mirror
            .take()
            .into_iter()
            .chain(self.video.drain(..))
            .chain(self.audio.drain(..))
        {
            h.abort();
        }
        if let Some(h) = self.timing.take() {
            h.abort();
        }
    }
}

struct Inner {
    id: Identity,
    cfg: Config,
    sink: Arc<dyn Sink>,
    streams: Mutex<Streams>,
}

/// A running receiver; dropping it (or [`Server::stop`]) ends everything.
pub struct Server {
    inner: Arc<Inner>,
    accept: AbortHandle,
    _advert: crate::airplay::advert::Advert,
}

impl Server {
    /// Binds the RTSP port and starts advertising. Call inside a tokio runtime.
    pub async fn start(cfg: Config, sink: Arc<dyn Sink>) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .await
            .map_err(|e| {
                format!("Another program is using the AirPlay port. Close other AirPlay receivers and try again. ({e})")
            })?;
        let inner = Arc::new(Inner {
            id: Identity::load(&cfg.data_dir),
            cfg,
            sink,
            streams: Mutex::new(Streams::default()),
        });
        let advert = crate::airplay::advert::Advert::start(&inner.receiver(), PORT)?;
        let me = inner.clone();
        let accept = tokio::spawn(async move {
            loop {
                // A failed accept (out of handles, a reset) must not end the receiver.
                let (s, peer) = match listener.accept().await {
                    Ok(v) => v,
                    Err(e) => {
                        say!("airplay: accept failed: {e}");
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        continue;
                    }
                };
                let me2 = me.clone();
                let ip = peer.ip().to_string();
                let task = tokio::spawn(async move { me2.rtsp(s, peer).await });
                if let Some(old) = me
                    .streams
                    .lock()
                    .unwrap()
                    .rtsp
                    .insert(ip, task.abort_handle())
                {
                    old.abort(); // the same device reconnected
                }
            }
        })
        .abort_handle();
        say!("airplay: waiting for a phone");
        Ok(Self {
            inner,
            accept,
            _advert: advert,
        })
    }

    pub fn stop(&self) {
        self.accept.abort();
        let mut s = self.inner.streams.lock().unwrap();
        s.close();
        for (_, h) in s.rtsp.drain() {
            h.abort();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });

struct Conn {
    peer: String,
    fairplay: FairPlay,
    pair: PairVerify,
    keys: Option<AudioKeys>,
    model: String,
}

fn bplist(d: Dictionary) -> Vec<u8> {
    let mut out = Vec::new();
    plist::to_writer_binary(&mut out, &Value::Dictionary(d)).expect("plist to memory");
    out
}

fn parse(body: &[u8]) -> Dictionary {
    Value::from_reader(std::io::Cursor::new(body))
        .ok()
        .and_then(Value::into_dictionary)
        .unwrap_or_default()
}

/// An 8-byte plist integer as iOS means it: unsigned.
fn unsigned(v: Option<&Value>) -> u64 {
    match v.and_then(Value::as_signed_integer) {
        Some(i) => i as u64,
        None => v.and_then(Value::as_unsigned_integer).unwrap_or(0),
    }
}

impl Inner {
    fn receiver(&self) -> Receiver<'_> {
        Receiver {
            id: &self.id,
            name: &self.cfg.name,
            hevc: self.cfg.hevc,
        }
    }

    async fn rtsp(self: Arc<Self>, stream: TcpStream, peer: SocketAddr) {
        let ip = peer.ip().to_string();
        say!("airplay: connection");
        let (r, mut w) = stream.into_split();
        let mut r = BufReader::new(r);
        let mut conn = Conn {
            peer: ip.clone(),
            fairplay: FairPlay::default(),
            pair: PairVerify::default(),
            keys: None,
            model: String::new(),
        };
        loop {
            // While it mirrors, a phone says something every two seconds. One that left the Wi-Fi or
            // ran out of battery does not say goodbye. UxPlay waits as long.
            let req = match tokio::time::timeout(SILENCE, crate::airplay::rtsp::read(&mut r)).await {
                Ok(Some(req)) => req,
                Ok(None) => break,
                Err(_) => {
                    let s = self.streams.lock().unwrap();
                    if s.mirror.is_none() || s.client.as_ref() != Some(&ip) { continue }
                    say!("airplay: the phone went silent");
                    break;
                }
            };
            let (status, extra, body) = self.dispatch(&mut conn, &req).await;
            if req.url != "/feedback" {
                // An rtsp:// address holds this PC's.
                let what = if req.url.starts_with('/') { &req.url } else { "" };
                say!("airplay: {} {what} -> {status}", req.method);
            }
            let cseq = req.headers.get("cseq").map(String::as_str).unwrap_or("0");
            if w.write_all(&crate::airplay::rtsp::reply(status, cseq, &extra, &body))
                .await
                .is_err()
            {
                break;
            }
            let idle = {
                let s = self.streams.lock().unwrap();
                s.mirror.is_none() && s.audio.is_empty()
            };
            if req.method == "TEARDOWN" && idle {
                break;
            }
        }
        say!("airplay: disconnected");
        let mut s = self.streams.lock().unwrap();
        if s.client.as_deref() == Some(ip.as_str()) {
            s.client = None;
            s.close();
            drop(s);
            self.sink.phone(None);
        }
    }

    async fn dispatch(
        self: &Arc<Self>,
        conn: &mut Conn,
        req: &crate::airplay::rtsp::Request,
    ) -> (&'static str, Vec<(&'static str, String)>, Vec<u8>) {
        const OK: &str = "200 OK";
        let bplist_type = || {
            vec![(
                "Content-Type",
                "application/x-apple-binary-plist".to_string(),
            )]
        };
        let octet = || vec![("Content-Type", "application/octet-stream".to_string())];
        match (req.method.as_str(), req.url.as_str()) {
            ("GET", "/info") => {
                let ct = req.headers.get("content-type").map(String::as_str);
                (OK, bplist_type(), self.receiver().info(ct, &req.body, &conn.model))
            }
            ("POST", "/pair-setup") => (OK, octet(), self.id.pk().to_vec()),
            ("POST", "/pair-verify") => (OK, octet(), conn.pair.handle(&self.id.key, &req.body)),
            ("POST", "/fp-setup") => match conn.fairplay.handle(&req.body) {
                Some(b) => (OK, octet(), b),
                None => ("501 Not Implemented", vec![], vec![]),
            },
            ("OPTIONS", _) => (
                OK,
                vec![(
                    "Public",
                    "SETUP, RECORD, FLUSH, TEARDOWN, OPTIONS, GET_PARAMETER, SET_PARAMETER".into(),
                )],
                vec![],
            ),
            ("SETUP", _) => (OK, bplist_type(), self.setup(conn, &req.body).await),
            ("GET_PARAMETER", _) if req.body.windows(6).any(|w| w == b"volume") => (
                OK,
                vec![("Content-Type", "text/parameters".into())],
                b"volume: 0.000000\r\n".to_vec(),
            ),
            ("RECORD", _) => (
                OK,
                vec![
                    ("Audio-Latency", "11025".into()),
                    ("Audio-Jack-Status", "connected; type=analog".into()),
                ],
                vec![],
            ),
            ("TEARDOWN", _) => {
                let d = parse(&req.body);
                let types: Vec<u64> = d
                    .get("streams")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|s| unsigned(s.as_dictionary().and_then(|d| d.get("type"))))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut s = self.streams.lock().unwrap();
                if types.is_empty() || types.contains(&110) {
                    if let Some(h) = s.mirror.take() {
                        h.abort();
                    }
                }
                if types.is_empty() || types.contains(&96) {
                    for h in s.audio.drain(..) {
                        h.abort();
                    }
                }
                drop(s);
                if types.is_empty() {
                    self.sink.phone(None);
                }
                (OK, vec![], vec![])
            }
            // SET_PARAMETER, FLUSH, POST /feedback, /audioMode, /command ...
            _ => (OK, vec![], vec![]),
        }
    }

    async fn setup(self: &Arc<Self>, conn: &mut Conn, body: &[u8]) -> Vec<u8> {
        let req = parse(body);
        let mut res = Dictionary::new();
        if let (Some(ekey), Some(eiv)) = (
            req.get("ekey").and_then(Value::as_data),
            req.get("eiv")
                .and_then(Value::as_data)
                .and_then(|d| <[u8; 16]>::try_from(d).ok()),
        ) {
            let fp = match conn.fairplay.decrypt(ekey) {
                Ok(k) => k,
                Err(e) => {
                    say!("airplay: {e}");
                    return bplist(res);
                }
            };
            conn.keys = Some(AudioKeys {
                key: session_key(&fp, conn.pair.secret.as_ref()),
                iv: eiv,
            });
            {
                let mut s = self.streams.lock().unwrap();
                if self.sink.busy() && s.client.as_ref().is_some_and(|c| *c != conn.peer) {
                    conn.keys = None;
                    return bplist(res);
                }
                if let Some(old) = s.client.clone().filter(|c| *c != conn.peer) {
                    say!("airplay: another phone takes over");
                    if let Some(h) = s.rtsp.remove(&old) {
                        h.abort(); // the previous device's session ends for real
                    }
                }
                s.close();
                s.client = Some(conn.peer.clone());
            }
            let s = |k: &str| req.get(k).and_then(Value::as_string);
            conn.model = s("model").unwrap_or_default().to_string();
            let name = s("name")
                .or(s("model"))
                .unwrap_or("iPhone/iPad")
                .to_string();
            say!("airplay: {} connected", s("model").unwrap_or("phone"));
            self.sink.phone(Some(name));
            if let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await {
                let port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
                res.insert("timingPort".into(), Value::Integer(port.into()));
                res.insert("eventPort".into(), Value::Integer(0.into()));
                let their = unsigned(req.get("timingPort")) as u16;
                let peer = conn.peer.clone();
                let task = tokio::spawn(async move {
                    if their == 0 {
                        return std::future::pending().await;
                    }
                    ntp_requests(sock, &peer, their).await
                });
                self.streams.lock().unwrap().timing = Some(task.abort_handle());
            }
        }
        let mut streams = Vec::new();
        for st in req
            .get("streams")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some((d, Some(keys))) = st.as_dictionary().map(|d| (d, conn.keys)) else {
                continue;
            };
            match unsigned(d.get("type")) {
                110 => {
                    let id = unsigned(d.get("streamConnectionID"));
                    let (key, iv) = stream_key_iv(&keys.key, id);
                    if let Some(port) = self.start_mirror(key, iv).await {
                        streams.push(Value::Dictionary(
                            [("dataPort", port as u64), ("type", 110)]
                                .into_iter()
                                .map(|(k, v)| (k.to_string(), Value::Integer(v.into())))
                                .collect(),
                        ));
                    }
                }
                96 => {
                    let (Ok(data), Ok(control)) = (
                        UdpSocket::bind("0.0.0.0:0").await,
                        UdpSocket::bind("0.0.0.0:0").await,
                    ) else {
                        continue;
                    };
                    let ports = (
                        data.local_addr().map(|a| a.port()).unwrap_or(0),
                        control.local_addr().map(|a| a.port()).unwrap_or(0),
                    );
                    let ct = unsigned(d.get("ct"));
                    say!(
                        "airplay: audio stream ct={ct} spf={:?}",
                        d.get("spf").and_then(Value::as_unsigned_integer)
                    );
                    let sink = self.sink.clone();
                    let task = tokio::spawn(async move {
                        let _control = control; // shortcut: no RTCP/retransmit requests, as receiver.py
                        crate::airplay::audio::run(data, keys.key, keys.iv, ct, &*sink).await;
                    });
                    let mut s = self.streams.lock().unwrap();
                    for h in s.audio.drain(..) {
                        h.abort();
                    }
                    s.audio.push(task.abort_handle());
                    drop(s);
                    streams.push(Value::Dictionary(
                        [
                            ("dataPort", ports.0 as u64),
                            ("controlPort", ports.1 as u64),
                            ("type", 96),
                        ]
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), Value::Integer(v.into())))
                        .collect(),
                    ));
                }
                _ => {}
            }
        }
        if !streams.is_empty() {
            res.insert("streams".into(), Value::Array(streams));
        }
        bplist(res)
    }

    async fn start_mirror(self: &Arc<Self>, key: [u8; 16], iv: [u8; 16]) -> Option<u16> {
        let listener = TcpListener::bind("0.0.0.0:0").await.ok()?;
        let port = listener.local_addr().ok()?.port();
        let sink = self.sink.clone();
        let streams = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            let mut n = 0;
            loop {
                let (s, _) = match listener.accept().await {
                    Ok(v) => v,
                    Err(e) => {
                        say!("airplay: video accept failed: {e}");
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        continue;
                    }
                };
                n += 1;
                say!("airplay: video connection #{n}");
                crate::phone::ack_at_once(&s);
                let _ = s.set_nodelay(true);
                // Each video connection starts its own keystream (iOS opens it again sometimes).
                let sink = sink.clone();
                let t = tokio::spawn(async move { mirror::run(s, key, iv, &*sink).await });
                if let Some(me) = streams.upgrade() {
                    me.streams.lock().unwrap().video.push(t.abort_handle());
                }
            }
        });
        let mut s = self.streams.lock().unwrap();
        if let Some(h) = s.mirror.replace(task.abort_handle()) {
            h.abort();
        }
        Some(port)
    }
}

/// Asks the sender for its clock every 3 s, as UxPlay does (keeps it happy).
async fn ntp_requests(sock: UdpSocket, peer: &str, port: u16) {
    loop {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            + 2_208_988_800.0;
        let mut pkt = vec![0x80, 0xD2, 0x00, 0x07];
        pkt.extend([0; 20]);
        pkt.extend((now as u32).to_be_bytes());
        pkt.extend((((now % 1.0) * 4_294_967_296.0) as u32).to_be_bytes());
        if sock.send_to(&pkt, (peer, port)).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    struct Left(Mutex<bool>);
    impl Sink for Left {
        fn phone(&self, name: Option<String>) { *self.0.lock().unwrap() = name.is_none() }
        fn busy(&self) -> bool { false }
        fn config(&self, _: Vec<u8>, _: bool) {}
        fn frame(&self, _: Vec<u8>) {}
        fn audio(&self, _: Vec<u8>) {}
    }

    #[tokio::test]
    async fn a_phone_that_goes_silent_is_let_go_only_while_it_mirrors() {
        let dir = std::env::temp_dir().join(format!("pocketwide-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sink = Arc::new(Left(Mutex::new(false)));
        let inner = Arc::new(Inner {
            id: Identity::load(&dir),
            cfg: Config { name: "Test".into(), hevc: true, data_dir: dir.clone() },
            sink: sink.clone(),
            streams: Mutex::default(),
        });
        let _ = std::fs::remove_dir_all(dir);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let _phone = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (stream, peer) = listener.accept().await.unwrap();
        let talk = tokio::spawn(inner.clone().rtsp(stream, peer));
        tokio::time::sleep(SILENCE * 3 / 2).await;
        assert!(!talk.is_finished(), "one that only looks around may be silent");
        {
            let mut s = inner.streams.lock().unwrap();
            s.client = Some(peer.ip().to_string());
            s.mirror = Some(tokio::spawn(std::future::pending::<()>()).abort_handle());
        }
        tokio::time::timeout(SILENCE * 3, talk).await.expect("still waits").unwrap();
        assert!(*sink.0.lock().unwrap() && inner.streams.lock().unwrap().client.is_none());
    }
}

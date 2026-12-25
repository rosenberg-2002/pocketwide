//! Tells the network about the receiver, so the iPhone lists it under Screen Mirroring. Uses
//! Windows' own Bonjour service.

use std::ffi::c_void;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use windows::Win32::NetworkManagement::Dns::*;
use windows::core::{HSTRING, PCWSTR};

use super::info::Receiver;

/// Dropping it takes the receiver off the iPhone's list.
pub struct Advert(Vec<Box<DNS_SERVICE_REGISTER_REQUEST>>);

// The requests are only handed back to Windows.
unsafe impl Send for Advert {}
unsafe impl Sync for Advert {}

impl Advert {
    pub fn start(r: &Receiver, port: u16) -> Result<Self, String> {
        let host = HSTRING::from(format!("{}.local", std::env::var("COMPUTERNAME").unwrap_or("pocketwide".into())));
        let mut all = Self(vec![]);
        for (name, txt) in [
            (format!("{}._airplay._tcp.local", r.name), r.txt_airplay()),
            (format!("{}@{}._raop._tcp.local", r.id.mac.replace(':', ""), r.name), r.txt_raop()),
        ] {
            let keys: Vec<HSTRING> = txt.iter().map(|t| t.0.into()).collect();
            let values: Vec<HSTRING> = txt.iter().map(|t| HSTRING::from(&t.1)).collect();
            let raw = |v: &[HSTRING]| v.iter().map(|s| PCWSTR(s.as_ptr())).collect::<Vec<_>>();
            let (keys_, values_) = (raw(&keys), raw(&values));
            // Windows calls back once per request, also when it is taken back; the few bytes stay.
            let (tx, rx) = channel::<u32>();
            unsafe {
                let instance = DnsServiceConstructInstance(
                    &HSTRING::from(name), &host, None, None, port, 0, 0, txt.len() as u32, keys_.as_ptr(), values_.as_ptr(),
                );
                let request = Box::new(DNS_SERVICE_REGISTER_REQUEST {
                    Version: DNS_QUERY_REQUEST_VERSION1.0,
                    pServiceInstance: instance,
                    pRegisterCompletionCallback: Some(done),
                    pQueryContext: Box::into_raw(Box::new(tx)).cast(),
                    ..Default::default()
                });
                let status = DnsServiceRegister(&*request, None);
                if status != 9506 { // DNS_REQUEST_PENDING
                    return Err(format!("Windows could not announce this PC (error {status})"));
                }
                all.0.push(request);
            }
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(0) => {}
                e => return Err(format!("Windows could not announce this PC ({e:?})")),
            }
        }
        Ok(all)
    }
}

unsafe extern "system" fn done(status: u32, context: *const c_void, instance: *const DNS_SERVICE_INSTANCE) {
    unsafe {
        let _ = (*context.cast::<Sender<u32>>()).send(status);
        if !instance.is_null() { DnsServiceFreeInstance(instance) }
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        for r in self.0.drain(..) {
            unsafe { DnsServiceDeRegister(&*r, None); }
            Box::leak(r); // Windows still reads it for a moment
        }
    }
}

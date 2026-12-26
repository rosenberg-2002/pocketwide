//! Finds a paired iPhone on the Wi-Fi network. Uses Windows' own Bonjour search, so no extra
//! service is needed and no firewall question pops up.

use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::NetworkManagement::Dns::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// Gives the address of each iPhone on the network to `each`, for up to `wait` or until it returns
/// true. The name cannot tell whose phone it is: iOS makes up a new one.
pub fn find(wait: Duration, mut each: impl FnMut(SocketAddr) -> bool) {
    let (tx, names) = channel::<String>();
    // The callbacks may still run after a cancel, so what they use is never freed. It is a few
    // bytes per search.
    let context = Box::into_raw(Box::new(tx));
    let request = DNS_SERVICE_BROWSE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1.0,
        InterfaceIndex: 0,
        QueryName: w!("_remotepairing._tcp.local"),
        Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(on_name) },
        pQueryContext: context.cast(),
    };
    let mut cancel = DNS_SERVICE_CANCEL::default();
    let status = unsafe { DnsServiceBrowse(&request, &mut cancel) };
    if status != 9506 { // DNS_REQUEST_PENDING
        crate::scan::note(crate::check::NEARBY, &format!("Windows does not search the network (error {status})"));
    }
    let end = Instant::now() + wait;
    while let Ok(name) = names.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if address(&name).is_some_and(&mut each) { break }
    }
    unsafe { let _ = DnsServiceBrowseCancel(&cancel); }
}

unsafe extern "system" fn on_name(_: u32, context: *const c_void, records: *const DNS_RECORDW) {
    unsafe {
        let tx = &*context.cast::<Sender<String>>();
        let mut at = records;
        while !at.is_null() {
            if (*at).wType == DNS_TYPE_PTR.0 {
                let _ = tx.send((*at).Data.PTR.pNameHost.to_string().unwrap_or_default());
            }
            at = (*at).pNext;
        }
        DnsFree(Some(records.cast()), DnsFreeRecordList);
    }
}

fn address(name: &str) -> Option<SocketAddr> {
    let (tx, rx) = channel::<Option<SocketAddr>>();
    let context = Box::into_raw(Box::new(tx));
    let name = HSTRING::from(name);
    let request = DNS_SERVICE_RESOLVE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1.0,
        InterfaceIndex: 0,
        QueryName: PWSTR(PCWSTR(name.as_ptr()).0 as _),
        pResolveCompletionCallback: Some(on_address),
        pQueryContext: context.cast(),
    };
    let mut cancel = DNS_SERVICE_CANCEL::default();
    unsafe { DnsServiceResolve(&request, &mut cancel) };
    let ip = rx.recv_timeout(Duration::from_secs(3));
    if ip.is_err() {
        unsafe { let _ = DnsServiceResolveCancel(&cancel); }
    }
    ip.ok().flatten()
}

unsafe extern "system" fn on_address(_: u32, context: *const c_void, found: *const DNS_SERVICE_INSTANCE) {
    unsafe {
        let ip = found.as_ref().and_then(|f| {
            let ip = Ipv4Addr::from(f.ip4Address.as_ref()?.to_ne_bytes());
            Some(SocketAddr::from((ip, f.wPort)))
        });
        let _ = (*context.cast::<Sender<Option<SocketAddr>>>()).send(ip);
        if !found.is_null() {
            DnsServiceFreeInstance(found);
        }
    }
}

//! Media Foundation, Windows' own video decoder. Looked up when needed: the N editions of Windows
//! come without it, and an exe that imports it does not even open there.
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::LazyLock;

use windows::Win32::Media::MediaFoundation::{IMFActivate, MFT_REGISTER_TYPE_INFO};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HRESULT, PCSTR, PCWSTR, Result, w};

fn find(dll: PCWSTR, name: &str) -> Result<usize> {
    unsafe {
        let dll = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        Ok(GetProcAddress(dll, PCSTR(name.as_ptr())).ok_or_else(windows::core::Error::from_thread)? as usize)
    }
}

macro_rules! mfplat {
    ($($name:ident($($arg:ident: $t:ty),*);)*) => { $(
        pub unsafe fn $name($($arg: $t),*) -> Result<()> {
            static AT: LazyLock<Result<usize>> = LazyLock::new(|| find(w!("mfplat.dll"), concat!(stringify!($name), "\0")));
            let at = AT.clone()?;
            unsafe { std::mem::transmute::<usize, unsafe extern "system" fn($($t),*) -> HRESULT>(at)($($arg),*).ok() }
        }
    )* };
}

// The last argument of each of these is where the new object goes.
mfplat! {
    MFStartup(version: u32, flags: u32);
    MFTEnumEx(kind: GUID, flags: u32, input: *const MFT_REGISTER_TYPE_INFO, output: *const MFT_REGISTER_TYPE_INFO, list: *mut *mut Option<IMFActivate>, count: *mut u32);
    MFCreateDXGIDeviceManager(token: *mut u32, out: *mut c_void);
    MFCreateMediaType(out: *mut c_void);
    MFCreateMemoryBuffer(size: u32, out: *mut c_void);
    MFCreateSample(out: *mut c_void);
}

/// For the functions above that make something.
pub fn make<T>(f: impl FnOnce(*mut c_void) -> Result<()>) -> Result<T> {
    let mut made: Option<T> = None;
    // An `Option` of a COM pointer is that pointer.
    f((&raw mut made).cast())?;
    made.ok_or_else(|| windows::Win32::Foundation::E_POINTER.into())
}

pub fn missing() -> bool {
    static GONE: LazyLock<bool> = LazyLock::new(|| find(w!("mfplat.dll"), "MFStartup\0").is_err());
    *GONE
}

#[test]
fn a_missing_part_of_windows_is_an_error() {
    assert!(find(w!("mfplat-of-windows-n.dll"), "MFStartup\0").is_err());
    assert!(find(w!("kernel32.dll"), "MFStartup\0").is_err() && find(w!("kernel32.dll"), "GetLastError\0").is_ok());
}

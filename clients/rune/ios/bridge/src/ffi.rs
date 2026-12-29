//! What every call across the C ABI goes through: the error it leaves behind,
//! the strings it takes and gives, and the configuration. Nothing here needs
//! iOS, so its checks are tested on any host.
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::pairing::{Configuration, parse_pairing_invite};
use serde_json::json;

#[cfg(test)]
mod tests;

thread_local! { static ERROR: RefCell<String> = const { RefCell::new(String::new()) }; }

/// Why the last failed call on this thread failed.
pub(super) fn last_error() -> String {
    ERROR.with_borrow(Clone::clone)
}

pub(super) fn set_error(error: String) {
    ERROR.with_borrow_mut(|slot| *slot = error);
}

pub(super) fn attempt<T: Default>(f: impl FnOnce() -> Result<T, String>) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(result)) => result,
        result => {
            let error = match result {
                Ok(Err(error)) => error,
                _ => "The native Phux operation failed.".into(),
            };
            set_error(error);
            T::default()
        }
    }
}

pub(super) fn string(value: serde_json::Value) -> Result<*mut c_char, String> {
    CString::new(value.to_string())
        .map(CString::into_raw)
        .map_err(|e| e.to_string())
}

pub(super) unsafe fn text<'a>(pointer: *const c_char) -> Result<&'a str, String> {
    if pointer.is_null() {
        return Err("Missing native string.".into());
    }
    // SAFETY: Bridge.h requires a borrowed NUL-terminated string for this call.
    let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes();
    if bytes.len() > 1024 * 1024 {
        return Err("Native input exceeds 1 MiB.".into());
    }
    std::str::from_utf8(bytes).map_err(|_| "Native input is not UTF-8.".into())
}

pub(super) unsafe fn parse_configuration(pointer: *const c_char) -> Result<Configuration, String> {
    // Do not echo serde diagnostics: an unknown field name or invalid value
    // may contain the user's ticket or token.
    serde_json::from_str(unsafe { text(pointer)? })
        .map_err(|_| "Invalid native host configuration.".into())
}

/// Only a simulator qualification probe supplies this private output path.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_capture_connection_diagnostics(path: *const c_char) -> bool {
    attempt(|| {
        #[cfg(target_abi = "sim")]
        {
            super::diagnostics::start(std::path::Path::new(unsafe { text(path)? }))?;
            Ok(true)
        }
        #[cfg(not(target_abi = "sim"))]
        {
            let _ = path;
            Err("Connection diagnostics are available only to simulator qualification.".to_owned())
        }
    })
}

/// Simulator fixture only: stop capture and publish its sticky health receipt.
#[unsafe(no_mangle)]
pub extern "C" fn phux_rune_ios_finish_connection_diagnostics() -> bool {
    attempt(|| {
        #[cfg(target_abi = "sim")]
        {
            super::diagnostics::finish()?;
            Ok(true)
        }
        #[cfg(not(target_abi = "sim"))]
        Err("Connection diagnostics are available only to simulator qualification.".to_owned())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_validate(configuration: *const c_char) -> *mut c_char {
    attempt(|| {
        let configuration = unsafe { parse_configuration(configuration)? };
        configuration.validate_connection()?;
        string(json!({"valid":true}))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_pairing_import(invite: *const c_char) -> *mut c_char {
    attempt(|| {
        // Borrowed only for this call; the returned JSON is bridge-owned and
        // released through phux_rune_ios_free, just like validation responses.
        let invite = unsafe { text(invite)? };
        string(parse_pairing_invite(invite)?)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn phux_rune_ios_error() -> *mut c_char {
    attempt(|| string(json!({"error": last_error()})))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_rune_ios_free(pointer: *mut c_char) {
    if !pointer.is_null() {
        // SAFETY: one string returned by this bridge, consumed exactly once.
        unsafe {
            drop(CString::from_raw(pointer));
        }
    }
}

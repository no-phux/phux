//! What every call across the C ABI goes through: the error it leaves behind,
//! the strings it takes and gives, and the configuration. Nothing here needs
//! iOS, so its checks are tested on any host.
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use phux_rune::mobile;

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

/// Both the serde reports and Rune's accessibility tree display as JSON.
pub(super) fn string(value: impl std::fmt::Display) -> Result<*mut c_char, String> {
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

pub(super) unsafe fn parse_configuration(
    pointer: *const c_char,
) -> Result<mobile::Configuration, String> {
    // Do not echo serde diagnostics: an unknown field name or invalid value
    // may contain the user's ticket or token.
    serde_json::from_str(unsafe { text(pointer)? })
        .map_err(|_| "Invalid native host configuration.".into())
}

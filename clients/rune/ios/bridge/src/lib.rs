//! Pairing and transport for the Blood phone. See Bridge.h for ownership.
#![cfg(any(target_os = "ios", test))]

#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
mod diagnostics;
mod ffi;
mod identity;
mod pairing;
mod way;

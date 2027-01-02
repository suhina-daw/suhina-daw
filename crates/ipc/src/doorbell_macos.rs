// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The process-shared operations in `<os/os_sync_wait_on_address.h>` (macOS 14.4).
//! Resolve both functions when the link opens, never from a render or host wait.

use std::ffi::{c_int, c_void};
use std::sync::atomic::AtomicU32;
use std::time::Duration;

type Wait = unsafe extern "C" fn(
    *mut c_void,
    u64,
    usize,
    libc::os_sync_wait_on_address_flags_t,
    libc::os_clockid_t,
    u64,
) -> c_int;
type Wake = unsafe extern "C" fn(*mut c_void, usize, libc::os_sync_wake_by_address_flags_t) -> c_int;

pub(super) struct AddressWait {
    wait: Wait,
    wake: Wake,
}

impl AddressWait {
    pub(super) fn load() -> Option<Self> {
        // SAFETY: both names are static NUL-terminated strings. RTLD_DEFAULT searches
        // loaded images, including libSystem, which stays loaded for the process lifetime.
        let wait = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"os_sync_wait_on_address_with_timeout".as_ptr()) };
        // SAFETY: same lookup and lifetime as for the wait.
        let wake = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"os_sync_wake_by_address_all".as_ptr()) };
        if wait.is_null() || wake.is_null() {
            return None;
        }
        // SAFETY: the non-null symbols have the C signatures above from Apple's header.
        let wait = unsafe { std::mem::transmute::<*mut c_void, Wait>(wait) };
        // SAFETY: the wake symbol is likewise non-null and has the Wake signature.
        let wake = unsafe { std::mem::transmute::<*mut c_void, Wake>(wake) };
        Some(Self { wait, wake })
    }

    pub(super) fn ring(&self, word: &AtomicU32) {
        // SAFETY: the live aligned word, size and shared flag match the wait. There
        // may be no waiter yet, in which case the later comparison sees the change.
        unsafe { (self.wake)(word.as_ptr().cast(), size_of::<u32>(), libc::OS_SYNC_WAKE_BY_ADDRESS_SHARED) };
    }

    /// Return the system error so the caller can distinguish a timeout from a refused wait.
    pub(super) fn sleep(&self, word: &AtomicU32, value: u32, left: Duration) -> Result<(), i32> {
        if left.is_zero() {
            return Err(libc::ETIMEDOUT);
        }
        let ns = u64::try_from(left.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: the aligned four-byte word lives through the call. The kernel checks
        // its value before blocking. Both sides use shared addressing, since the same
        // file may be mapped at different virtual addresses in the two processes.
        let result = unsafe {
            (self.wait)(
                word.as_ptr().cast(),
                u64::from(value),
                size_of::<u32>(),
                libc::OS_SYNC_WAIT_ON_ADDRESS_SHARED,
                libc::OS_CLOCK_MACH_ABSOLUTE_TIME,
                ns,
            )
        };
        if result >= 0 { Ok(()) } else { Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL)) }
    }
}

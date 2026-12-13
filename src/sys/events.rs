// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Named events: how the window nudges the watcher.
use super::ffi::*;

/// Set an event another process created. False when nobody is listening.
pub fn signal(name: &str) -> bool {
    unsafe {
        let h = Handle(OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()));
        h.is_valid() && SetEvent(h.0) != 0
    }
}

/// An auto-reset event this process waits on.
pub fn create(name: &str) -> Handle {
    Handle(unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(name).as_ptr()) })
}

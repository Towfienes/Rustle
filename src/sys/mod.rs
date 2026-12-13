// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Thin wrappers over Windows. Everything that touches the OS lives here,
//! so the decision logic in `engine` stays pure and testable.
pub mod appx;
pub mod browsers;
pub mod claude;
pub mod clean;
pub mod console;
pub mod drives;
pub mod events;
pub mod ffi;
pub mod gpu;
pub mod icons;
pub mod install;
pub mod installed;
pub mod journal;
pub mod memory;
pub mod process;
pub mod scan;
pub mod system;
pub mod tray;
pub mod update;

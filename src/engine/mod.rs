// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Rest and game-mode logic. `units`, `brain`, `games` and `history` are pure and
//! unit-tested; `session` applies their decisions to the system.
pub mod brain;
pub mod clean;
pub mod command;
pub mod disk;
pub mod games;
pub mod history;
pub mod hooks;
pub mod install;
pub mod ram;
pub mod session;
pub mod status;
pub mod treemap;
pub mod units;
pub mod update;

//! Thin wrappers over Windows. Everything that touches the OS lives here,
//! so the decision logic in `engine` stays pure and testable.
pub mod ffi;
pub mod memory;
pub mod process;
pub mod system;
pub mod tray;

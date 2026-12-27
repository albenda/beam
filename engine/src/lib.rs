//! The part of Beam that every app shares: who this device is, who is nearby, and encrypted
//! transfers. The computer app adds a window and the phone page (`main.rs`); the iPhone app
//! adds its own screens (`ios/`, through the `mobile` crate).

pub mod base64_util;
#[cfg(not(target_os = "ios"))]
pub mod bonjour;
pub mod files;
pub mod identity;
pub mod lan_engine;
pub mod net;
pub mod state;
pub mod thumb;

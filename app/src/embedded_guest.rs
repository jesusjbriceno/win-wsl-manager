//! The static Linux guest program (`wwm-guest`), built from `engine/Cargo.toml` by `build.rs`
//! only when the application targets Windows, and carried inside that executable. There is no
//! runtime file to find and no environment variable to point at another copy; non-Windows test
//! builds do not need the musl target.

/// Byte-for-byte image of the static `x86_64-unknown-linux-musl` guest.
pub static GUEST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wwm-guest"));

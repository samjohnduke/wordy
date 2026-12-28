//! wordy-update: how the desktop app replaces itself with a newer release.
//!
//! [`feed`] reads the signed description of the latest release and downloads
//! the build for this machine. [`install`] unpacks it beside the running app,
//! and after the app has quit swaps the two, putting the old one back if the
//! new one does not start. Nothing here knows about projects or windows.

pub mod feed;
pub mod install;

pub use feed::{Asset, Feed, Manifest};
pub use install::{Blocked, Install, Launch};
pub use semver::Version;

/// The version this binary was built as.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is semver")
}

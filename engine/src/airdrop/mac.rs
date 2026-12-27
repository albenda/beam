//! The setting that makes a Mac's own AirDrop look on the ordinary network too. System
//! Settings has no switch for it.

use std::io;

const DOMAIN: &str = "com.apple.NetworkBrowser";
const KEY: &str = "BrowseAllInterfaces";

pub fn shows_network() -> bool {
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", DOMAIN, KEY])
        .output()
        .is_ok_and(|o| o.stdout.starts_with(b"1"))
}

pub async fn show_network(on: bool) -> io::Result<()> {
    let mut defaults = tokio::process::Command::new("/usr/bin/defaults");
    if on {
        defaults.args(["write", DOMAIN, KEY, "-bool", "true"]);
    } else {
        defaults.args(["delete", DOMAIN, KEY]);
    }
    if !defaults.status().await?.success() {
        return Err(io::Error::other("macOS refused the setting"));
    }
    // Both read it once, when they start, and macOS starts them again right away.
    tokio::process::Command::new("/usr/bin/killall")
        .args(["sharingd", "Finder"])
        .status()
        .await?;
    Ok(())
}

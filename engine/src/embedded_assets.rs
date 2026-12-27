//! Compile-time embedded UI & vector/icon assets so `beam-engine(.exe)` works standalone without external folders.

pub const DESKTOP_HTML: &[u8] = include_bytes!("../../ui/desktop.html");
pub const MOBILE_HTML: &[u8] = include_bytes!("../../ui/mobile.html");
pub const BEAM_SVG: &[u8] = include_bytes!("../../assets/beam.svg");
pub const QRCODE_JS: &[u8] = include_bytes!("../../assets/qrcode.min.js");

pub fn get_device_asset(fname: &str) -> Option<(&'static str, &'static [u8])> {
    let png: &[u8] = match fname {
        "desktop.png" => include_bytes!("../../assets/devices/desktop.png"),
        "ipad.png" => include_bytes!("../../assets/devices/ipad.png"),
        "iphone.png" => include_bytes!("../../assets/devices/iphone.png"),
        "mac.png" => include_bytes!("../../assets/devices/mac.png"),
        "macbook.png" => include_bytes!("../../assets/devices/macbook.png"),
        _ => return None,
    };
    Some(("image/png", png))
}

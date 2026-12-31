//! Compile-time embedded UI & vector/icon assets so `beam-engine(.exe)` works standalone without external folders.

pub const DESKTOP_HTML: &[u8] = include_bytes!("../../ui/desktop.html");
pub const MOBILE_HTML: &[u8] = include_bytes!("../../ui/mobile.html");
pub const BEAM_SVG: &[u8] = include_bytes!("../../assets/beam.svg");
pub const GLASS_JS: &[u8] = include_bytes!("../../ui/glass.js");
pub const QRCODE_JS: &[u8] = include_bytes!("../../assets/qrcode.min.js");

pub fn get_device_asset(fname: &str) -> Option<(&'static str, &'static [u8])> {
    let webp: &[u8] = match fname {
        // The icon as a picture: some windows draw the mask inside beam.svg in coarse pixels.
        "beam.webp" => include_bytes!("../../assets/devices/beam.webp"),
        "desktop.webp" => include_bytes!("../../assets/devices/desktop.webp"),
        "ipad.webp" => include_bytes!("../../assets/devices/ipad.webp"),
        "iphone.webp" => include_bytes!("../../assets/devices/iphone.webp"),
        "mac.webp" => include_bytes!("../../assets/devices/mac.webp"),
        "macbook.webp" => include_bytes!("../../assets/devices/macbook.webp"),
        _ => return None,
    };
    Some(("image/webp", webp))
}

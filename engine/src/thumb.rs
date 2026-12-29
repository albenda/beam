//! Fast thumbnail generator for photos and videos (outbound FileIcon & UI history previews).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::base64_util;

/// ffmpeg, if this computer has it, limited to reading the one file it is given.
fn ffmpeg() -> Option<Command> {
    let beside_us = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let mut c = Command::new(find_program("ffmpeg", &std::env::var_os("PATH")?, &beside_us)?);
    c.args(["-nostdin", "-protocol_whitelist", "file"]);
    Some(c)
}

/// Looks a program up in PATH, but never in `not_in`. Windows on its own looks in the folder
/// of the running program first, and for the portable version that is where received files go.
fn find_program(name: &str, path: &OsStr, not_in: &Path) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let real = |p: &Path| p.canonicalize().ok();
    std::env::split_paths(path)
        .filter(|d| d.is_absolute() && real(d) != real(not_in))
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

/// Generates a 256x256 JPEG thumbnail bytes for an image or video path.
pub async fn make_jpeg_thumbnail(path: &Path) -> Option<Vec<u8>> {
    // An iPhone app can't run other programs, and draws its own previews.
    if cfg!(target_os = "ios") {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let is_video = matches!(ext.as_str(), "mov" | "mp4" | "m4v" | "mkv" | "webm" | "avi");
    let is_image = matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "heic" | "heif"
    );

    if !is_video && !is_image {
        return None;
    }

    let path_buf = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if is_video {
            // Try ffmpeg single-frame fast grab at 0.2s -> 256px JPEG on stdout
            let out = ffmpeg()?
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-ss",
                    "0.1",
                    "-i",
                ])
                .arg(&path_buf)
                .args([
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale='min(280,iw)':-2",
                    "-f",
                    "image2pipe",
                    "-vcodec",
                    "mjpeg",
                    "-q:v",
                    "5",
                    "pipe:1",
                ])
                .output()
                .ok()?;
            if out.status.success() && out.stdout.starts_with(&[0xFF, 0xD8]) {
                return Some(out.stdout);
            }
            return None;
        }

        #[cfg(target_os = "linux")]
        {
            // Image thumbnail via GdkPixbuf (fast C library on Linux)
            let py = r#"
import sys, gi
gi.require_version('GdkPixbuf', '2.0')
from gi.repository import GdkPixbuf
pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(sys.argv[1], 280, 280, True)
pb = pb.apply_embedded_orientation() or pb
ok, buf = pb.save_to_bufferv('jpeg', ['quality'], ['84'])
if ok:
    sys.stdout.buffer.write(buf)
"#;
            if let Ok(out) = Command::new("/usr/bin/python3")
                .arg("-c")
                .arg(py)
                .arg(&path_buf)
                .output()
                && out.status.success()
                && out.stdout.starts_with(&[0xFF, 0xD8])
            {
                return Some(out.stdout);
            }
        }

        if let Some(mut ffmpeg) = ffmpeg()
            && let Ok(out) = ffmpeg
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&path_buf)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(280,iw)':-2",
                "-f",
                "image2pipe",
                "-vcodec",
                "mjpeg",
                "-q:v",
                "5",
                "pipe:1",
            ])
            .output()
            && out.status.success()
            && out.stdout.starts_with(&[0xFF, 0xD8])
        {
            return Some(out.stdout);
        }

        // Cross-platform fallback (e.g. Windows without ffmpeg): read compact JPEG/PNG/WebP directly
        if let Ok(meta) = std::fs::metadata(&path_buf)
            && meta.len() <= 2 * 1024 * 1024
            && matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
        {
            return std::fs::read(&path_buf).ok();
        }
        None
    })
    .await
    .ok()
    .flatten()
}

pub async fn make_data_uri(path: &Path) -> Option<String> {
    let bytes = make_jpeg_thumbnail(path).await?;
    Some(format!("data:image/jpeg;base64,{}", base64_util::encode(&bytes)))
}

#[allow(dead_code)]
pub fn bytes_to_data_uri(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 8 {
        return None;
    }
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") {
        "image/webp"
    } else {
        "image/jpeg"
    };
    Some(format!("data:{mime};base64,{}", base64_util::encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_beside_us_is_never_used() {
        let (ours, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = format!("tool{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(ours.path().join(&file), b"received").unwrap();
        let path = std::env::join_paths([Path::new("."), ours.path(), theirs.path()]).unwrap();
        assert_eq!(find_program("tool", &path, ours.path()), None);
        std::fs::write(theirs.path().join(&file), b"installed").unwrap();
        assert_eq!(find_program("tool", &path, ours.path()), Some(theirs.path().join(&file)));
    }
}

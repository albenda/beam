//! Writing received files safely: clean names, no overwriting, no half-finished files.

use std::io;
use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt;

use crate::state::random_hex;

const MAX_NAME_BYTES: usize = 200;

/// Turns a name from the network into one plain file name that is valid on every system.
pub fn safe_name(raw: &str) -> String {
    // Both separators count on every system: a Windows sender may talk to a Linux one.
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name: String = last
        .chars()
        .filter(|c| !c.is_control() && !is_direction_override(*c))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    // Windows drops trailing dots and spaces, which would change what the name refers to.
    name = name.trim().trim_end_matches(['.', ' ']).to_string();
    // A leading dot would hide the file, or overwrite a shell's settings file.
    if name.starts_with('.') {
        name.insert(0, '_');
    }
    if is_reserved_on_windows(&name) {
        name.insert(0, '_');
    }
    if name.is_empty() {
        return "received-file".into();
    }
    if name.len() > MAX_NAME_BYTES {
        let (stem, ext) = split_ext(&name);
        let ext = if ext.len() > 20 { "" } else { ext };
        let mut cut = MAX_NAME_BYTES - ext.len();
        while !stem.is_char_boundary(cut.min(stem.len())) {
            cut -= 1;
        }
        name = format!("{}{ext}", &stem[..cut.min(stem.len())]);
    }
    name
}

/// A name from the network as the person may see it, folders included: what is on screen
/// before the answer must be what gets saved after it.
pub fn shown_name(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control() && !is_direction_override(*c)).collect()
}

/// Characters that make "photo\u{202e}gpj.exe" look like "photoexe.jpg".
fn is_direction_override(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn is_reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

fn numbered(name: &str, attempt: u32) -> String {
    if attempt < 2 {
        return name.to_string();
    }
    let (stem, ext) = split_ext(name);
    format!("{stem} ({attempt}){ext}")
}

/// Makes a new folder called `name`, or "name (2)" and so on if that is taken.
pub fn create_unique_dir(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let name = safe_name(name);
    for attempt in 1..10_000 {
        let candidate = parent.join(numbered(&name, attempt));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name"))
}

/// A file being received. It is written under a temporary name and gets its real one only
/// when it is complete; dropping it before that removes every trace.
pub struct PartFile {
    file: Option<tokio::fs::File>,
    part: PathBuf,
    dest: PathBuf,
    finished: bool,
}

impl PartFile {
    pub async fn create(dir: &Path, raw_name: &str) -> io::Result<Self> {
        let name = safe_name(raw_name);
        for attempt in 1..10_000 {
            let dest = dir.join(numbered(&name, attempt));
            // `create_new` claims the name in one step, and never follows a link.
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&dest) {
                Ok(_) => {
                    let part = dir.join(format!(".beam-{}.part", random_hex(8)));
                    let file = tokio::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&part)
                        .await;
                    let file = match file {
                        Ok(f) => f,
                        Err(e) => {
                            let _ = std::fs::remove_file(&dest);
                            return Err(e);
                        }
                    };
                    return Ok(Self { file: Some(file), part, dest, finished: false });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("no free name"))
    }

    pub async fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        match &mut self.file {
            Some(f) => f.write_all(data).await,
            None => Err(io::Error::other("already closed")),
        }
    }

    pub async fn finish(mut self) -> io::Result<PathBuf> {
        if let Some(mut f) = self.file.take() {
            f.flush().await?;
            // Close it for real: Windows cannot rename an open file.
            drop(f.into_std().await);
        }
        rename_when_free(&self.part, &self.dest).await?;
        self.finished = true;
        mark_from_network(&self.dest);
        Ok(self.dest.clone())
    }
}

/// On Windows an antivirus often opens a new file for a moment, and until it lets go the file
/// cannot be renamed. Waits for that a little, so that a file that arrived whole isn't lost.
async fn rename_when_free(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = if cfg!(windows) { 40 } else { 0 };
    loop {
        match tokio::fs::rename(from, to).await {
            // 32 is "in use by another program".
            Err(e) if tries > 0 && (e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32)) => {
                tries -= 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            done => return done,
        }
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.finished {
            // Windows cannot delete an open file. Nothing is being written at this point.
            if let Some(f) = self.file.take()
                && let Ok(std_file) = f.try_into_std()
            {
                drop(std_file);
            }
            let _ = std::fs::remove_file(&self.part);
            let _ = std::fs::remove_file(&self.dest);
        }
    }
}

/// Tells the system that the file came from another computer, so that Windows SmartScreen
/// and macOS Gatekeeper check programs before they run, as they do for browser downloads.
pub fn mark_from_network(path: &Path) {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(target_os = "macos")]
    {
        let secs = crate::state::now_ms() / 1000;
        let _ = xattr::set(path, "com.apple.quarantine", format!("0081;{secs:08x};Beam;").as_bytes());
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = path;
}

/// The same for everything inside a folder. Links are left alone.
pub fn mark_all_from_network(path: &Path) {
    let Ok(kind) = std::fs::symlink_metadata(path) else { return };
    if kind.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            mark_all_from_network(&entry.path());
        }
    } else if kind.is_file() {
        mark_from_network(path);
    }
}

/// How much more fits on the disk of `dir`, where the system can tell.
pub fn free_space(dir: &Path) -> Option<u64> {
    // Lets a test fill the disk without filling it.
    #[cfg(debug_assertions)]
    if let Some(n) = std::env::var("BEAM_FREE_SPACE").ok().and_then(|n| n.parse().ok()) {
        return Some(n);
    }
    fs4::available_space(dir).ok()
}

/// Files that run code when opened. Beam shows them in their folder instead of running them.
pub fn runs_code(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "exe" | "com" | "bat" | "cmd" | "scr" | "pif" | "msi" | "msix" | "appx" | "msc" | "cpl"
            | "ps1" | "psm1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "wsh" | "hta" | "reg"
            | "lnk" | "url" | "application" | "appref-ms" | "jar" | "chm" | "dll" | "sys"
            | "iso" | "img" | "vhd" | "vhdx" | "desktop" | "sh" | "bash" | "run" | "appimage"
            | "deb" | "rpm" | "app" | "command" | "tool" | "terminal" | "workflow" | "scpt"
            | "applescript" | "pkg" | "mpkg" | "dmg" | "webloc" | "inetloc" | "fileloc" | "py"
    )
}

/// One file to send, with its place inside the folder it came from.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub path: PathBuf,
    /// "photo.jpg", or "Holiday/day 1/photo.jpg" for a file inside a chosen folder.
    pub name: String,
    pub size: u64,
}

/// Expands files and folders into a flat list. Links are skipped, so a folder can never
/// pull in something from outside it.
pub fn collect(paths: &[PathBuf]) -> io::Result<Vec<Outgoing>> {
    fn walk(path: &Path, name: String, out: &mut Vec<Outgoing>) -> io::Result<()> {
        if out.len() >= 20_000 {
            return Err(io::Error::other("too_many_files"));
        }
        let meta = std::fs::symlink_metadata(path)?;
        if meta.is_dir() {
            let mut entries: Vec<_> = std::fs::read_dir(path)?.collect::<Result<_, _>>()?;
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let child = format!("{name}/{}", e.file_name().to_string_lossy());
                walk(&e.path(), child, out)?;
            }
        } else if meta.is_file() {
            out.push(Outgoing { path: path.to_path_buf(), name, size: meta.len() });
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in paths {
        // A link the person picked themselves is followed; links found inside are not.
        let real = std::fs::canonicalize(p)?;
        let name = p
            .file_name()
            .or(real.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        walk(&real, name, &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_leave_the_folder() {
        for (raw, want) in [
            ("../../etc/passwd", "passwd"),
            ("..\\..\\Windows\\win.ini", "win.ini"),
            ("C:\\x\\evil.dll", "evil.dll"),
            ("..", "received-file"),
            ("", "received-file"),
            ("a/", "received-file"),
            (".bashrc", "_.bashrc"),
            ("notes.txt:hidden", "notes.txt_hidden"),
            ("NUL", "_NUL"),
            ("com1.txt", "_com1.txt"),
            ("name. . ", "name"),
            ("a\r\nb.txt", "ab.txt"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("תמונה מהטיול.jpg", "תמונה מהטיול.jpg"),
        ] {
            assert_eq!(safe_name(raw), want, "{raw:?}");
        }
        let long = safe_name(&format!("{}.mov", "ש".repeat(300)));
        assert!(long.len() <= MAX_NAME_BYTES && long.ends_with(".mov"), "{}", long.len());
    }

    #[test]
    fn the_question_shows_the_name_that_is_saved() {
        assert_eq!(shown_name("Trip/photo\u{202e}gpj.exe"), "Trip/photogpj.exe");
        assert_eq!(shown_name("תמונה.jpg"), "תמונה.jpg");
    }

    #[tokio::test]
    async fn existing_files_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"mine").unwrap();
        let mut p = PartFile::create(dir.path(), "a.txt").await.unwrap();
        p.write_all(b"new").await.unwrap();
        let got = p.finish().await.unwrap();
        assert_eq!(got.file_name().unwrap(), "a (2).txt");
        assert_eq!(std::fs::read(got).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"mine");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_that_an_antivirus_is_reading_is_not_lost() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut f = PartFile::create(dir.path(), "a.txt").await.unwrap();
        f.write_all(b"hello").await.unwrap();
        // 3 lets others read and write, but not rename.
        let reader = std::fs::OpenOptions::new().read(true).share_mode(3).open(&f.part).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(reader);
        });
        assert_eq!(std::fs::read(f.finish().await.unwrap()).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn an_interrupted_file_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = PartFile::create(dir.path(), "a.txt").await.unwrap();
        p.write_all(b"half").await.unwrap();
        drop(p);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_planted_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("outside");
        std::os::unix::fs::symlink(&target, dir.path().join("a.txt")).unwrap();
        let mut p = PartFile::create(dir.path(), "a.txt").await.unwrap();
        p.write_all(b"x").await.unwrap();
        assert_eq!(p.finish().await.unwrap().file_name().unwrap(), "a (2).txt");
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_keeps_its_shape_and_skips_links() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("Trip");
        std::fs::create_dir_all(top.join("day 1")).unwrap();
        std::fs::write(top.join("day 1/a.jpg"), b"12").unwrap();
        std::fs::write(top.join("b.txt"), b"1").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", top.join("leak")).unwrap();
        let names: Vec<_> = collect(&[top]).unwrap().into_iter().map(|f| (f.name, f.size)).collect();
        assert_eq!(names, [("Trip/b.txt".into(), 1), ("Trip/day 1/a.jpg".into(), 2)]);
    }

    #[test]
    fn programs_are_not_opened() {
        assert!(runs_code(Path::new("a.EXE")));
        assert!(runs_code(Path::new("a.desktop")));
        assert!(!runs_code(Path::new("a.mov")));
    }
}

//! Asks for a folder with the system's own dialog. The Mac and Linux windows do that
//! themselves; this is for the window in Edge, which can't tell where a folder is.

use std::path::{Path, PathBuf};
#[cfg(any(windows, target_os = "linux"))]
use std::process::Command;

/// The chosen folder, or `None` if the person changed their mind. Waits for the answer.
pub fn folder(lang: &str, now: &Path) -> Result<Option<PathBuf>, String> {
    let title = if lang == "he" { "התיקייה לקבצים שמגיעים" } else { "Folder for received files" };
    let out = dialog(title, now).ok_or("no_chooser")?;
    let path = out.trim_end_matches(['\r', '\n']);
    Ok((!path.is_empty()).then(|| PathBuf::from(path)))
}

#[cfg(windows)]
fn dialog(title: &str, now: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    // By its full path: Windows would first look beside Beam, where received files may be.
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let shell = PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    // The empty form in front keeps the dialog from opening behind Beam's window. The answer
    // comes back in UTF-8, or a folder with a Hebrew name would arrive as question marks.
    let script = "Add-Type -AssemblyName System.Windows.Forms; \
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; \
        $front = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true; ShowInTaskbar = $false; Opacity = 0; StartPosition = 'CenterScreen' }; \
        $front.Show(); $front.Activate(); \
        $d = New-Object System.Windows.Forms.FolderBrowserDialog -Property @{ Description = $env:BEAM_TITLE; SelectedPath = $env:BEAM_NOW; ShowNewFolderButton = $true }; \
        if ($d.ShowDialog($front) -eq 'OK') { [Console]::Out.Write($d.SelectedPath) }; $front.Close()";
    let out = Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", script])
        .env("BEAM_TITLE", title)
        .env("BEAM_NOW", now)
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "linux")]
fn dialog(title: &str, now: &Path) -> Option<String> {
    let now = format!("{}/", now.display());
    let ways: [&[&str]; 2] = [
        &["zenity", "--file-selection", "--directory", "--title", title, "--filename", &now],
        &["kdialog", "--title", title, "--getexistingdirectory", &now],
    ];
    // Leaving the dialog without an answer is an answer too: nothing on the output.
    ways.iter()
        .find_map(|way| Command::new(way[0]).args(&way[1..]).output().ok())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn dialog(_title: &str, _now: &Path) -> Option<String> {
    None
}

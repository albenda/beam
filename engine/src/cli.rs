//! Beam in the terminal: sends through the copy of Beam that is already running, with the same
//! devices, trust and six digits as its window. If none is running, one is started for this.

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http_server::{QUICK, Running};
use crate::state::SharedState;

const HELP: &str = "\
Beam in the terminal

  beam send --to NAME FILE...       files and folders
  beam send --to NAME --text TEXT   a text, shown there with a Copy button
  beam send --to NAME --clipboard   the text in this computer's clipboard
  beam send --to NAME -             a text from another command: date | beam send --to NAME -
  beam send --to NAME https://...   a link
  beam last                         prints the last text that arrived
  beam devices                      who is nearby
  beam add ADDRESS                  finds a computer that doesn't show up by itself
  beam remove ADDRESS               forgets that address
  beam mcp                          for AI agents, such as Claude Code, which start it themselves

NAME is what Beam shows, in capital or small letters, or its beginning. It can also be an address,
such as 192.168.1.20. With one device nearby, --to can be left out.
";

/// How long a device that is already there may take to show up.
pub const SEARCH_TIME: Duration = Duration::from_secs(7);

/// Whether the program was started as a command and not as the engine.
pub fn is_command(args: &[String]) -> bool {
    matches!(
        args.get(1).map(String::as_str),
        Some("send" | "devices" | "last" | "add" | "remove" | "mcp" | "help" | "--help" | "-h")
    )
}

/// Runs one command and returns the program's exit code.
pub async fn run(args: &[String]) -> i32 {
    if args[1] == "mcp" {
        return crate::mcp::run().await;
    }
    match command(args).await {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

async fn command(args: &[String]) -> Result<(), String> {
    let rest = &args[2..];
    match (args[1].as_str(), rest) {
        ("send", _) => {
            let job = Job::read(rest)?;
            send(&Engine::get().await?, job).await
        }
        ("devices", []) => {
            devices(&Engine::get().await?).await
        }
        ("last", []) => last().await,
        ("add", [address]) => {
            let found = add(&Engine::get().await?, address).await?;
            println!("Found {}. Beam keeps looking for it there.", shown(&found, "name"));
            Ok(())
        }
        ("remove", [address]) => {
            let engine = Engine::get().await?;
            engine.act(json!({ "action": "remove_address", "address": address })).await.map(|_| ())
        }
        ("help" | "--help" | "-h", _) => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!("I don't know that command.\n\n{HELP}")),
    }
}

/// Marks an engine that a command started, so that it closes by itself.
pub const HELPER: &str = "--for-command";

/// Closes an engine that was started for a command, once no command needs it. The one who
/// started it can't do that: another may have joined, or it may have been stopped.
pub async fn quit_when_idle(state: SharedState) {
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        // A window opened meanwhile, so from now on this is an engine like any other.
        if state.events_tx.receiver_count() > 0 {
            return;
        }
        let quiet = {
            let s = state.lock();
            s.open_requests == 0 && s.last_request.elapsed() > Duration::from_secs(3)
        };
        if quiet && !state.busy() {
            state.quit.notify_one();
            return;
        }
    }
}

/// The running engine, or one started for this command alone.
pub struct Engine {
    pub api: Running,
    pub ours: bool,
}

impl Engine {
    pub async fn get() -> Result<Self, String> {
        if let Some(api) = Running::find().await {
            return Self { api, ours: false }.of_this_version();
        }
        Command::new(own_path().ok_or("Beam did not start.")?)
            .args(["--headless", HELPER])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Beam did not start: {e}"))?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(8) {
            if let Some(api) = Running::find().await {
                return Self { api, ours: true }.of_this_version();
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        Err("Beam did not start.".into())
    }

    fn of_this_version(self) -> Result<Self, String> {
        if self.api.version == env!("CARGO_PKG_VERSION") {
            return Ok(self);
        }
        Err(format!(
            "Beam {} is still running, and this is {}. Quit Beam, open it again, and try once more.",
            self.api.version,
            env!("CARGO_PKG_VERSION")
        ))
    }

    pub async fn state(&self) -> Result<Value, String> {
        let gone = || "Beam stopped running.".to_string();
        let (_, body) = self.api.ask("GET", "/api/state", "", QUICK).await.ok_or_else(gone)?;
        serde_json::from_slice(&body).map_err(|_| gone())
    }

    pub async fn act(&self, action: Value) -> Result<String, String> {
        let within = Duration::from_secs(20);
        let answer = self.api.ask("POST", "/api/action", &action.to_string(), within).await;
        let (_, body) = answer.ok_or("Beam did not answer.")?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| "Beam did not answer.")?;
        if v["ok"] == true {
            Ok(v["message"].as_str().unwrap_or_default().into())
        } else {
            Err(explain(v["error"].as_str().unwrap_or_default()))
        }
    }
}

/// Where this program lies. Asked once, at the start: after an update, the system no longer
/// knows it for a program that is still running.
pub fn own_path() -> Option<&'static PathBuf> {
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::current_exe().ok()).as_ref()
}

#[derive(Default)]
struct Job {
    to: Option<String>,
    paths: Vec<PathBuf>,
    urls: Vec<String>,
    text: Option<String>,
}

impl Job {
    fn read(args: &[String]) -> Result<Self, String> {
        let mut job = Self::default();
        let mut texts = Vec::new();
        let mut plain = false; // after "--", everything is a file
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs something after it."));
            match arg.as_str() {
                "--to" | "-t" if !plain => {
                    let name = value()?;
                    // An unset variable in a script must not mean "whoever is here".
                    if name.trim().is_empty() {
                        return Err("--to needs a name.".into());
                    }
                    job.to = Some(name);
                }
                "--text" if !plain => texts.push(match value()? {
                    t if t == "-" => read_stdin()?,
                    t => t,
                }),
                "--clipboard" | "-c" if !plain => texts.push(clipboard()?),
                "-" if !plain => texts.push(read_stdin()?),
                "--" if !plain => plain = true,
                a if !plain && a.starts_with("--") => return Err(format!("I don't know {a}.\n\n{HELP}")),
                a if !plain && (a.starts_with("https://") || a.starts_with("http://")) => job.urls.push(a.into()),
                a => {
                    let path = std::path::absolute(a).map_err(|e| format!("{a}: {e}"))?;
                    if !path.exists() {
                        return Err(format!("There is no file called {a}. To send words, use --text \"...\""));
                    }
                    job.paths.push(path);
                }
            }
        }
        let kinds = usize::from(!job.paths.is_empty()) + usize::from(!job.urls.is_empty()) + texts.len();
        if kinds == 0 {
            return Err(format!("What should be sent?\n\n{HELP}"));
        }
        if kinds > 1 {
            return Err("Files, links and a text go separately, one kind at a time.".into());
        }
        job.text = texts.pop();
        if job.text.as_ref().is_some_and(|t| t.trim().is_empty()) {
            return Err("The text is empty.".into());
        }
        // The engine reads a request of up to 8 MB, in which a letter may take six bytes.
        if job.text.as_ref().is_some_and(|t| t.len() > MAX_INPUT) {
            return Err("That is too long for a text. Save it as a file and send the file.".into());
        }
        Ok(job)
    }
}

const MAX_INPUT: usize = 1 << 20;

fn read_stdin() -> Result<String, String> {
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        eprintln!("Write the text, then press Ctrl+D on a new line.");
    }
    let mut bytes = Vec::new();
    stdin.by_ref().take(MAX_INPUT as u64 + 2).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    one_text(bytes)
}

/// The last line break belongs to the command that printed the text, not to the text.
fn one_text(bytes: Vec<u8>) -> Result<String, String> {
    let mut text = match String::from_utf8(bytes) {
        Ok(t) => t,
        // Cut in the middle of a letter, by the limit above.
        Err(e) if e.as_bytes().len() > MAX_INPUT => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        Err(_) => return Err("That isn't text. Save it as a file and send the file.".into()),
    };
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Ok(text)
}

fn clipboard() -> Result<String, String> {
    let ways: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["/usr/bin/pbpaste"]]
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        &[&["wl-paste", "--no-newline", "--type", "text"], &["xclip", "-o", "-selection", "clipboard"]]
    } else {
        &[&["xclip", "-o", "-selection", "clipboard"], &["xsel", "--output", "--clipboard"]]
    };
    let mut found = false;
    for way in ways {
        // Without this, pbpaste turns Hebrew into question marks in some terminals.
        let out = Command::new(way[0]).args(&way[1..]).env("LC_CTYPE", "UTF-8").stderr(Stdio::null()).output();
        let Ok(out) = out else { continue };
        found = true;
        if out.status.success() && !out.stdout.is_empty() {
            return one_text(out.stdout);
        }
    }
    Err(if found {
        "There is no text in the clipboard.".into()
    } else {
        "The clipboard can't be read here. Install wl-clipboard or xclip.".to_string()
    })
}

/// A name from another computer. The engine already removed control characters from it.
pub fn shown(v: &Value, field: &str) -> String {
    v[field].as_str().unwrap_or_default().to_string()
}

pub fn list<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map(Vec::as_slice).unwrap_or_default()
}

enum Match<'a> {
    Whole(&'a Value),
    Beginning(&'a Value),
    None,
    Many,
}

/// A whole name wins over the beginning of another one.
fn pick<'a>(peers: &'a [Value], wanted: &str) -> Match<'a> {
    let wanted = wanted.trim().to_lowercase();
    let name = |p: &Value| shown(p, "name").to_lowercase();
    let whole: Vec<_> = peers.iter().filter(|p| name(p) == wanted).collect();
    let begin: Vec<_> = peers.iter().filter(|p| name(p).starts_with(&wanted)).collect();
    match (whole.as_slice(), begin.as_slice()) {
        ([one], _) => Match::Whole(one),
        ([], [one]) => Match::Beginning(one),
        ([], []) => Match::None,
        _ => Match::Many,
    }
}

fn names(peers: &[Value]) -> String {
    if peers.is_empty() {
        return "No device is nearby.".into();
    }
    format!("Nearby: {}.", peers.iter().map(|p| shown(p, "name")).collect::<Vec<_>>().join(", "))
}

fn is_ip(name: &str) -> bool {
    name.split(':').next().is_some_and(|host| host.parse::<std::net::Ipv4Addr>().is_ok())
}

async fn find(engine: &Engine, to: Option<&str>) -> Result<Value, String> {
    let started = Instant::now();
    loop {
        let state = engine.state().await?;
        let peers = list(&state, "peers");
        let waited = started.elapsed() >= SEARCH_TIME;
        // Right after a start, "mac" may fit a MacBook that showed up before the Mac did.
        let settled = !engine.ours || started.elapsed() > Duration::from_secs(4);
        match to {
            Some(name) => match pick(peers, name) {
                Match::Whole(p) => return Ok(p.clone()),
                Match::Beginning(p) if settled => return Ok(p.clone()),
                Match::Many if settled => {
                    return Err(format!("More than one device fits \"{name}\". {}", names(peers)));
                }
                Match::Beginning(_) | Match::Many => {}
                Match::None if is_ip(name) => return add(engine, name).await,
                Match::None if waited && name.contains('.') && !name.contains(' ') => return add(engine, name).await,
                Match::None if waited => return Err(format!("\"{name}\" is not here. {}", names(peers))),
                Match::None => {}
            },
            // Others may still be about to show up, so one device counts only after a moment.
            None if settled => match peers {
                [one] => return Ok(one.clone()),
                [] if waited => return Err(names(peers)),
                [] => {}
                _ => return Err(format!("Say to whom, with --to. {}", names(peers))),
            },
            None => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

async fn add(engine: &Engine, address: &str) -> Result<Value, String> {
    let id = engine.act(json!({ "action": "add_address", "address": address })).await?;
    let state = engine.state().await?;
    list(&state, "peers").iter().find(|p| p["id"] == id.as_str()).cloned().ok_or_else(|| explain("peer_gone"))
}

async fn devices(engine: &Engine) -> Result<(), String> {
    if engine.ours {
        // Others need a moment to show up. Asking meanwhile keeps the engine from closing.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(4) {
            tokio::time::sleep(Duration::from_millis(500)).await;
            engine.state().await?;
        }
    }
    let state = engine.state().await?;
    let peers = list(&state, "peers");
    if peers.is_empty() {
        eprintln!("{}", names(peers));
    }
    for p in peers {
        println!("{}{}", shown(p, "name"), if p["trusted"] == true { "  (trusted)" } else { "" });
    }
    Ok(())
}

async fn last() -> Result<(), String> {
    // Texts live only as long as Beam runs, so there is no point in starting it.
    let api = Running::find()
        .await
        .filter(|api| api.version == env!("CARGO_PKG_VERSION"))
        .ok_or("Beam is not running, and it keeps texts only while it runs.")?;
    let engine = Engine { api, ours: false };
    let state = engine.state().await?;
    let entry = list(&state, "history")
        .iter()
        .find(|h| h["direction"] == "receive" && h["text"].is_object() && h["agent"] != true)
        .ok_or("No text has arrived since Beam started.")?;
    let path = format!("/api/text?id={}", shown(entry, "id"));
    let (status, text) = engine.api.ask("GET", &path, "", QUICK).await.ok_or("Beam did not answer.")?;
    if status != 200 {
        return Err("That text is no longer there.".into());
    }
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&text);
    if out.is_terminal() && !text.ends_with(b"\n") {
        let _ = out.write_all(b"\n");
    }
    Ok(())
}

/// Asks in the terminal whether the digits match, also when the text came through a pipe.
/// `None` where there is no terminal to ask in.
fn ask_about_digits() -> Option<tokio::sync::oneshot::Receiver<bool>> {
    let mut input: Box<dyn Read + Send> = if std::io::stdin().is_terminal() {
        Box::new(std::io::stdin())
    } else if cfg!(unix) {
        Box::new(std::fs::File::open("/dev/tty").ok()?)
    } else {
        return None;
    };
    eprint!("Does the other screen show the same digits? [y/N] ");
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = Vec::new();
        let mut byte = [0];
        while matches!(input.read(&mut byte), Ok(1)) && byte[0] != b'\n' && line.len() < 100 {
            line.push(byte[0]);
        }
        let _ = tx.send(is_yes(&String::from_utf8_lossy(&line)));
    });
    Some(rx)
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes" | "כ" | "כן")
}

async fn send(engine: &Engine, job: Job) -> Result<(), String> {
    let peer = find(engine, job.to.as_deref()).await?;
    let name = shown(&peer, "name");
    let id = engine
        .act(json!({
            "action": "send", "peer_id": peer["id"], "paths": job.paths, "urls": job.urls, "text": job.text,
        }))
        .await?;

    let live = std::io::stderr().is_terminal();
    let mut told_code = false;
    let mut progress = false;
    let mut answer = None;
    eprintln!("Waiting for {name} to accept…");
    loop {
        let state = engine.state().await?;
        let Some(t) = list(&state, "transfers").iter().find(|t| t["id"] == id.as_str()) else {
            return Err("The transfer is no longer there.".into());
        };
        if !told_code && let Some(code) = t["code"].as_str().filter(|c| c.len() == 6 && c.is_ascii()) {
            told_code = true;
            eprintln!("Digits to compare: {} {}", &code[..3], &code[3..]);
            if t["needs_confirm"] == true {
                answer = ask_about_digits();
                if answer.is_none() {
                    eprintln!("Nothing is sent before you say in Beam's window that the other screen shows them too.");
                }
            }
        }
        if progress && t["status"] != "transferring" {
            eprint!("\r\x1b[K");
        }
        match t["status"].as_str().unwrap_or_default() {
            "completed" => {
                if t["as_file"] == true {
                    println!("Sent to {name}, as a text file.");
                } else {
                    println!("Sent to {name}.");
                }
                return Ok(());
            }
            "declined" => return Err(format!("{name} declined.")),
            "cancelled" => return Err("Cancelled.".into()),
            "failed" => return Err(explain(t["error"].as_str().unwrap_or_default())),
            "transferring" if live && t["bytes_total"].as_u64().unwrap_or(0) > 1 << 20 => {
                let (done, all) = (t["bytes_done"].as_f64().unwrap_or(0.0), t["bytes_total"].as_f64().unwrap_or(1.0));
                let speed = t["speed_bps"].as_f64().unwrap_or(0.0) / (1 << 20) as f64;
                let speed = if speed > 0.0 { format!("  {speed:.1} MB/s") } else { String::new() };
                eprint!("\r\x1b[K{:.0}%{speed}", done / all * 100.0);
                progress = true;
            }
            _ => {}
        }
        let answered = async {
            match &mut answer {
                Some(a) => a.await.unwrap_or(false),
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(120)) => {}
            same = answered => {
                answer = None;
                let action = if same { "confirm_send" } else { "cancel_transfer" };
                // The window may have answered first; the next look at the transfer tells.
                let _ = engine.act(json!({ "action": action, "id": id })).await;
            }
            _ = tokio::signal::ctrl_c() => {
                let _ = engine.act(json!({ "action": "cancel_transfer", "id": id })).await;
            }
        }
    }
}

/// The engine's short codes, in words.
pub fn explain(code: &str) -> String {
    match code {
        "peer_gone" => "That device is no longer in range.",
        "bad_link" => "Only web links can be sent.",
        "too_many_files" => "Too many files in one go. Zip the folder first.",
        "nothing_to_send" => "There is nothing to send.",
        "stalled" => "The connection stopped responding.",
        "unreachable" => "That device can't be reached. Check its firewall.",
        "interrupted" => "The connection was cut.",
        "disk_full" => "There is not enough room on this disk.",
        "no_room" => "There is not enough room on that computer's disk.",
        "nobody_there" => "Nobody answered on that computer.",
        "bad_answer" => "That device gave an answer that Beam doesn't understand.",
        "no_permission" => "Beam may not read or write there.",
        "not_confirmed" => "The digits were not compared in time. Nothing was sent.",
        "wrong_device" => "Another device answered in its place. Nothing was sent.",
        "file_changed" => "The file changed while it was being sent.",
        "bad_address" => "That isn't an address. It looks like 192.168.1.20 or studio.local.",
        "address_not_found" => "No computer has that name on this network.",
        "own_address" => "That is this computer's own address. Use the address of the other one.",
        "not_trusted" => "That computer isn't trusted. Only the person can change that, in Beam's window.",
        "keys_stay" => "That holds keys or passwords, so an agent can't send it. The person can, in Beam's window.",
        "no_answer" => "No Beam answers there. Is it open on that computer, and visible?",
        "address_while_off" => "This computer is not visible, so the other one can't answer it. Turn that on first.",
        "address_gone" => "That address is not on the list.",
        "too_many_addresses" => "There are too many addresses already. Remove one first.",
        "" => "It did not work.",
        other => return other.chars().filter(|c| !c.is_control()).collect(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn what_to_send_is_read_from_the_command() {
        let job = Job::read(&args(&["--to", "Studio", "--text", "שלום"])).unwrap();
        assert_eq!((job.to.as_deref(), job.text.as_deref()), (Some("Studio"), Some("שלום")));
        let job = Job::read(&args(&["https://example.com", "http://b.example"])).unwrap();
        assert_eq!(job.urls.len(), 2);
        let job = Job::read(&args(&["Cargo.toml"])).unwrap();
        assert!(job.paths[0].is_absolute());
        for wrong in [
            &["--to", "x"][..], &["--to"], &["no such file"], &["--text", " "], &["--what"],
            &["--to", "", "--text", "a"], &["--text", "a", "Cargo.toml"], &["Cargo.toml", "https://a.example"], &["--", "--text"],
        ] {
            assert!(Job::read(&args(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn one_line_break_at_the_end_is_not_part_of_the_text() {
        let text = |s: &str| one_text(s.into()).unwrap();
        assert_eq!(text("a\nb\n"), "a\nb");
        assert_eq!(text("a\r\n"), "a");
        assert_eq!(text("a\n\n"), "a\n");
        assert!(one_text(vec![0xff]).is_err());
    }

    #[test]
    fn a_device_is_found_by_its_name_or_its_beginning() {
        let peers = [json!({ "name": "Mac" }), json!({ "name": "MacBook Pro" }), json!({ "name": "Linux" })];
        let one = |w: &str| match pick(&peers, w) {
            Match::Whole(p) | Match::Beginning(p) => shown(p, "name"),
            Match::None => "none".into(),
            Match::Many => "many".into(),
        };
        assert_eq!(one("mac"), "Mac");
        assert_eq!(one("macb"), "MacBook Pro");
        assert_eq!(one("LINUX"), "Linux");
        assert_eq!(one("m"), "many");
        assert_eq!(one("book"), "none");
    }
}

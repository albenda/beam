//! Runs real copies of the engine against each other over the real network stack.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Beam {
    child: Child,
    dir: tempfile::TempDir,
    port: u16,
    cookie: String,
    discovery: u16,
}

impl Drop for Beam {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
}

fn http(port: u16, request: &str, body: &[u8]) -> Reply {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let cut = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
    let head = String::from_utf8_lossy(&out[..cut]).to_string();
    Reply {
        status: head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0),
        head,
        body: out.get(cut + 4..).unwrap_or(&[]).to_vec(),
    }
}

impl Beam {
    fn start(name: &str, discovery: u16) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::create_dir_all(dir.path().join("downloads")).unwrap();
        std::fs::write(
            dir.path().join("config/config.json"),
            json!({ "device_name": name }).to_string(),
        )
        .unwrap();
        Self::start_in(dir, discovery)
    }

    fn start_in(dir: tempfile::TempDir, discovery: u16) -> Self {
        let child = Self::command(dir.path(), discovery).spawn().unwrap();
        Self::ready(child, dir, discovery)
    }

    /// Starts a copy of the program from its own folder, as a double click does.
    fn start_as(exe: &Path, dir: tempfile::TempDir, discovery: u16) -> Self {
        let mut c = Command::new(exe);
        let like = Self::command(dir.path(), discovery);
        c.args(like.get_args()).current_dir(exe.parent().unwrap()).env_remove("BEAM_ROOT").stdout(Stdio::null());
        c.envs(like.get_envs().filter_map(|(k, v)| Some((k, v?))));
        let child = c.spawn().unwrap();
        Self::ready(child, dir, discovery)
    }

    fn ready(child: Child, dir: tempfile::TempDir, discovery: u16) -> Self {
        let session = dir.path().join("config/session.json");
        let v: Value = wait("the engine to start", || {
            serde_json::from_str(&std::fs::read_to_string(&session).ok()?).ok()
        });
        Beam {
            child,
            port: v["port"].as_u64().unwrap() as u16,
            cookie: v["cookie"].as_str().unwrap().into(),
            dir,
            discovery,
        }
    }

    fn command(dir: &Path, discovery: u16) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_beam-engine"));
        c.args(["--headless", "--ui-port", "0", "--turbo-port", "0"])
            .env("BEAM_CONFIG_DIR", dir.join("config"))
            .env("BEAM_DOWNLOADS", dir.join("downloads"))
            .env("BEAM_DISCOVERY_PORT", discovery.to_string())
            .stdout(Stdio::null());
        c
    }

    fn downloads(&self) -> PathBuf {
        self.dir.path().join("downloads")
    }

    /// Every file in Downloads, including any left half-done, with its content.
    fn received(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() {
                    walk(root, &e.path(), out);
                } else {
                    let name = e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((name, std::fs::read(e.path()).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.downloads(), &self.downloads(), &mut out);
        out.sort();
        out
    }

    fn write(&self, name: &str, data: &[u8]) -> String {
        let p = self.dir.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p.display().to_string()
    }

    fn state(&self) -> Value {
        let r = http(
            self.port,
            &format!("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {}\r\n\r\n", self.port, self.cookie),
            b"",
        );
        serde_json::from_slice(&r.body).unwrap()
    }

    fn act(&self, action: Value) -> Value {
        let body = action.to_string();
        let r = http(
            self.port,
            &format!(
                "POST /api/action HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {}\r\nContent-Length: {}\r\n\r\n",
                self.port, self.cookie, body.len()
            ),
            body.as_bytes(),
        );
        serde_json::from_slice(&r.body).unwrap()
    }

    fn sees(&self, name: &str) -> Value {
        wait(&format!("{name} to appear"), || {
            self.state()["peers"].as_array()?.iter().find(|p| p["name"] == name).cloned()
        })
    }

    fn prompt(&self) -> Value {
        wait("a request", || self.state()["incoming"].get(0).cloned())
    }

    fn transfer(&self, status: &str) -> Value {
        wait(&format!("a transfer that is {status}"), || {
            self.state()["transfers"].as_array()?.iter().find(|t| t["status"] == status).cloned()
        })
    }

    /// The person who sends compared the digits.
    fn confirm(&self) {
        let id = wait("digits to compare", || {
            self.state()["transfers"].as_array()?.iter().find(|t| t["needs_confirm"] == true).map(|t| t["id"].clone())
        });
        assert_eq!(self.act(json!({ "action": "confirm_send", "id": id }))["ok"], true);
    }

    fn phone(&self) -> (u16, String) {
        let url = self.state()["me"]["turbo_url"].as_str().unwrap().to_string();
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        (host.rsplit(':').next().unwrap().parse().unwrap(), format!("/{path}"))
    }
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if let Some(v) = f() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("waited too long for {what}");
}

/// A discovery port of its own, so that tests running side by side don't see each other.
fn free_udp_port() -> u16 {
    UdpSocket::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port()
}

fn pair() -> (Beam, Beam) {
    let port = free_udp_port();
    (Beam::start("Alpha", port), Beam::start("Bravo", port))
}

fn big_file() -> Vec<u8> {
    (0..3_000_001u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

#[test]
fn files_and_folders_arrive_whole_after_the_codes_match() {
    let (a, b) = pair();
    let big = big_file();
    let movie = a.write("out/סרטון מהטיול.mov", &big);
    a.write("out/Trip/day 1/a.txt", b"one");
    a.write("out/Trip/b.txt", b"");
    let folder = a.dir.path().join("out/Trip").display().to_string();
    std::fs::write(b.downloads().join("סרטון מהטיול.mov"), b"already here").unwrap();

    let to = a.sees("Bravo")["id"].clone();
    let sent = a.act(json!({ "action": "send", "peer_id": to, "paths": [movie, folder] }));
    assert_eq!(sent["ok"], true, "{sent}");

    let ask = b.prompt();
    assert_eq!(ask["sender_name"], "Alpha");
    assert_eq!(ask["total_bytes"], big.len() + 3);
    let code = ask["code"].as_str().unwrap();
    assert_eq!(code.len(), 6);
    assert_eq!(a.transfer("asking")["code"], code, "both screens must show the same code");
    assert_eq!(b.received().len(), 1, "nothing may arrive before the answer");

    b.act(json!({ "action": "answer_incoming", "id": ask["id"], "accept": true, "trust_sender": true }));
    assert_eq!(b.transfer("transferring")["code"], code, "still there for the sender to compare");
    a.confirm();
    a.transfer("completed");
    b.transfer("completed");
    let mut want = vec![
        ("Trip/b.txt".to_string(), b"".to_vec()),
        ("Trip/day 1/a.txt".into(), b"one".to_vec()),
        ("סרטון מהטיול (2).mov".into(), big),
        ("סרטון מהטיול.mov".into(), b"already here".to_vec()),
    ];
    want.sort();
    assert!(b.received() == want, "{:?}", b.received().iter().map(|f| &f.0).collect::<Vec<_>>());

    // Trusted now, so the next file needs no question.
    let again = a.write("again.txt", b"hello");
    a.act(json!({ "action": "send", "peer_id": to, "paths": [again] }));
    wait("the second file", || b.received().iter().any(|f| f.0 == "again.txt" && f.1 == b"hello").then_some(()));
}

#[test]
fn a_copied_name_is_not_trusted() {
    let port = free_udp_port();
    let (a, b) = (Beam::start("Alpha", port), Beam::start("Bravo", port));
    let key = b.sees("Alpha")["id"].clone();
    assert_eq!(b.act(json!({ "action": "toggle_trust", "key": key, "name": "Alpha", "trusted": true }))["ok"], true);
    // Trust can't be tied to a name.
    assert_eq!(b.act(json!({ "action": "toggle_trust", "key": "name:alpha", "name": "Alpha", "trusted": true }))["ok"], false);
    drop(a);
    wait("Alpha to leave", || b.state()["peers"].as_array()?.is_empty().then_some(()));

    let impostor = Beam::start("Alpha", port);
    let f = impostor.write("x.txt", b"x");
    let to = impostor.sees("Bravo")["id"].clone();
    impostor.act(json!({ "action": "send", "peer_id": to, "paths": [f] }));
    let ask = b.prompt();
    assert_eq!(ask["trusted"], false);
    b.act(json!({ "action": "answer_incoming", "id": ask["id"], "accept": false }));
    impostor.transfer("declined");
    assert!(b.received().is_empty());
}

/// A stranger can take a friend's name and say yes at once. Files wait for the digits.
#[test]
fn nothing_is_sent_before_the_digits_are_compared() {
    let port = free_udp_port();
    let (a, b) = (Beam::start("Alpha", port), Beam::start("Dana", port));
    b.act(json!({ "action": "set_settings", "auto_accept": "always" }));
    let to = a.sees("Dana")["id"].clone();
    let send = |name: &str| {
        let f = a.write(name, name.as_bytes());
        a.act(json!({ "action": "send", "peer_id": to, "paths": [f] }));
    };
    let has = |name: &str| b.received().iter().any(|f| f.0 == name && f.1 == name.as_bytes());

    send("one.txt");
    let code = b.transfer("transferring")["code"].clone();
    assert_eq!(a.transfer("asking")["code"], code);
    std::thread::sleep(Duration::from_secs(1));
    assert!(b.received().iter().all(|f| f.1.is_empty()), "nothing before the answer");
    a.act(json!({ "action": "cancel_transfer", "id": a.transfer("asking")["id"] }));
    b.transfer("failed");
    assert!(b.received().is_empty());

    send("two.txt");
    a.confirm();
    wait("the file", || has("two.txt").then_some(()));
    // Compared once, so the same device under the same name needs no second time.
    send("three.txt");
    wait("the next file", || has("three.txt").then_some(()));
    // A new name on the screen is a new question.
    b.act(json!({ "action": "set_settings", "name": "Bank" }));
    a.sees("Bank");
    send("four.txt");
    a.confirm();
    wait("the last file", || has("four.txt").then_some(()));
    // Comparing while sending gives the other side no right to send unasked.
    assert_eq!(a.sees("Bank")["trusted"], false);
}

#[test]
fn a_goodbye_from_elsewhere_is_ignored() {
    let a = Beam::start("Alpha", free_udp_port());
    let port = a.discovery;
    // Two addresses every computer has: its own loopback, and the one it uses on the network.
    let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
    probe.connect("192.0.2.1:9").unwrap();
    let elsewhere = probe.local_addr().unwrap().ip().to_string();
    assert_ne!(elsewhere, "127.0.0.1");
    let say = |from: &str, tcp: u16| {
        let hello = json!({ "app": "beam/3", "id": "cd".repeat(32), "name": "Dana", "kind": "mac", "port": tcp });
        UdpSocket::bind((from, 0)).unwrap().send_to(hello.to_string().as_bytes(), (from, port)).unwrap();
    };
    say("127.0.0.1", 9);
    a.sees("Dana");
    say(&elsewhere, 0);
    std::thread::sleep(Duration::from_millis(500));
    a.sees("Dana");
    say("127.0.0.1", 0);
    wait("Dana to leave", || a.state()["peers"].as_array()?.is_empty().then_some(()));
}

#[test]
fn links_arrive_as_links() {
    let (a, b) = pair();
    let to = a.sees("Bravo")["id"].clone();
    let bad = a.act(json!({ "action": "send", "peer_id": to, "urls": ["file:///etc/passwd"] }));
    assert_eq!(bad["error"], "bad_link");
    a.act(json!({ "action": "send", "peer_id": to, "urls": ["https://example.com/a?b=1&c=2"] }));
    let ask = b.prompt();
    b.act(json!({ "action": "answer_incoming", "id": ask["id"], "accept": true }));
    a.transfer("completed");
    assert_eq!(b.transfer("completed")["urls"][0], "https://example.com/a?b=1&c=2");
}

#[test]
fn a_sender_that_vanishes_leaves_nothing_behind() {
    let (a, b) = pair();
    let f = a.write("big.bin", &vec![7u8; 400 << 20]);
    let to = a.sees("Bravo")["id"].clone();
    a.act(json!({ "action": "send", "peer_id": to, "paths": [f] }));
    let ask = b.prompt();
    b.act(json!({ "action": "answer_incoming", "id": ask["id"], "accept": true }));
    a.confirm();
    wait("some bytes", || {
        (b.state()["transfers"][0]["bytes_done"].as_u64()? > 0).then_some(())
    });
    drop(a);
    assert_eq!(b.transfer("failed")["error"], "interrupted");
    assert!(b.received().is_empty());
}

#[test]
fn either_side_can_cancel() {
    let (a, b) = pair();
    let f = a.write("big.bin", &vec![7u8; 400 << 20]);
    let to = a.sees("Bravo")["id"].clone();
    // While the question is open: it must disappear.
    a.act(json!({ "action": "send", "peer_id": to, "paths": [f] }));
    b.prompt();
    let id = a.transfer("asking")["id"].clone();
    a.act(json!({ "action": "cancel_transfer", "id": id }));
    a.transfer("cancelled");
    wait("the question to go", || b.state()["incoming"].as_array()?.is_empty().then_some(()));
    // In the middle, by the receiver.
    a.act(json!({ "action": "send", "peer_id": to, "paths": [f] }));
    let ask = b.prompt();
    b.act(json!({ "action": "answer_incoming", "id": ask["id"], "accept": true }));
    a.confirm();
    let id = b.transfer("transferring")["id"].clone();
    b.act(json!({ "action": "cancel_transfer", "id": id }));
    b.transfer("cancelled");
    a.transfer("failed");
    assert!(b.received().is_empty());
}

/// The portable version usually runs from Downloads, which is also where files arrive.
#[test]
fn a_received_folder_never_becomes_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let downloads = dir.path().join("downloads");
    std::fs::create_dir_all(downloads.join("ui")).unwrap();
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    std::fs::write(downloads.join("ui/desktop.html"), "PLANTED").unwrap();
    std::fs::write(downloads.join("ui/mobile.html"), "PLANTED").unwrap();
    let exe = downloads.join(format!("Beam{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_beam-engine"), &exe).unwrap();
    let a = Beam::start_as(&exe, dir, free_udp_port());

    let host = format!("127.0.0.1:{}", a.port);
    let page = http(a.port, &format!("GET / HTTP/1.1\r\nHost: {host}\r\nCookie: {}\r\n\r\n", a.cookie), b"");
    assert_eq!(page.status, 200);
    assert!(!String::from_utf8_lossy(&page.body).contains("PLANTED"));
    let (port, path) = a.phone();
    let page = http(port, &format!("GET {path} HTTP/1.1\r\n\r\n"), b"");
    assert_eq!(page.status, 200);
    assert!(!String::from_utf8_lossy(&page.body).contains("PLANTED"));
}

#[test]
fn other_web_pages_cannot_control_beam() {
    let a = Beam::start("Alpha", free_udp_port());
    let host = format!("127.0.0.1:{}", a.port);
    let body = r#"{"action":"open_path","path":"/tmp/x"}"#;
    let post = |extra: &str, host: &str| {
        http(
            a.port,
            &format!("POST /api/action HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Length: {}\r\n\r\n", body.len()),
            body.as_bytes(),
        )
        .status
    };
    let cookie = format!("Cookie: {}\r\n", a.cookie);
    assert_eq!(post("", &host), 403, "no secret");
    assert_eq!(post(&format!("{cookie}Origin: https://evil.example\r\n"), &host), 403, "another site");
    assert_eq!(post(&cookie, "evil.example"), 403, "another name for this computer");
    for path in ["/", "/api/state", "/api/events", "/?key=wrong"] {
        assert_eq!(http(a.port, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"), b"").status, 403, "{path}");
    }
    // Even from our own window, only files of a transfer can be opened.
    let own = a.act(serde_json::from_str(body).unwrap());
    assert_eq!(own["error"], "file_gone");

    let (_, key) = a.cookie.split_once('=').unwrap();
    let login = http(a.port, &format!("GET /?key={key} HTTP/1.1\r\nHost: {host}\r\n\r\n"), b"");
    assert_eq!(login.status, 303);
    assert!(login.head.contains("HttpOnly; SameSite=Strict"));
}

#[test]
fn a_phone_can_send_and_download() {
    let a = Beam::start("Alpha", free_udp_port());
    let (port, path) = a.phone();
    let data = big_file();
    let up = |name: &str, claim: usize, body: &[u8]| {
        http(port, &format!("POST {path}/upload?name={name}&sender=iPhone HTTP/1.1\r\nContent-Length: {claim}\r\n\r\n"), body)
    };
    assert_eq!(up("..%2F..%2FIMG%201.MOV", data.len(), &data).status, 200);
    assert_eq!(a.received(), [("IMG 1.MOV".to_string(), data.clone())]);
    assert_eq!(a.state()["history"][0]["device_kind"], "iphone");

    // A connection that drops half-way is a failure, not a shorter file.
    {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.write_all(format!("POST {path}/upload?name=cut.mov HTTP/1.1\r\nContent-Length: 5000\r\n\r\nhalf").as_bytes()).unwrap();
        a.transfer("transferring");
    }
    a.transfer("failed");
    assert_eq!(a.received().len(), 1);
    let no_length = http(port, &format!("POST {path}/upload?name=x HTTP/1.1\r\n\r\n"), b"");
    assert_eq!(no_length.status, 411);

    let f = a.write("תמונה.jpg", b"picture");
    a.act(json!({ "action": "stage_files", "paths": [f] }));
    let staged = http(port, &format!("GET {path}/staged HTTP/1.1\r\n\r\n"), b"");
    let staged: Value = serde_json::from_slice(&staged.body).unwrap();
    let id = staged["staged"][0]["id"].as_str().unwrap();
    let got = http(port, &format!("GET {path}/download/{id} HTTP/1.1\r\n\r\n"), b"");
    assert_eq!(got.body, b"picture");
    assert!(got.head.contains("filename*=UTF-8''%D7%AA"));

    // Wrong, replaced and switched-off codes don't work.
    assert_eq!(http(port, "GET /drop/ HTTP/1.1\r\n\r\n", b"").status, 403);
    assert_eq!(http(port, &format!("GET {path}x HTTP/1.1\r\n\r\n"), b"").status, 403);
    a.act(json!({ "action": "renew_turbo" }));
    assert_eq!(http(port, &format!("GET {path} HTTP/1.1\r\n\r\n"), b"").status, 403);
    let (_, fresh) = a.phone();
    assert_eq!(http(port, &format!("GET {fresh} HTTP/1.1\r\n\r\n"), b"").status, 200);
    a.act(json!({ "action": "set_settings", "mode": "Off" }));
    assert_eq!(http(port, &format!("GET {fresh} HTTP/1.1\r\n\r\n"), b"").status, 403);
}

#[test]
fn a_second_start_finds_the_first_and_quit_works() {
    let mut a = Beam::start("Alpha", free_udp_port());
    let out = Beam::command(a.dir.path(), 1).stdout(Stdio::piped()).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "BEAM_ALREADY_RUNNING");
    a.act(json!({ "action": "quit" }));
    let code = wait("the engine to stop", || a.child.try_wait().unwrap());
    assert!(code.success());
    assert!(!a.dir.path().join("config/session.json").exists());
}

#[test]
fn a_new_version_replaces_the_old_one_still_running() {
    let mut old = Beam::start("Old", 48109);
    let session = old.dir.path().join("config/session.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&session).unwrap()).unwrap();
    v["version"] = json!("2.9.0");
    let old_pid = v["pid"].clone();
    std::fs::write(&session, v.to_string()).unwrap();

    let mut new = Beam::command(old.dir.path(), 48109).spawn().unwrap();
    wait("the new engine to take over", || {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&session).ok()?).ok()?;
        (v["pid"] != old_pid).then_some(())
    });
    assert!(old.child.wait().unwrap().success());
    std::thread::sleep(Duration::from_millis(500));
    assert!(session.exists(), "the old engine must not delete the new one's session file");
    new.kill().unwrap();
    new.wait().unwrap();
}

/// An iPhone can't hear broadcasts. It finds computers through Bonjour, announces itself
/// straight to them, and expects their announcements at its own address.
#[test]
fn an_iphone_finds_a_computer_and_is_answered() {
    let port = free_udp_port();
    let a = Beam::start("Alpha", port);
    let id = a.state()["me"]["id"].as_str().unwrap().to_string();

    let bonjour = mdns_sd::ServiceDaemon::new().unwrap();
    let found = bonjour.browse(beam_engine::bonjour::SERVICE).unwrap();
    let service = wait("the computer in Bonjour", || match found.try_recv() {
        Ok(mdns_sd::ServiceEvent::ServiceResolved(s)) if s.get_property_val_str("id") == Some(&id) => Some(s),
        _ => None,
    });
    assert_eq!(service.get_property_val_str("name"), Some("Alpha"));
    assert_eq!(service.get_property_val_str("udp"), Some(port.to_string().as_str()));
    let _ = bonjour.shutdown();

    let phone = UdpSocket::bind("127.0.0.1:0").unwrap();
    phone.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let hello = json!({
        "app": "beam/3", "id": "ab".repeat(32), "name": "My phone", "kind": "iphone", "port": 9, "direct": true,
    });
    wait("an answer to the phone", || {
        phone.send_to(hello.to_string().as_bytes(), ("127.0.0.1", port)).unwrap();
        let mut buf = [0; 2048];
        let (n, _) = phone.recv_from(&mut buf).ok()?;
        let answer: Value = serde_json::from_slice(&buf[..n]).ok()?;
        (answer["id"] == id.as_str() && answer["port"].as_u64()? > 0).then_some(())
    });
    assert_eq!(a.sees("My phone")["device_kind"], "iphone");
}

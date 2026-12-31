//! Keeps a Mac from falling asleep while files move: hours of copying are often left alone.
//! The Linux window and the page in Edge ask their own systems for the same.

use std::process::{Child, Command};
use std::time::Duration;

use beam_engine::state::SharedState;

pub async fn follow(state: SharedState) {
    let mut awake: Option<Awake> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        match (state.moving(), &awake) {
            (true, None) => awake = Awake::start(),
            (false, Some(_)) => awake = None,
            _ => {}
        }
    }
}

struct Awake(Child);

impl Awake {
    fn start() -> Option<Self> {
        // It ends with this program, even if this program is stopped by force.
        let us = std::process::id().to_string();
        Command::new("/usr/bin/caffeinate").args(["-i", "-w", &us]).spawn().ok().map(Self)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

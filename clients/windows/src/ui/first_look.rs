//! The pre-consent example uses a disposable scripted brain. The client has
//! synthetic backends only and never asks Windows for screen pixels, audio or app notes.
use freefall_client_core::{Client, ClientConfig, fakes, owner, protocol::BrainEvent, transport::WsTransport};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[derive(Debug, Default, PartialEq, Eq)]
pub enum FirstLook {
    #[default]
    Idle,
    Running,
    Done(u128),
    Failed,
}

impl FirstLook {
    pub fn line(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Running => Some("Starting Freefall on this PC".into()),
            Self::Done(ms) => Some(format!(
                "Done in {ms} ms: “scroll down” became a scroll, with no model. Dry run, nothing moved."
            )),
            Self::Failed => {
                Some("The local dry run could not finish. Check the brain installation and try again.".into())
            }
        }
    }
}

pub fn start(mut command: Command) -> Receiver<FirstLook> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = run(&mut command).map_or(FirstLook::Failed, FirstLook::Done);
        let _ = tx.send(result);
    });
    rx
}

fn run(command: &mut Command) -> Option<u128> {
    let port = TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok()?.port();
    let token = owner::random_hex().ok()?;
    let mut child = command
        .args(super::brain::serve_arguments_with_voice(
            "127.0.0.1",
            port,
            "fake:demo",
            Some("fake:search"),
            None,
        ))
        .args(["--decider", "local"])
        .env(owner::TOKEN_ENV, &token)
        .env("FREEFALL_EXIT_WITH_APP", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let result = (|| {
        let started = Instant::now();
        let url = format!("ws://127.0.0.1:{port}/v1/session");
        let socket = loop {
            if started.elapsed() > Duration::from_secs(15) || child.try_wait().ok()?.is_some() {
                return None;
            }
            if let Ok(socket) = WsTransport::connect(&url, Duration::from_secs(1)) {
                break socket;
            }
            std::thread::sleep(Duration::from_millis(80));
        };
        let mut config = ClientConfig::new(crate::CLIENT_NAME);
        config.owner_token = Some(token);
        config.app_notes = Some(false);
        let (backends, handle) = fakes::backends(None);
        let mut client = Client::new(config, socket, backends);
        client.start(Duration::from_secs(4)).ok()?;
        // The Python instant planner needs a frame to size the scroll.
        // Only the in-memory fixture above can supply it.
        client.capture_once().ok()?;
        client.send_text("scroll down").ok()?;
        while started.elapsed() < Duration::from_secs(25) {
            if let Some(BrainEvent::TaskUpdated(t)) = client.pump(Duration::from_millis(100)).ok()? {
                match t.state.as_str() {
                    "done" => {
                        return (handle.posted.borrow().is_empty()
                            && client.results.iter().any(|r| {
                                r.observed.as_ref().is_some_and(|o| {
                                    o["via"] == "dry-run"
                                        && o["planned"].as_array().is_some_and(|events| {
                                            events
                                                .iter()
                                                .any(|event| event.as_str().is_some_and(|s| s.starts_with("scroll ")))
                                        })
                                })
                            })
                            && client.results.iter().all(|r| r.ok))
                        .then(|| started.elapsed().as_millis());
                    }
                    "stopped" | "failed" | "cancelled" => return None,
                    _ => {}
                }
            }
        }
        None
    })();
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn first_look_from_isolated_python() {
        let Ok(python) = std::env::var("FREEFALL_PYTHON") else {
            return;
        };
        let mut cmd = std::process::Command::new(python);
        cmd.arg("-I").env_clear();
        for key in ["SystemRoot", "TEMP", "TMP", "PATH"] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        let home = std::env::temp_dir().join(format!(
            "freefall-first-look-{}",
            freefall_client_core::owner::random_hex().unwrap()
        ));
        std::fs::create_dir(&home).unwrap();
        cmd.current_dir(&home).env("HOME", &home).env("USERPROFILE", &home);
        let result = super::run(&mut cmd);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(result.is_some());
    }
}

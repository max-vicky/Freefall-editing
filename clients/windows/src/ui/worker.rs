//! Session worker for the Windows app: runs one task or a persistent
//! interactive session (supporting confirmations, voice hold-to-talk, Live
//! mode, answer insert, memory sync, and on-screen drawings) and reports every
//! step as a [`SessionEvent`].

use freefall_client_core::{disclosure, lines, protocol::WireCommand};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use freefall_client_core::backend::Backends;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::{BrainEvent, DrawEvent, Point};
use freefall_client_core::safety::ConfirmPolicy;
use freefall_client_core::session::{Client, ClientConfig, DrawAction, UserMonitor, VoiceOutHandler};
use freefall_client_core::transport::Transport;

/// Reads the live pointer position and frontmost app binding for `client.state`.
pub type StateProbe = Box<dyn FnMut() -> (Point, Option<TargetBinding>) + Send>;

use super::model::{SessionEvent, StepClocks};
use crate::hooks;

/// How long a task may run before the app gives up on it.
pub const TASK_SECONDS: u64 = 180;

/// Commands sent from the UI thread to an interactive session worker.
#[derive(Debug)]
pub enum WorkerCmd {
    Submit {
        text: String,
        replay: bool,
    },
    ConfirmReply {
        id: String,
        approved: bool,
    },
    AnswerInsert {
        text: String,
    },
    AudioChunk(Vec<u8>),
    LiveAudioChunk(Vec<u8>),
    AudioEnd,
    LiveStart {
        provider: Option<String>,
        speak: Option<bool>,
    },
    LiveStop,
    MemorySet(String),
    DrawEvent(DrawEvent),
    Stop,
    Shutdown,
}

/// The user monitor plus the app's own Stop button: a pressed Stop reads as
/// Esc twice, so it takes the same path (NACK, release, stop).
pub fn with_stop(mut monitor: UserMonitor, stop: Arc<AtomicBool>) -> UserMonitor {
    let clock = Instant::now();
    Box::new(move || {
        let mut events = monitor();
        if stop.swap(false, Ordering::SeqCst) {
            events.extend(hooks::hooks_lost(clock.elapsed().as_secs_f64()));
        }
        events
    })
}

/// The selected Live backend can fall back to a different model only
/// within the same company. Require the same company on live.state.
fn live_company(provider: Option<&str>) -> Option<String> {
    let spec = provider?.trim();
    if spec.is_empty() {
        return None;
    }
    disclosure::recipient(spec, &disclosure::env_base_url)
}

fn recipients(created: &freefall_client_core::protocol::SessionCreated) -> Vec<String> {
    if std::env::args_os().any(|arg| arg == "--fake") {
        return disclosure::recipients(created, &|_| None);
    }
    let config = if cfg!(test) {
        None
    } else {
        std::env::var_os("USERPROFILE").and_then(|home| {
            std::fs::read_to_string(std::path::PathBuf::from(home).join(".config/freefall/config.toml")).ok()
        })
    };
    disclosure::recipients(created, &|vendor| {
        super::disclosure::base_url(vendor, &|k| std::env::var(k).ok(), config.as_deref())
    })
}

/// Run a persistent interactive session (for Live mode, hold-to-talk voice,
/// answer insert, and sequential tasks) until `WorkerCmd::Shutdown` or disconnect.
#[allow(clippy::too_many_arguments)]
pub fn run_persistent<T: Transport>(
    cfg: ClientConfig,
    connect: impl FnOnce() -> Result<T, String>,
    backends: Backends,
    monitor: UserMonitor,
    initial_memory: Option<&str>,
    cmds: Receiver<WorkerCmd>,
    voice_out: Option<VoiceOutHandler>,
    mut state_probe: Option<StateProbe>,
    draw_paused: Arc<AtomicBool>,
    accepted_recipients: Option<Vec<String>>,
    emit: &mut dyn FnMut(SessionEvent),
) {
    let t = match connect() {
        Ok(t) => t,
        Err(e) => {
            emit(SessionEvent::Unreachable {
                note: unreachable_note(&e),
            });
            return;
        }
    };
    let mut cfg = cfg;
    cfg.confirm = ConfirmPolicy::Ask;
    let mut c = Client::new(cfg, t, backends);
    c.set_user_monitor(monitor);
    if let Some(vo) = voice_out {
        c.set_voice_out(vo);
    }
    let draw_queue = Arc::new(std::sync::Mutex::new(Vec::<DrawAction>::new()));
    let dq = draw_queue.clone();
    let dp = draw_paused;
    c.set_draw_handler(Box::new(move |action| {
        if dp.load(Ordering::Relaxed) && !matches!(action, DrawAction::Clear) {
            return Err("draw_paused".into());
        }
        if let Ok(mut q) = dq.lock() {
            q.push(action);
        }
        Ok(())
    }));
    let created = match c.start(Duration::from_secs(5)) {
        Ok(cr) => cr,
        Err(e) => {
            emit(SessionEvent::Unreachable {
                note: unreachable_note(&e),
            });
            return;
        }
    };
    let recipients = recipients(&created);
    emit(SessionEvent::Connected {
        brain: created.brain,
        voice_local: created.voice_local.unwrap_or(false),
    });
    if !accepted_recipients
        .as_ref()
        .is_some_and(|prior| recipients.iter().all(|name| prior.contains(name)))
    {
        emit(SessionEvent::ConsentRequired { recipients });
        return;
    }
    if c.poll_user().is_err() || c.stopped() {
        emit(SessionEvent::Ended {
            error: None,
            stopped: true,
        });
        return;
    }
    emit(SessionEvent::Ready {
        voice_local: created.voice_local.unwrap_or(false),
        recipients: recipients.clone(),
    });
    if let Some(mem) = initial_memory
        && !mem.trim().is_empty()
    {
        let _ = c.send_memory(mem);
    }
    let mut push_state = |c: &mut Client<T>| {
        if let Some(probe) = state_probe.as_mut() {
            let (pt, front) = probe();
            let _ = c.send_current_state(pt, front);
        }
    };
    push_state(&mut c);

    // A failed capture cannot authorize a new turn using stale pixels.
    // Explicit holds (Ok(false)) are reported by the core and recover on
    // the next frame. A backend error ends the session and releases input.
    macro_rules! capture {
        () => {
            if let Err(error) = c.capture_once() {
                emit(SessionEvent::Ended {
                    error: Some(error),
                    stopped: true,
                });
                return;
            }
        };
    }
    let mut reported = c.results.len();
    let mut said = c.said.len();
    let mut task_active = false;
    let mut live_on = false;
    let mut live_requested = None;
    let mut targets = HashMap::new();
    let mut listening_voice = false;
    let mut last_frame = Instant::now() - Duration::from_secs(10);

    loop {
        let mut drained = 0usize;
        while drained < 64 {
            let cmd = match cmds.try_recv() {
                Ok(cmd) => cmd,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            };
            if c.poll_user().is_err() || c.stopped() {
                emit(SessionEvent::Ended {
                    error: None,
                    stopped: true,
                });
                return;
            }
            drained += 1;
            match cmd {
                WorkerCmd::Submit { text, replay } => {
                    emit(SessionEvent::Submitted { text: text.clone() });
                    task_active = true;
                    push_state(&mut c);
                    capture!();
                    last_frame = Instant::now();
                    if let Err(e) = c.send_text_ex(&text, replay) {
                        task_active = false;
                        emit(SessionEvent::Ended {
                            error: Some(e),
                            stopped: false,
                        });
                    }
                }
                WorkerCmd::ConfirmReply { id, approved } => {
                    let _ = c.reply_confirm(&id, approved);
                }
                WorkerCmd::AnswerInsert { text } => {
                    task_active = true;
                    push_state(&mut c);
                    capture!();
                    last_frame = Instant::now();
                    if let Err(e) = c.send_answer_insert(&text) {
                        task_active = false;
                        emit(SessionEvent::Ended {
                            error: Some(e),
                            stopped: false,
                        });
                    }
                }
                WorkerCmd::LiveAudioChunk(pcm) => {
                    if live_on && live_requested.is_some() {
                        let _ = c.send_audio(&pcm);
                    }
                }
                WorkerCmd::AudioChunk(pcm) => {
                    if live_requested.is_some() {
                        continue;
                    }
                    if !listening_voice && !live_on {
                        listening_voice = true;
                        push_state(&mut c);
                        capture!();
                        last_frame = Instant::now();
                    }
                    let _ = c.send_audio(&pcm);
                }
                WorkerCmd::AudioEnd => {
                    if live_requested.is_some() || !listening_voice {
                        continue;
                    }
                    listening_voice = false;
                    task_active = true;
                    push_state(&mut c);
                    capture!();
                    last_frame = Instant::now();
                    if let Err(e) = c.send_audio_end() {
                        task_active = false;
                        emit(SessionEvent::Ended {
                            error: Some(e),
                            stopped: false,
                        });
                    }
                }
                WorkerCmd::LiveStart { provider, speak } => {
                    let Some(company) = live_company(provider.as_deref()) else {
                        emit(SessionEvent::LiveState {
                            on: false,
                            provider,
                            error: Some("Choose a Live provider before starting Live.".into()),
                        });
                        continue;
                    };
                    if !accepted_recipients
                        .as_ref()
                        .is_some_and(|prior| prior.contains(&company))
                    {
                        let mut recipients = recipients.clone();
                        recipients.push(company);
                        emit(SessionEvent::ConsentRequired { recipients });
                        return;
                    }
                    if let Err(e) = c.send_live_start(provider, speak) {
                        emit(SessionEvent::Unreachable {
                            note: unreachable_note(&e),
                        });
                        return;
                    }
                    live_requested = Some(company);
                }
                WorkerCmd::LiveStop => {
                    live_requested = None;
                    live_on = false;
                    let _ = c.send_live_stop();
                }
                WorkerCmd::MemorySet(mem) => {
                    let _ = c.send_memory(&mem);
                }
                WorkerCmd::DrawEvent(ev) => {
                    let _ = c.send_draw_event(&ev);
                }
                WorkerCmd::Stop => {
                    c.deny_pending_confirm();
                    let _ = c.release_input();
                    if live_on {
                        let _ = c.send_live_stop();
                        emit(SessionEvent::LiveState {
                            on: false,
                            provider: None,
                            error: None,
                        });
                    }
                    emit(SessionEvent::Ended {
                        error: None,
                        stopped: true,
                    });
                    return;
                }
                WorkerCmd::Shutdown => {
                    c.deny_pending_confirm();
                    let _ = c.release_input();
                    if live_on {
                        let _ = c.send_live_stop();
                    }
                    return;
                }
            }
        }

        if let Err(e) = c.poll_user() {
            c.deny_pending_confirm();
            if live_on {
                emit(SessionEvent::LiveState {
                    on: false,
                    provider: None,
                    error: None,
                });
            }
            emit(SessionEvent::Ended {
                error: Some(e),
                stopped: true,
            });
            return;
        }
        if c.stopped() {
            c.deny_pending_confirm();
            if live_on {
                let _ = c.send_live_stop();
                emit(SessionEvent::LiveState {
                    on: false,
                    provider: None,
                    error: None,
                });
            }
            emit(SessionEvent::Ended {
                error: None,
                stopped: true,
            });
            return;
        }
        let event = match c.pump(Duration::from_millis(50)) {
            Ok(ev) => ev,
            Err(e) => {
                c.deny_pending_confirm();
                if live_on {
                    emit(SessionEvent::LiveState {
                        on: false,
                        provider: None,
                        error: None,
                    });
                }
                if task_active {
                    emit(SessionEvent::Ended {
                        error: Some(e.clone()),
                        stopped: false,
                    });
                }
                emit(SessionEvent::Unreachable {
                    note: unreachable_note(&e),
                });
                return;
            }
        };
        if let Some(ev) = &event {
            match ev {
                BrainEvent::LiveState(ls) => {
                    if ls.on && (live_requested.is_none() || live_company(ls.provider.as_deref()) != live_requested) {
                        let _ = c.send_live_stop();
                        emit(SessionEvent::LiveState {
                            on: false,
                            provider: None,
                            error: Some("Live provider did not match your selection.".into()),
                        });
                        return;
                    }
                    if !ls.on {
                        live_requested = None;
                    }
                    live_on = ls.on;
                    last_frame = Instant::now() - Duration::from_secs(10);
                }
                BrainEvent::Commands(batch) => {
                    for cmd in &batch.cmds {
                        if let Some(target) = target_event(&c, cmd) {
                            targets.insert(cmd.cmd_id.clone(), target);
                        }
                    }
                }
                BrainEvent::TaskUpdated(t) if matches!(t.state.as_str(), "active" | "running" | "in_progress") => {
                    task_active = true;
                }
                BrainEvent::Error(err) if task_active => {
                    // Brain failed before/during a task (e.g. missing STT key): ensure UI does not stay stuck.
                    task_active = false;
                    let _ = emit_brain_event(&c, ev, emit);
                    let ended_err = (err.code != "insert").then(|| err.message.clone());
                    emit(SessionEvent::Ended {
                        error: ended_err,
                        stopped: false,
                    });
                    flush_draws(&draw_queue, emit);
                    flush_results(&c, &mut reported, &mut said, &mut targets, emit);
                    continue;
                }
                _ => {}
            }
            if let Some(res) = emit_brain_event(&c, ev, emit) {
                if task_active {
                    task_active = false;
                    emit(SessionEvent::Ended {
                        error: res.err(),
                        stopped: false,
                    });
                }
            }
        }
        flush_draws(&draw_queue, emit);
        flush_results(&c, &mut reported, &mut said, &mut targets, emit);
        if c.stopped() {
            c.deny_pending_confirm();
            if live_on {
                let _ = c.send_live_stop();
                emit(SessionEvent::LiveState {
                    on: false,
                    provider: None,
                    error: None,
                });
            }
            emit(SessionEvent::Ended {
                error: None,
                stopped: true,
            });
            return;
        }
        if (task_active || live_on) && last_frame.elapsed() >= Duration::from_secs(1) {
            push_state(&mut c);
            capture!();
            last_frame = Instant::now();
        }
    }
}

/// Can the brain be reached? One `session.create`, then close.
pub fn check<T: Transport>(
    cfg: ClientConfig,
    connect: impl FnOnce() -> Result<T, String>,
    backends: Backends,
) -> SessionEvent {
    match connect().and_then(|t| Client::new(cfg, t, backends).start(Duration::from_secs(5))) {
        Ok(created) => SessionEvent::Connected {
            brain: created.brain,
            voice_local: created.voice_local.unwrap_or(false),
        },
        Err(e) => SessionEvent::Unreachable {
            note: unreachable_note(&e),
        },
    }
}

pub fn unreachable_note(e: &str) -> String {
    if e.starts_with("cannot reach the brain") {
        "The Freefall brain isn't running on this PC. Start it (Freefall Brain in the Start menu), then retry.".into()
    } else {
        format!("The brain didn't answer: {e}")
    }
}

fn flush_draws(draw_queue: &Arc<std::sync::Mutex<Vec<DrawAction>>>, emit: &mut dyn FnMut(SessionEvent)) {
    if let Ok(mut q) = draw_queue.lock() {
        for action in q.drain(..) {
            emit(SessionEvent::Draw(action));
        }
    }
}

fn target_event<T: Transport>(c: &Client<T>, cmd: &WireCommand) -> Option<SessionEvent> {
    let line = lines::parse(&cmd.line).ok()?;
    let point = matches!(&line,lines::Line::NoInput{verb} if verb=="point");
    let mapping = c.mapping_for(cmd.frame_seq.or(cmd.seq))?;
    let coords = if point || line.is_element() {
        let p = cmd.target?;
        (p.x.round() as i64, p.y.round() as i64)
    } else {
        line.point()?
    };
    let target = mapping.to_global(coords.0, coords.1).ok()?;
    let label = if point {
        cmd.line
            .find(['"', char::from(39)])
            .map(|pos| cmd.line[pos..].trim().trim_matches(['"', char::from(39)]).to_string())
    } else {
        None
    };
    Some(SessionEvent::Target {
        cmd_id: cmd.cmd_id.clone(),
        target,
        point,
        label,
    })
}

fn flush_results<T: Transport>(
    c: &Client<T>,
    reported: &mut usize,
    said: &mut usize,
    targets: &mut HashMap<String, SessionEvent>,
    emit: &mut dyn FnMut(SessionEvent),
) {
    for r in &c.results[*reported..] {
        if let Some(target) = targets.remove(&r.cmd_id)
            && r.ok
        {
            emit(target);
        }
        emit(SessionEvent::Result {
            cmd_id: r.cmd_id.clone(),
            ok: r.ok,
            error: r.error.clone(),
        });
    }
    *reported = c.results.len();
    for s in &c.said[*said..] {
        emit(SessionEvent::Said { text: s.clone() });
    }
    *said = c.said.len();
}

/// Translate one decoded [`BrainEvent`] into [`SessionEvent`]s.
/// Returns `Some(Ok(()))` on task done, `Some(Err(...))` on task stopped.
fn emit_brain_event<T: Transport>(
    c: &Client<T>,
    event: &BrainEvent,
    emit: &mut dyn FnMut(SessionEvent),
) -> Option<Result<(), String>> {
    match event {
        BrainEvent::Label(l) => emit(SessionEvent::Label {
            label: l.label.clone(),
            detail: l.detail.clone(),
        }),
        BrainEvent::Commands(cmds) => {
            for cmd in &cmds.cmds {
                emit(SessionEvent::Planned {
                    cmd_id: cmd.cmd_id.clone(),
                    line: cmd.line.clone(),
                });
            }
        }
        BrainEvent::ConfirmRequest(r) => {
            if c.cfg.confirm == ConfirmPolicy::Ask && !c.stopped() {
                emit(SessionEvent::ConfirmRequested {
                    id: r.confirm_id.clone(),
                    summary: r.summary.clone(),
                    countdown_s: r.countdown_s,
                });
            } else {
                emit(SessionEvent::Confirm {
                    summary: r.summary.clone(),
                    approved: c.cfg.confirm == ConfirmPolicy::Approve && !c.stopped(),
                });
            }
        }
        BrainEvent::SafetyStarted(s) => {
            let target = s.target.as_ref().and_then(|t| {
                c.mapping_for(s.frame_seq)
                    .and_then(|m| m.to_global(t.x.round() as i64, t.y.round() as i64).ok())
            });
            emit(SessionEvent::SafetyStarted {
                cmd_id: s.cmd_id.clone(),
                target,
            });
        }
        BrainEvent::SafetyFinished(s) => {
            emit(SessionEvent::SafetyFinished {
                cmd_id: s.cmd_id.clone(),
                outcome: s.outcome.map(|o| format!("{o:?}").to_lowercase()),
                withdrawn: s.withdrawn.unwrap_or(false),
            });
        }
        BrainEvent::ClockReport(cr) => {
            emit(SessionEvent::Clock {
                cmd_id: cr.cmd_id.clone(),
                clocks: StepClocks {
                    obs: cr.obs,
                    net: cr.net,
                    inf: cr.inf,
                    line: cr.line,
                    disp: cr.disp,
                    app: cr.app,
                    fb: cr.fb,
                },
            });
        }
        BrainEvent::Error(e) => {
            emit(SessionEvent::BrainError {
                code: e.code.clone(),
                message: e.message.clone(),
            });
        }
        BrainEvent::LiveState(ls) => {
            emit(SessionEvent::LiveState {
                on: ls.on,
                provider: ls.provider.clone(),
                error: ls.error.clone(),
            });
        }
        BrainEvent::LiveTranscript(lt) => {
            emit(SessionEvent::LiveTranscript {
                user: matches!(lt.role, freefall_client_core::protocol::Speaker::User),
                text: lt.text.clone(),
                is_final: lt.is_final.unwrap_or(false),
            });
        }
        BrainEvent::LiveActivity(la) => {
            emit(SessionEvent::LiveActivity {
                user: matches!(la.who, freefall_client_core::protocol::Speaker::User),
                active: la.active,
                interrupted: la.interrupted.unwrap_or(false),
            });
        }
        BrainEvent::InkDraw(ink) => {
            emit(SessionEvent::InkDraw(ink.clone()));
        }
        BrainEvent::TaskUpdated(t) => {
            emit(SessionEvent::TaskUpdated {
                title: t.title.clone(),
                state: t.state.clone(),
                origin: t.origin.clone(),
            });
            match t.state.as_str() {
                "done" => return Some(Ok(())),
                "stopped" => return Some(Err("task stopped".to_string())),
                _ => {}
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::fakes;
    use freefall_client_core::protocol::{encode, ev};
    use freefall_client_core::transport::mem_pair;
    use serde_json::json;

    fn brain_script(brain: &mut impl Transport, events: &[(&str, serde_json::Value)]) {
        for (i, (kind, data)) in events.iter().enumerate() {
            brain
                .send_text(encode(kind, Some("s_1"), 0.0, i as u64 + 1, data))
                .unwrap();
        }
    }

    fn run<T: Transport>(
        cfg: ClientConfig,
        connect: impl FnOnce() -> Result<T, String>,
        backends: Backends,
        monitor: UserMonitor,
        text: &str,
        emit: &mut dyn FnMut(SessionEvent),
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WorkerCmd::Submit {
            text: text.into(),
            replay: false,
        })
        .unwrap();
        run_persistent(
            cfg,
            connect,
            backends,
            monitor,
            None,
            rx,
            None,
            None,
            Arc::new(AtomicBool::new(false)),
            Some(vec!["an unknown service".into()]),
            &mut |event| {
                if matches!(event, SessionEvent::Ended { .. }) {
                    let _ = tx.send(WorkerCmd::Shutdown);
                }
                emit(event);
            },
        );
    }

    #[test]
    fn a_new_recipient_blocks_memory_state_capture_text_and_audio() {
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[
                (ev::COMMANDS, json!({"cmds":[{"cmd_id":"early","line":"press a"}]})),
                (
                    ev::SESSION_CREATED,
                    json!({"session":"s_1","brain":"test","provider":"gemini:model","decider":"local","stt":"off"}),
                ),
            ],
        );
        let (b, h) = fakes::backends(None);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WorkerCmd::Submit {
            text: "private".into(),
            replay: false,
        })
        .unwrap();
        tx.send(WorkerCmd::AudioChunk(vec![0; 320])).unwrap();
        let mut events = vec![];
        run_persistent(
            ClientConfig::new("freefall-windows/0.1"),
            || Ok(transport),
            b,
            Box::new(Vec::new),
            Some("private memory"),
            rx,
            None,
            Some(Box::new(|| panic!("no state probe before consent"))),
            Arc::new(AtomicBool::new(false)),
            Some(vec!["OpenAI".into()]),
            &mut |e| events.push(e),
        );
        assert!(matches!(events.last(),Some(SessionEvent::ConsentRequired{recipients}) if recipients==&["Google"]));
        assert!(!events.iter().any(|e| matches!(e, SessionEvent::Ready { .. })));
        assert_eq!(*h.grabs.borrow(), 0);
        use freefall_client_core::transport::Incoming;
        assert!(
            matches!(brain.recv(Duration::ZERO).unwrap(),Some(Incoming::Text(msg)) if msg.contains("session.create"))
        );
        assert!(matches!(
            brain.recv(Duration::ZERO).unwrap(),
            None | Some(Incoming::Closed)
        ));
    }

    #[test]
    fn live_requires_an_explicit_and_authorized_provider_before_audio() {
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[(
                ev::SESSION_CREATED,
                json!({"session":"s_1","brain":"test","provider":"fake","decider":"local","stt":"off"}),
            )],
        );
        let (b, h) = fakes::backends(None);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WorkerCmd::LiveAudioChunk(vec![0; 320])).unwrap();
        tx.send(WorkerCmd::LiveStart {
            provider: None,
            speak: None,
        })
        .unwrap();
        tx.send(WorkerCmd::LiveStart {
            provider: Some("gemini-live:model".into()),
            speak: None,
        })
        .unwrap();
        let mut events = vec![];
        run_persistent(
            ClientConfig::new("freefall-windows/0.1"),
            || Ok(transport),
            b,
            Box::new(Vec::new),
            None,
            rx,
            None,
            None,
            Arc::new(AtomicBool::new(false)),
            Some(vec![]),
            &mut |e| events.push(e),
        );
        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::LiveState {
                on: false,
                error: Some(_),
                ..
            }
        )));
        assert!(matches!(events.last(),Some(SessionEvent::ConsentRequired{recipients}) if recipients==&["Google"]));
        assert_eq!(*h.grabs.borrow(), 0);
        use freefall_client_core::transport::Incoming;
        assert!(
            matches!(brain.recv(Duration::ZERO).unwrap(),Some(Incoming::Text(msg)) if msg.contains("session.create"))
        );
        assert!(matches!(
            brain.recv(Duration::ZERO).unwrap(),
            None | Some(Incoming::Closed)
        ));
    }

    #[test]
    fn a_task_reports_its_steps_in_order() {
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[
                (ev::SESSION_CREATED, json!({"session": "s_1", "brain": "test"})),
                (ev::LABEL_UPDATED, json!({"label": "Working"})),
                (
                    ev::COMMANDS,
                    json!({"cmds": [{"cmd_id": "c1", "line": "click 10 10", "frame_seq": 1}]}),
                ),
                (ev::SAY, json!({"text": "Clicked it"})),
                (
                    ev::TASK_UPDATED,
                    json!({"task_id": 1, "state": "done", "title": "Click"}),
                ),
            ],
        );
        let (backends, _) = fakes::backends(None);
        let mut events = Vec::new();
        let stop = Arc::new(AtomicBool::new(false));
        run(
            ClientConfig::new("freefall-windows/0.1"),
            || Ok(transport),
            backends,
            with_stop(Box::new(Vec::new), stop),
            "click it",
            &mut |e| events.push(e),
        );
        let kinds: Vec<String> = events
            .iter()
            .map(|e| format!("{e:?}").split([' ', '{', '(']).next().unwrap().to_string())
            .collect();
        assert_eq!(
            kinds,
            [
                "Connected",
                "Ready",
                "Submitted",
                "Label",
                "Planned",
                "Target",
                "Result",
                "Said",
                "TaskUpdated",
                "Ended"
            ]
        );
        assert!(
            matches!(&events[6], SessionEvent::Result { ok: true, .. }),
            "{:?}",
            events[6]
        );
        assert!(matches!(
            events.last(),
            Some(SessionEvent::Ended {
                error: None,
                stopped: false
            })
        ));
    }

    #[test]
    fn stop_ends_the_task_as_esc_twice_does() {
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[(ev::SESSION_CREATED, json!({"session": "s_1", "brain": "test"}))],
        );
        let (backends, _) = fakes::backends(None);
        let stop = Arc::new(AtomicBool::new(true));
        let mut events = Vec::new();
        run(
            ClientConfig::new("freefall-windows/0.1"),
            || Ok(transport),
            backends,
            with_stop(Box::new(Vec::new), stop),
            "anything",
            &mut |e| events.push(e),
        );
        assert!(matches!(
            events.last(),
            Some(SessionEvent::Ended {
                error: None,
                stopped: true
            })
        ));
    }

    #[test]
    fn no_brain_is_said_plainly() {
        let (backends, _) = fakes::backends(None);
        let e = check::<freefall_client_core::transport::MemTransport>(
            ClientConfig::new("freefall-windows/0.1"),
            || Err("cannot reach the brain: refused".into()),
            backends,
        );
        assert!(matches!(e, SessionEvent::Unreachable { note } if note.contains("isn't running")));
    }

    #[test]
    fn persistent_voice_task_emits_ended_and_stop_denies_pending_confirm() {
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[
                (ev::SESSION_CREATED, json!({"session": "s_1", "brain": "test"})),
                (
                    ev::TASK_UPDATED,
                    json!({"task_id": 1, "state": "running", "title": "Voice"}),
                ),
                (
                    ev::TASK_UPDATED,
                    json!({"task_id": 1, "state": "done", "title": "Voice"}),
                ),
                (
                    ev::CONFIRM_REQUEST,
                    json!({"confirm_id": "cf_1", "summary": "Send email", "countdown_s": 5.0}),
                ),
            ],
        );
        let (backends, _) = fakes::backends(None);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WorkerCmd::AudioChunk(vec![0u8; 320])).unwrap();
        tx.send(WorkerCmd::AudioEnd).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let mut cfg = ClientConfig::new("freefall-windows/0.1");
        cfg.confirm = ConfirmPolicy::Ask;
        let mut events = Vec::new();
        let tx_stop = tx.clone();
        run_persistent(
            cfg,
            || Ok(transport),
            backends,
            with_stop(Box::new(Vec::new), stop),
            None,
            rx,
            None,
            None,
            paused,
            Some(vec!["an unknown service".into()]),
            &mut |e| {
                if matches!(e, SessionEvent::ConfirmRequested { .. }) {
                    let _ = tx_stop.send(WorkerCmd::Stop);
                }
                events.push(e);
            },
        );
        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::Ended {
                error: None,
                stopped: false
            }
        )));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SessionEvent::ConfirmRequested { id, .. } if id == "cf_1"))
        );
        // Brain must receive fail-closed confirm.reply(approved=false) on Stop.
        let mut saw_deny = false;
        while let Ok(Some(inc)) = brain.recv(Duration::from_millis(5)) {
            match inc {
                freefall_client_core::transport::Incoming::Closed => break,
                freefall_client_core::transport::Incoming::Text(msg)
                    if msg.contains("\"confirm.reply\"") && msg.contains("\"approved\":false") =>
                {
                    saw_deny = true;
                }
                _ => {}
            }
        }
        assert!(
            matches!(events.last(), Some(SessionEvent::Ended { stopped: true, .. })),
            "Stop while idle must release the microphone too"
        );
        assert!(saw_deny, "expected fail-closed confirm.reply on Stop");
    }

    #[test]
    fn persistent_worker_sends_client_state_and_reports_brain_errors_as_failed() {
        use freefall_client_core::privacy::{CaptureScope, TargetBinding};
        let target = TargetBinding {
            pid: 42,
            start_time: 99,
        };
        let (transport, mut brain) = mem_pair();
        brain_script(
            &mut brain,
            &[
                (ev::SESSION_CREATED, json!({"session": "s_2", "brain": "test"})),
                (ev::ERROR, json!({"code": "missing_key", "message": "No OpenAI key"})),
            ],
        );
        let (backends, _) = fakes::backends(Some(target));
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WorkerCmd::Submit {
            text: "open notepad".into(),
            replay: false,
        })
        .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let mut cfg = ClientConfig::new("freefall-windows/0.1");
        cfg.scope = CaptureScope::Private {
            display: 1,
            binding: target,
            name: "Notepad".into(),
        };
        let probe: StateProbe = Box::new(move || (Point { x: 100.0, y: 200.0 }, Some(target)));
        let tx_done = tx.clone();
        let mut events = Vec::new();
        run_persistent(
            cfg,
            || Ok(transport),
            backends,
            with_stop(Box::new(Vec::new), stop),
            None,
            rx,
            None,
            Some(probe),
            paused,
            Some(vec!["an unknown service".into()]),
            &mut |e| {
                if matches!(e, SessionEvent::Ended { .. }) {
                    let _ = tx_done.send(WorkerCmd::Shutdown);
                }
                events.push(e);
            },
        );
        // BrainError mid-task must emit Ended with error: Some(...) rather than green Done.
        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::Ended {
                error: Some(msg),
                stopped: false
            } if msg.contains("No OpenAI key")
        )));
        let mut saw_state = false;
        while let Ok(Some(inc)) = brain.recv(Duration::from_millis(5)) {
            match inc {
                freefall_client_core::transport::Incoming::Closed => break,
                freefall_client_core::transport::Incoming::Text(msg)
                    if msg.contains("\"client.state\"") && msg.contains("\"frontmost_app\":\"Notepad\"") =>
                {
                    saw_state = true;
                }
                _ => {}
            }
        }
        assert!(saw_state, "expected client.state with frontmost_app for Private mode");
    }
}

//! Client-side safety: Esc twice stops everything, user input interrupts the
//! agent, the session mode gates every command, and confirmations default to
//! deny. Mirrors `KillSwitch` and `InputArbiter` in the Swift client.

use crate::protocol::Mode;

/// Tag put on every input event the agent posts, so the monitor can tell agent
/// input from the user's. Same value as the Python core and the Swift client.
pub const EVENT_TAG: i64 = 0x05C7_D1FE;

#[derive(Debug, Clone, Default)]
pub struct KillSwitch {
    window_s: f64,
    last_escape: Option<f64>,
    reason: Option<String>,
}

impl KillSwitch {
    pub fn new() -> Self {
        KillSwitch {
            window_s: 1.0,
            last_escape: None,
            reason: None,
        }
    }
    pub fn stopped(&self) -> bool {
        self.reason.is_some()
    }
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
    /// Returns true when this Esc is the second within the window.
    pub fn on_escape(&mut self, t: f64) -> bool {
        if let Some(last) = self.last_escape
            && t - last >= 0.0
            && t - last <= self.window_s
        {
            self.trigger("Esc pressed twice");
            self.last_escape = None;
            return true;
        }
        self.last_escape = Some(t);
        false
    }
    pub fn trigger(&mut self, why: &str) {
        if self.reason.is_none() {
            self.reason = Some(why.to_string());
        }
    }
    pub fn reset(&mut self) {
        self.reason = None;
        self.last_escape = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UserEventKind {
    KeyDown { escape: bool },
    KeyUp,
    MouseDown,
    MouseUp,
    MouseMove,
    MouseMoveAt { x: f64, y: f64 },
    Scroll,
}

/// How much pointer motion counts as "you took control" (matches macOS `PointerTolerance`).
/// Only motion changes: clicks, keys, scrolls, and Esc twice always behave the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerRule {
    /// 2 motion events within 0.25 s, any distance.
    Sensitive,
    /// 3 motion events within 0.25 s, any distance.
    #[default]
    Standard,
    /// 3 motion events within 0.5 s covering at least 48 px straight-line travel.
    Assistive,
}

impl PointerRule {
    pub fn move_threshold(self) -> usize {
        match self {
            PointerRule::Sensitive => 2,
            PointerRule::Standard | PointerRule::Assistive => 3,
        }
    }

    pub fn move_window_s(self) -> f64 {
        match self {
            PointerRule::Assistive => 0.5,
            PointerRule::Sensitive | PointerRule::Standard => 0.25,
        }
    }

    pub fn min_travel_px(self) -> f64 {
        match self {
            PointerRule::Assistive => 48.0,
            PointerRule::Sensitive | PointerRule::Standard => 0.0,
        }
    }

    /// The effective takeover tolerance in `mode`: chosen rule in Drive / Dry-run,
    /// Standard in Background (matching macOS `PointerTolerance.effective(for:)`).
    pub fn effective(self, mode: Mode) -> PointerRule {
        if mode == Mode::Background {
            PointerRule::Standard
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserEvent {
    pub kind: UserEventKind,
    /// The tag the OS reports for the event (`EVENT_TAG` for agent input).
    pub tag: i64,
    pub t: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    /// The user took over: NACK pending commands, release held input.
    Interrupt,
    /// Esc twice: stop everything, end Live, release everything.
    KillAll,
}

#[derive(Debug, Clone)]
pub struct InputArbiter {
    pub kill: KillSwitch,
    move_threshold: usize,
    move_window_s: f64,
    min_travel_px: f64,
    moves: Vec<(f64, Option<(f64, f64)>)>,
}

impl Default for InputArbiter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputArbiter {
    pub fn new() -> Self {
        Self::with_rule(PointerRule::Standard)
    }

    pub fn with_rule(rule: PointerRule) -> Self {
        InputArbiter {
            kill: KillSwitch::new(),
            move_threshold: rule.move_threshold(),
            move_window_s: rule.move_window_s(),
            min_travel_px: rule.min_travel_px(),
            moves: Vec::new(),
        }
    }

    pub fn observe(&mut self, e: UserEvent, agent_busy: bool) -> Decision {
        if e.tag == EVENT_TAG {
            return Decision::Ignore;
        }
        if let UserEventKind::KeyDown { escape: true } = e.kind {
            if self.kill.on_escape(e.t) {
                return Decision::KillAll;
            }
            return if agent_busy {
                Decision::Interrupt
            } else {
                Decision::Ignore
            };
        }
        if !agent_busy {
            return Decision::Ignore;
        }
        match e.kind {
            UserEventKind::KeyDown { .. } | UserEventKind::MouseDown | UserEventKind::Scroll => Decision::Interrupt,
            UserEventKind::MouseMove | UserEventKind::MouseMoveAt { .. } => {
                let pos = match e.kind {
                    UserEventKind::MouseMoveAt { x, y } if x.is_finite() && y.is_finite() => Some((x, y)),
                    _ => None,
                };
                self.moves.retain(|(t, _)| e.t - t <= self.move_window_s);
                self.moves.push((e.t, pos));
                if self.moves.len() < self.move_threshold {
                    return Decision::Ignore;
                }
                if self.min_travel_px > 0.0
                    && let Some((_, Some((ax, ay)))) = self.moves.first()
                    && let Some((bx, by)) = pos
                {
                    return if (bx - ax).hypot(by - ay) >= self.min_travel_px {
                        Decision::Interrupt
                    } else {
                        Decision::Ignore
                    };
                }
                Decision::Interrupt
            }
            UserEventKind::KeyUp | UserEventKind::MouseUp => Decision::Ignore,
        }
    }
}

/// What a client answers to `confirm.request`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmPolicy {
    #[default]
    Deny,
    Approve,
    /// Defer the reply so an interactive UI can prompt the user and call
    /// `Client::reply_confirm`. Never auto-approves.
    Ask,
}

/// May a command with `cmd_mode` run in a session in `session_mode`?
/// Err is the `bad_command` reason sent back.
pub fn check_mode(session_mode: Mode, cmd_mode: Option<Mode>, drive_consent: bool, bound: bool) -> Result<(), String> {
    if let Some(m) = cmd_mode
        && m != session_mode
    {
        return Err(format!(
            "bad_command: mode {} in a {} session",
            m.as_str(),
            session_mode.as_str()
        ));
    }
    match session_mode {
        Mode::DryRun => Ok(()),
        // Defense in depth: the brain never sends acting lines in guide, and
        // the client refuses them anyway (like the Swift Executor).
        Mode::Guide => Err("bad_command: guide mode never acts".into()),
        Mode::Background if !bound => Err("no_target_app".into()),
        Mode::Background => Ok(()),
        Mode::Drive if !drive_consent => Err("bad_command: drive needs consent".into()),
        Mode::Drive => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(escape: bool, t: f64) -> UserEvent {
        UserEvent {
            kind: UserEventKind::KeyDown { escape },
            tag: 0,
            t,
        }
    }

    #[test]
    fn escape_twice_within_a_second_kills() {
        let mut a = InputArbiter::new();
        assert_eq!(a.observe(key(true, 0.0), false), Decision::Ignore);
        assert_eq!(a.observe(key(true, 1.5), false), Decision::Ignore); // too slow: starts again
        assert_eq!(a.observe(key(true, 2.2), true), Decision::KillAll);
        assert!(a.kill.stopped());
    }

    #[test]
    fn agent_input_is_ignored_and_user_input_interrupts() {
        let mut a = InputArbiter::new();
        let ours = UserEvent {
            kind: UserEventKind::MouseDown,
            tag: EVENT_TAG,
            t: 0.0,
        };
        assert_eq!(a.observe(ours, true), Decision::Ignore);
        assert_eq!(
            a.observe(
                UserEvent {
                    kind: UserEventKind::MouseDown,
                    tag: 0,
                    t: 0.1
                },
                true
            ),
            Decision::Interrupt
        );
        assert_eq!(a.observe(key(false, 0.2), false), Decision::Ignore);
        let mv = |t| UserEvent {
            kind: UserEventKind::MouseMove,
            tag: 0,
            t,
        };
        assert_eq!(a.observe(mv(1.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.1), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.2), true), Decision::Interrupt);
    }

    #[test]
    fn modes_gate_commands() {
        assert!(check_mode(Mode::DryRun, Some(Mode::DryRun), false, false).is_ok());
        assert!(check_mode(Mode::DryRun, Some(Mode::Drive), true, true).is_err());
        assert_eq!(
            check_mode(Mode::Background, None, false, false),
            Err("no_target_app".into())
        );
        assert!(check_mode(Mode::Drive, None, false, true).is_err());
        assert!(check_mode(Mode::Drive, None, true, false).is_ok());
        assert!(
            check_mode(Mode::Guide, None, true, true).is_err(),
            "guide never acts, even bound and consented"
        );
        assert!(check_mode(Mode::Guide, Some(Mode::Guide), true, true).is_err());
        assert_eq!(ConfirmPolicy::default(), ConfirmPolicy::Deny);
    }
    #[test]
    fn pointer_rules_match_macos_tolerances() {
        assert_eq!(PointerRule::Sensitive.effective(Mode::Drive), PointerRule::Sensitive);
        assert_eq!(PointerRule::Assistive.effective(Mode::DryRun), PointerRule::Assistive);
        assert_eq!(
            PointerRule::Assistive.effective(Mode::Background),
            PointerRule::Standard
        );

        let mv = |x, y, t| UserEvent {
            kind: UserEventKind::MouseMoveAt { x, y },
            tag: 0,
            t,
        };
        // Sensitive interrupts on the 2nd motion event within 0.25 s.
        let mut s = InputArbiter::with_rule(PointerRule::Sensitive);
        assert_eq!(s.observe(mv(10.0, 10.0, 0.0), true), Decision::Ignore);
        assert_eq!(s.observe(mv(11.0, 10.0, 0.1), true), Decision::Interrupt);

        // Assistive ignores jitter < 48 px and interrupts on deliberate >= 48 px travel within 0.5 s.
        let mut a = InputArbiter::with_rule(PointerRule::Assistive);
        assert_eq!(a.observe(mv(100.0, 100.0, 0.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(110.0, 105.0, 0.1), true), Decision::Ignore);
        assert_eq!(a.observe(mv(120.0, 110.0, 0.2), true), Decision::Ignore); // ~22.4 px < 48 px
        assert_eq!(a.observe(mv(150.0, 100.0, 0.35), true), Decision::Interrupt); // 50 px >= 48 px
    }
}

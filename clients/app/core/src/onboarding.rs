//! The first-run flow as a pure state machine, so its gates are tested: pick a
//! model, what is sent, ready. (The Mac app's pages after the disclosure,
//! Permissions, Voice, Practice and Done, are facts on the last page here.)
//!
//! - `Agent` is passed only with a model that can run: a provider that needs a
//!   key has one.
//! - `Share` is a gate: nothing moves past it until the consent covers every
//!   company that would receive data.
//!
//! "Set up later" leaves from any page. It sends nothing: without a usable
//! model or the consent every request is refused (`ready::refusal`), and Home
//! says what is missing.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Agent,
    Share,
    Ready,
}

pub const STEPS: [Step; 3] = [Step::Agent, Step::Share, Step::Ready];

impl Step {
    pub fn key(self) -> &'static str {
        match self {
            Step::Agent => "agent",
            Step::Share => "share",
            Step::Ready => "ready",
        }
    }

    pub fn from_key(k: &str) -> Option<Step> {
        STEPS.into_iter().find(|s| s.key() == k)
    }

    fn next(self) -> Option<Step> {
        STEPS.get(self as usize + 1).copied()
    }

    fn prev(self) -> Option<Step> {
        (self as usize).checked_sub(1).map(|i| STEPS[i])
    }
}

/// What the app knows right now. Read fresh on every move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// The chosen model can run: its key is saved, or it needs none.
    pub model_ready: bool,
    /// The accepted consent covers everyone who would receive data now.
    pub consent_covered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub step: Step,
    pub finished: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Flow {
            step: Step::Agent,
            finished: false,
        }
    }
}

impl Flow {
    pub fn can_go_back(&self) -> bool {
        self.step != Step::Agent && !self.finished
    }

    pub fn can_continue(&self, f: Facts) -> bool {
        !self.finished
            && match self.step {
                Step::Agent => f.model_ready,
                Step::Share | Step::Ready => f.model_ready && f.consent_covered,
            }
    }

    /// May anything be sent (a frame, audio, a request to the model)? The dry
    /// run on the last page needs both the model and the consent.
    pub fn may_send(&self, f: Facts) -> bool {
        self.step == Step::Ready && f.model_ready && f.consent_covered
    }

    /// Continue. On the last page it finishes. False when refused.
    pub fn next(&mut self, f: Facts) -> bool {
        if !self.can_continue(f) {
            return false;
        }
        match self.step.next() {
            Some(n) => self.step = n,
            None => self.finished = true,
        }
        true
    }

    pub fn back(&mut self) -> bool {
        match self.step.prev() {
            Some(p) if self.can_go_back() => {
                self.step = p;
                true
            }
            _ => false,
        }
    }

    /// Leave the guide without finishing it.
    pub fn later(&mut self) {
        self.finished = true;
    }

    /// Where a first run left off, reached through the same moves and gates as
    /// by hand: without a model or the consent it stops where that is asked.
    pub fn resume(saved: Option<&str>, f: Facts) -> Flow {
        let mut flow = Flow::default();
        let Some(target) = saved.and_then(Step::from_key) else {
            return flow;
        };
        while flow.step < target && flow.next(f) {}
        flow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: Facts = Facts {
        model_ready: true,
        consent_covered: true,
    };
    const NO_CONSENT: Facts = Facts {
        consent_covered: false,
        ..OK
    };
    const NO_KEY: Facts = Facts {
        model_ready: false,
        ..OK
    };

    #[test]
    fn a_model_that_cannot_run_does_not_pass_the_first_page() {
        let mut f = Flow::default();
        assert!(!f.next(NO_KEY));
        assert_eq!(f.step, Step::Agent);
        assert!(f.next(NO_CONSENT));
        assert_eq!(f.step, Step::Share);
    }

    #[test]
    fn the_disclosure_is_a_gate_nothing_passes_without_consent() {
        let mut f = Flow::resume(Some("share"), NO_CONSENT);
        assert!(!f.next(NO_CONSENT));
        assert!(
            !f.may_send(NO_CONSENT) && !f.may_send(OK),
            "nothing is sent from this page"
        );
        assert!(f.next(OK));
        assert_eq!(f.step, Step::Ready);
    }

    #[test]
    fn the_dry_run_needs_the_model_and_the_consent_at_that_moment() {
        let f = Flow::resume(Some("ready"), OK);
        assert!(f.may_send(OK));
        assert!(!f.may_send(NO_KEY) && !f.may_send(NO_CONSENT));
    }

    #[test]
    fn the_last_page_finishes() {
        let mut f = Flow::resume(Some("ready"), OK);
        assert!(!f.next(NO_CONSENT) && !f.finished);
        assert!(f.next(OK));
        assert!(f.finished);
        assert!(!f.can_go_back() && !f.next(OK));
    }

    #[test]
    fn later_leaves_from_any_page_and_allows_nothing() {
        for step in STEPS {
            let mut f = Flow { step, finished: false };
            f.later();
            assert!(f.finished && !f.may_send(NO_KEY) && !f.may_send(NO_CONSENT));
        }
    }

    #[test]
    fn back_walks_one_page() {
        let mut f = Flow::resume(Some("ready"), OK);
        assert!(f.back());
        assert_eq!(f.step, Step::Share);
        assert!(f.back() && !f.back());
    }

    #[test]
    fn resume_stops_at_the_first_open_gate() {
        assert_eq!(Flow::resume(Some("ready"), NO_KEY).step, Step::Agent);
        assert_eq!(Flow::resume(Some("ready"), NO_CONSENT).step, Step::Share);
        assert_eq!(Flow::resume(Some("ready"), OK).step, Step::Ready);
        assert_eq!(Flow::resume(Some("nonsense"), OK).step, Step::Agent);
        assert_eq!(Flow::resume(None, OK).step, Step::Agent);
    }

    #[test]
    fn keys_round_trip() {
        for s in STEPS {
            assert_eq!(Step::from_key(s.key()), Some(s));
        }
    }
}

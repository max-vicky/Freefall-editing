//! Native counterpart of FreefallCore/Onboarding.swift and FreefallApp/Onboarding*.swift.
//! The first two pages share the Agent tab. Disclosure and permissions are gates.
//! Only Practice's separately labelled dry run can send a real frame.

use freefall_client_core::protocol::Mode;

use super::brain;
use super::choice;
use super::disclosure;
use super::draw::{Align, FieldId, Glyph, Hit, Input, Measure, Op, Paint, Rect, Scene, Setting};
use super::first_look::FirstLook;
use super::keycheck::{Draft, Phase, Verdict};
use super::speech_models::{SpeechInstall, SpeechModelState};
use super::store::{CaptureMode, VoiceEngine};
use super::theme::{Appearance, BuddyState, Font, Rgba, hex};

pub const WIDTH: f32 = 720.0;
pub const HEIGHT: f32 = 700.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Agent,
    Share,
    Permissions,
    Voice,
    Practice,
}

impl Step {
    pub const ALL: [Step; 5] = [Step::Agent, Step::Share, Step::Permissions, Step::Voice, Step::Practice];

    pub fn tab(self) -> Option<usize> {
        match self {
            Step::Agent | Step::Share => Some(0),
            Step::Permissions => Some(1),
            Step::Voice => Some(2),
            Step::Practice => None,
        }
    }

    /// Stable words, not positions. Read earlier Windows preview settings too.
    pub fn key(self) -> &'static str {
        match self {
            Step::Agent => "agent",
            Step::Share => "share",
            Step::Permissions => "permissions",
            Step::Voice => "voice",
            Step::Practice => "practice",
        }
    }

    pub fn from_key(key: &str) -> Option<Step> {
        match key {
            "welcome" | "model" => Some(Step::Agent),
            "modes" | "firstTry" => Some(Step::Practice),
            _ => Step::ALL.into_iter().find(|s| s.key() == key),
        }
    }

    pub fn is_gate(self) -> bool {
        self == Step::Share || self == Step::Permissions
    }

    fn next(self) -> Option<Step> {
        Step::ALL.get(self as usize + 1).copied()
    }

    fn previous(self) -> Option<Step> {
        (self as usize).checked_sub(1).map(|i| Step::ALL[i])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    pub step: Step,
    seen: Vec<Step>,
    pub finished: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Flow {
            step: Step::Agent,
            seen: vec![Step::Agent],
            finished: false,
        }
    }
}

impl Flow {
    pub fn seen(&self, s: Step) -> bool {
        self.seen.contains(&s)
    }

    pub fn can_go_back(&self) -> bool {
        self.step != Step::Agent && !self.finished
    }

    /// Skip never bypasses the disclosure or permissions.
    pub fn can_skip(&self) -> bool {
        matches!(self.step, Step::Agent | Step::Voice) && !self.finished
    }

    /// `consent`: the accepted disclosure covers everyone who would receive data.
    pub fn can_continue(&self, consent: bool) -> bool {
        !self.finished
            && match self.step {
                Step::Share => consent,
                Step::Practice => self.can_finish(consent),
                _ => true,
            }
    }

    /// May anything be sent (a frame, audio, a request to the model)? Only
    /// after the disclosure was shown and accepted for everyone.
    pub fn may_send(&self, consent: bool) -> bool {
        consent && self.seen(Step::Share) && self.step > Step::Share
    }

    /// Done needs the consent and the permissions page shown.
    pub fn can_finish(&self, consent: bool) -> bool {
        consent && self.seen(Step::Share) && self.seen(Step::Permissions)
    }

    pub fn can_enter(&self, s: Step, consent: bool) -> bool {
        s <= Step::Share || (consent && self.seen(Step::Share))
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        if !self.seen.contains(&s) {
            self.seen.push(s);
        }
    }

    /// Continue; on the last page it finishes. False when refused.
    pub fn next(&mut self, consent: bool, permissions_granted: bool) -> bool {
        if !self.can_continue(consent) {
            return false;
        }
        let Some(n) = self.step.next() else {
            self.finished = true;
            return true;
        };
        if !self.can_enter(n, consent) {
            return false;
        }
        self.go(n);
        if n == Step::Permissions && permissions_granted {
            // Count Permissions as seen, including on a relaunch after a grant.
            self.go(Step::Voice);
        }
        true
    }

    pub fn back(&mut self) -> bool {
        match self.step.previous().filter(|_| self.can_go_back()) {
            Some(p) => {
                self.go(p);
                true
            }
            None => false,
        }
    }

    /// Where Skip goes: the next gate, else `Practice`. Never past a gate.
    pub fn skip_target(&self) -> Option<Step> {
        if !self.can_skip() {
            return None;
        }
        Step::ALL
            .into_iter()
            .find(|s| *s > self.step && s.is_gate())
            .or(Some(Step::Practice))
    }

    pub fn skip(&mut self, consent: bool) -> bool {
        match self.skip_target().filter(|t| self.can_enter(*t, consent)) {
            Some(t) => {
                self.go(t);
                true
            }
            None => false,
        }
    }

    /// Where a first run left off, reached through the same moves and gates
    /// as by hand: without the consent it stops at the disclosure.
    pub fn resume(saved: Option<&str>, consent: bool, permissions_granted: bool) -> Flow {
        let mut f = Flow::default();
        if let Some(target) = saved.and_then(Step::from_key) {
            while f.step < target && f.next(consent, permissions_granted) {}
        }
        f
    }

    /// Walk straight to `step` with consent given (tests & previews).
    pub fn walked(to: Step) -> Flow {
        let mut f = Flow::default();
        while f.step < to && f.next(true, false) {}
        f
    }
}

pub const MANUAL_PROVIDERS: [(&str, &str); 6] = [
    ("OpenAI", "OpenAI"),
    ("Anthropic", "Anthropic"),
    ("Gemini", "Gemini"),
    ("OpenRouter", "OpenRouter"),
    ("DeepSeek", "DeepSeek"),
    ("Local", "Ollama"),
];

/// SwiftUI spring(response:dampingFraction:) at time t, unit step, zero initial velocity.
fn spring(t: f64, response: f64, damping: f64) -> f32 {
    let frequency = std::f64::consts::TAU / response;
    let damped = frequency * (1.0 - damping * damping).sqrt();
    let w = t * damped;
    (1.0 - (-damping * frequency * t).exp() * (w.cos() + damping * frequency / damped * w.sin())) as f32
}

/// Render the old and new pages while navigating. No hidden hit targets or real
/// edit controls over moving content. The native fields return as it settles.
pub fn transition(old: &Scene, incoming: &mut Scene, elapsed: f64, reduce_motion: bool) -> bool {
    let p = if reduce_motion {
        if elapsed >= 0.15 {
            return false;
        }
        (1.0 - (1.0 - elapsed / 0.15).powi(2)) as f32
    } else {
        if elapsed >= 0.58 {
            return false;
        }
        spring(elapsed, 0.5, 0.88)
    };
    let opacity = p.clamp(0.0, 1.0);
    let shift = if reduce_motion { 0.0 } else { WIDTH };
    let mut ops = Vec::with_capacity(old.ops.len() + incoming.ops.len() + 4);
    ops.push(Op::Layer {
        shift_x: -shift * p,
        opacity: 1.0 - opacity,
    });
    ops.extend_from_slice(&old.ops);
    ops.push(Op::EndLayer);
    ops.push(Op::Layer {
        shift_x: shift * (1.0 - p),
        opacity,
    });
    ops.append(&mut incoming.ops);
    ops.push(Op::EndLayer);
    incoming.ops = ops;
    incoming.inputs.clear();
    incoming.hits.clear();
    true
}

/// The scripted first try: Background mode on a practice directory drawn
/// in the window. No model, no capture, no input is sent anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Guide {
    #[default]
    Idle,
    Asked,
    ClickField,
    Typing,
    PressSearch,
    Done,
}

impl Guide {
    pub const SCRIPT: [Guide; 5] = [
        Guide::Asked,
        Guide::ClickField,
        Guide::Typing,
        Guide::PressSearch,
        Guide::Done,
    ];

    pub fn running(self) -> bool {
        !matches!(self, Guide::Idle | Guide::Done)
    }

    pub fn caption(self) -> &'static str {
        match self {
            Guide::Idle => "Watch it search a practice app.",
            Guide::Asked => "You said: search the directory for Jev.",
            Guide::ClickField => "Clicking the search field",
            Guide::Typing => "Typing Jev",
            Guide::PressSearch => "Pressing Search",
            Guide::Done => "Done. Your pointer never moved.",
        }
    }

    pub fn period(reduce_motion: bool) -> f64 {
        if reduce_motion { 0.7 } else { 1.1 }
    }

    fn target(self) -> (f32, f32) {
        match self {
            Guide::Idle | Guide::Asked => (610.0, 116.0),
            Guide::ClickField | Guide::Typing => (316.0, 77.0),
            Guide::PressSearch | Guide::Done => (470.0, 83.0),
        }
    }

    fn position(self, elapsed: Option<f64>, reduced: bool) -> (f32, f32) {
        let (x, y) = self.target();
        let Some(t) = elapsed.filter(|_| !reduced) else {
            return (x, y);
        };
        let period = Self::period(false);
        let (px, py) = Self::at(t - period, false).target();
        let progress = spring(t % period, 0.6, 0.8);
        (px + (x - px) * progress, py + (y - py) * progress)
    }

    /// The phase `t` seconds after Show me (1.1 s each, as on macOS).
    pub fn at(t: f64, reduce_motion: bool) -> Guide {
        if t < 0.0 {
            return Guide::Idle;
        }
        let i = (t / Self::period(reduce_motion)) as usize;
        Guide::SCRIPT[i.min(Guide::SCRIPT.len() - 1)]
    }
}

/// The practice dry run on your own screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Demo {
    #[default]
    Idle,
    Running,
    Done {
        planned: usize,
    },
    Failed(String),
}

pub const INSTANT_DEMO: &str = "scroll down";
pub const DRY_RUN_TEXT: &str =
    "Find the most obvious button on screen and say what it does. Dry run: do not change anything.";

/// The first-run colours (every text pair at least WCAG AA, matching macOS `OnboardingStyle.swift`).
#[derive(Debug, Clone, Copy)]
pub struct Ob {
    pub ink: Rgba,
    pub ink2: Rgba,
    pub surface: Rgba,
    pub card: Rgba,
    pub card_on: Rgba,
    pub action: Rgba,
    pub action_text: Rgba,
    pub accent_text: Rgba,
    pub ok: Rgba,
    pub line: Rgba,
    pub hero_ink: Rgba,
    pub sky: [Rgba; 4],
}

impl Ob {
    pub fn new(a: Appearance) -> Ob {
        let dark = a == Appearance::Dark;
        let c = |l: u32, d: u32| hex(if dark { d } else { l }, 1.0);
        Ob {
            ink: c(0x15171C, 0xF3F4F7),
            ink2: c(0x50555F, 0xB4B9C4),
            surface: c(0xFFFFFF, 0x17191F),
            card: c(0xF6F7F9, 0x22252D),
            card_on: c(0xFFF3EE, 0x3A2620),
            action: hex(0xC93C12, 1.0),
            action_text: Rgba::WHITE,
            accent_text: c(0xB33A10, 0xFF9A78),
            ok: c(0x137A50, 0x4FD39A),
            line: c(0xD5D8DE, 0x3A3E48),
            hero_ink: c(0x15171C, 0xFFFFFF),
            sky: if dark {
                [
                    hex(0x121A33, 1.0),
                    hex(0x1E2747, 1.0),
                    hex(0x3B2E4A, 1.0),
                    hex(0x5A3542, 1.0),
                ]
            } else {
                [
                    hex(0xA9C6F2, 1.0),
                    hex(0xD3DCEF, 1.0),
                    hex(0xF8D9C2, 1.0),
                    hex(0xF6BE9E, 1.0),
                ]
            },
        }
    }
}

/// Everything a page shows.
pub struct Setup<'a> {
    pub flow: &'a Flow,
    pub provider: &'a str,
    pub model: &'a str,
    pub key_saved: &'a dyn Fn(&str) -> bool,
    pub manual_open: bool,
    pub first_look: &'a FirstLook,
    pub first_look_available: bool,
    pub speech: &'a SpeechInstall,
    pub speech_model: &'a str,
    pub reduce_motion: bool,
    pub guide_elapsed: Option<f64>,
    /// Who receives data with the selected model.
    pub recipients: &'a [String],
    pub disclosure: &'a str,
    pub disclosure_new: Option<&'a str>,
    pub consent: bool,
    pub capture_mode: CaptureMode,
    pub private_app: &'a str,
    pub sending_text: &'a str,
    pub draft: &'a Draft,
    /// Acting in apps, screen capture, microphone (`PERMISSIONS` order).
    pub grants: [bool; 3],
    pub check: Phase,
    pub mode: Mode,
    pub confirm_risky: bool,
    pub voice_local: bool,
    pub cloud_speech: bool,
    pub voice_on: bool,
    pub voice_engine: VoiceEngine,
    pub talk_hotkey: &'a str,
    pub open_at_sign_in: bool,
    pub memory_enabled: bool,
    pub hotkey: &'a str,
    pub hotkey_note: Option<&'a str>,
    pub guide: Guide,
    pub demo: &'a Demo,
    pub demo_note: Option<&'a str>,
    pub clock: f64,
    pub hover: Option<Hit>,
    pub scroll: f32,
    /// The window's height (shorter screens scroll the middle).
    pub height: f32,
}

impl Setup<'_> {
    fn chosen(&self) -> brain::Provider {
        brain::provider(self.provider)
    }

    fn has_key(&self) -> bool {
        let p = self.chosen();
        p.key_account.is_none_or(|a| (self.key_saved)(a))
    }

    pub fn primary_title(&self) -> &'static str {
        match self.flow.step {
            Step::Share => "I understand",
            Step::Practice => "Done",
            _ => "Continue",
        }
    }

    pub fn primary_enabled(&self) -> bool {
        match self.flow.step {
            Step::Share => !(self.capture_mode == CaptureMode::App && self.private_app.trim().is_empty()),
            Step::Practice => self.flow.can_finish(self.consent),
            _ => true,
        }
    }

    pub fn demo_line(&self) -> Option<String> {
        match self.demo {
            Demo::Idle => None,
            Demo::Running => Some(self.demo_note.unwrap_or("Planning on your screen").to_string()),
            Demo::Done { planned } => Some(if self.demo_note == Some("instant") {
                "Ran instantly. Dry run, nothing moved.".into()
            } else {
                format!(
                    "Planned {planned} step{}. Nothing was clicked.",
                    if *planned == 1 { "" } else { "s" }
                )
            }),
            Demo::Failed(why) => Some(why.clone()),
        }
    }
}

/// One row of the permissions page.
pub struct Permission {
    pub glyph: Glyph,
    pub name: &'static str,
    pub why: &'static str,
    pub word: &'static str,
    /// The Windows Settings page that controls it (`ms-settings:`), if any.
    pub settings: Option<&'static str>,
}

pub const PERMISSIONS: [Permission; 3] = [
    Permission {
        glyph: Glyph::Hand,
        name: "Accessibility",
        why: "Press buttons and type for you. Stops the moment you touch the mouse.",
        word: "Act",
        settings: None,
    },
    Permission {
        glyph: Glyph::Screen,
        name: "Screen Recording",
        why: "See your screen, so it knows where to click.",
        word: "See",
        settings: Some("ms-settings:privacy-graphicscaptureprogrammatic"),
    },
    Permission {
        glyph: Glyph::Mic,
        name: "Microphone",
        why: "Hear you while you hold the talk keys.",
        word: "Hear",
        settings: Some("ms-settings:privacy-microphone"),
    },
];

fn copy(u: &Setup) -> (&'static str, &'static str) {
    match u.flow.step {
        Step::Agent => (
            "Pick your agent",
            "It plans every step. Use a key already on this PC, or set one up.",
        ),
        Step::Share => ("What is sent, and to whom", "Nothing leaves your PC until you agree."),
        Step::Permissions if u.grants.iter().all(|&g| g) => (
            "All allowed",
            "Freefall can see, hear and act. Nothing more to do here.",
        ),
        Step::Permissions => (
            "Let Freefall see, hear and act",
            "Allowed ones fold away. Each button opens the right page in Windows Settings.",
        ),
        Step::Voice => (
            "Talk to it",
            "Pick a speech model to keep your voice on this PC. Answers appear written on screen.",
        ),
        Step::Practice => (
            "Try it safely",
            "Optional. A practice app, right here. Nothing on your PC is touched.",
        ),
    }
}

fn hero_height(step: Step) -> f32 {
    match step {
        Step::Agent | Step::Voice => 0.0,
        Step::Share => 160.0,
        Step::Permissions => 132.0,
        Step::Practice => 168.0,
    }
}

const TITLE: Font = Font::ui(28.0, 700);
const SUBTITLE: Font = Font::ui(15.0, 400);
const BODY_MEDIUM: Font = Font::ui(13.0, 500);
const BODY_SEMI: Font = Font::ui(13.0, 600);
const BODY_BOLD: Font = Font::ui(13.0, 700);
const CALLOUT: Font = Font::ui(12.0, 400);
const CALLOUT_SEMI: Font = Font::ui(12.0, 600);
const TITLE3: Font = Font::ui(15.0, 500);
const TITLE3_SEMI: Font = Font::ui(15.0, 600);
const MONO_SMALL: Font = Font {
    size: 12.0,
    weight: 400,
    mono: true,
};

struct Pen<'a> {
    s: Scene,
    o: Ob,
    ms: &'a dyn Measure,
    hover: Option<Hit>,
}

impl Pen<'_> {
    fn hovered(&self, h: Hit) -> bool {
        self.hover == Some(h)
    }

    fn text_h(&self, text: &str, font: Font, w: f32) -> f32 {
        self.ms.height(text, font, w).ceil()
    }

    fn width(&self, text: &str, font: Font) -> f32 {
        self.ms.width(text, font).ceil() + 1.0
    }

    fn para(&mut self, x: f32, y: f32, w: f32, text: &str, font: Font, color: Rgba) -> f32 {
        let h = self.text_h(text, font, w);
        self.s.wrapped(Rect::new(x, y, w, h), text, font, color);
        y + h
    }

    fn primary(&mut self, right: f32, cy: f32, title: &str, enabled: bool) -> Rect {
        let w = self.width(title, BODY_BOLD) + 40.0;
        let r = Rect::new(right - w, cy - 19.0, w, 38.0);
        let a = if enabled { 1.0 } else { 0.45 };
        let fill = if enabled && self.hovered(Hit::Primary) {
            self.o.action.opacity(0.9)
        } else {
            self.o.action.opacity(a)
        };
        self.s.fill(r, 10.0, fill);
        self.s.text(
            r,
            title,
            BODY_BOLD,
            self.o.action_text.opacity(a.max(0.8)),
            Align::Center,
        );
        if enabled {
            self.s.hit_area(r, Hit::Primary);
        }
        r
    }

    fn secondary(&mut self, x: f32, cy: f32, title: &str, glyph: Option<Glyph>, hit: Hit, enabled: bool) -> Rect {
        let gw = if glyph.is_some() { 16.0 } else { 0.0 };
        let w = self.width(title, BODY_SEMI) + 32.0 + gw;
        let r = Rect::new(x, cy - 18.0, w, 36.0);
        let a = if enabled { 1.0 } else { 0.45 };
        let fill = if enabled && self.hovered(hit) {
            self.o.line.opacity(0.5).over(self.o.card)
        } else {
            self.o.card
        };
        self.s.fill(r, 10.0, fill.opacity(a));
        self.s.stroke(r.inset(0.5, 0.5), 10.0, self.o.line.opacity(a), 1.0);
        if let Some(g) = glyph {
            self.s.glyph(g, r.x + 16.0 + 5.0, cy, 10.0, self.o.ink.opacity(a));
        }
        self.s.text(
            Rect::new(r.x + 16.0 + gw, r.y, w - 32.0 - gw + 2.0, r.h),
            title,
            BODY_SEMI,
            self.o.ink.opacity(a),
            Align::Leading,
        );
        if enabled {
            self.s.hit_area(r, hit);
        }
        r
    }

    fn text_button(&mut self, x: f32, cy: f32, title: &str, accent: bool, hit: Hit, enabled: bool) -> Rect {
        let w = self.width(title, BODY_MEDIUM) + 8.0;
        let r = Rect::new(x, cy - 13.0, w, 26.0);
        let base = if accent { self.o.accent_text } else { self.o.ink2 };
        let c = if !enabled {
            base.opacity(0.45)
        } else if self.hovered(hit) {
            if accent { base.opacity(0.75) } else { self.o.ink }
        } else {
            base
        };
        self.s.text(r.inset(4.0, 0.0), title, BODY_MEDIUM, c, Align::Leading);
        if enabled {
            self.s.hit_area(r, hit);
        }
        r
    }

    fn segments_xy(&mut self, x: f32, y: f32, options: &[(&str, bool, Hit)]) -> (f32, f32) {
        let mut cx = x;
        for (title, on, hit) in options {
            let font = if *on { CALLOUT_SEMI } else { CALLOUT };
            let gw = if *on { 15.0 } else { 0.0 };
            let w = self.width(title, font) + 24.0 + gw;
            let r = Rect::new(cx, y, w, 30.0);
            if *on {
                self.s.fill(r, 15.0, self.o.action);
                self.s
                    .glyph(Glyph::Check, r.x + 12.0 + 5.0, r.mid_y(), 9.0, self.o.action_text);
            } else {
                let fill = if self.hovered(*hit) {
                    self.o.card
                } else {
                    self.o.surface
                };
                self.s.fill(r, 15.0, fill);
                self.s.stroke(r.inset(0.5, 0.5), 14.5, self.o.line, 1.0);
            }
            self.s.text(
                Rect::new(r.x + 12.0 + gw, r.y, w - 24.0 - gw + 2.0, r.h),
                *title,
                font,
                if *on { self.o.action_text } else { self.o.ink },
                Align::Leading,
            );
            self.s.hit_area(r, *hit);
            cx += w + 4.0;
        }
        (cx, y + 30.0)
    }

    fn segments(&mut self, x: f32, y: f32, options: &[(&str, bool, Hit)]) -> f32 {
        self.segments_xy(x, y, options).1
    }

    fn status_tag(&mut self, x: f32, cy: f32, on: bool, text: &str) -> Rect {
        let w = self.width(text, CALLOUT_SEMI) + 20.0 + 18.0;
        let r = Rect::new(x, cy - 13.0, w, 26.0);
        let c = if on { self.o.ok } else { self.o.ink2 };
        self.s.fill(r, 13.0, self.o.surface);
        self.s
            .stroke(r.inset(0.5, 0.5), 12.5, if on { self.o.ok } else { self.o.line }, 1.0);
        self.check_circle(r.x + 10.0 + 6.5, cy, on, c);
        self.s.text(
            Rect::new(r.x + 10.0 + 18.0, r.y, w - 28.0, r.h),
            text,
            CALLOUT_SEMI,
            c,
            Align::Leading,
        );
        r
    }

    fn check_circle(&mut self, cx: f32, cy: f32, on: bool, c: Rgba) {
        if on {
            self.s.circle(cx, cy, 6.5, Some(c), None);
            self.s.glyph(Glyph::Check, cx, cy, 6.5, self.o.surface);
        } else {
            self.s.circle(cx, cy, 6.0, None, Some((c, 1.3)));
        }
    }

    fn keycap(&mut self, x: f32, cy: f32, text: &str, small: bool) -> f32 {
        let font = if small { CALLOUT_SEMI } else { TITLE3_SEMI };
        let (pad, min_w, h) = if small { (7.0, 32.0, 26.0) } else { (12.0, 44.0, 40.0) };
        let w = (self.width(text, font) + 2.0 * pad).max(min_w);
        let r = Rect::new(x, cy - h / 2.0, w, h);
        self.s.fill(r.offset(0.0, 2.0), 9.0, Rgba::BLACK.opacity(0.08));
        self.s.fill(r, 9.0, self.o.surface);
        self.s.stroke(r.inset(0.5, 0.5), 9.0, self.o.line, 1.0);
        self.s.text(r, text, font, self.o.ink, Align::Center);
        w
    }

    fn field(&mut self, r: Rect, id: FieldId, secret: bool, mono: bool, placeholder: &str, value: &str) {
        self.s.fill(r, 6.0, self.o.surface);
        self.s.stroke(r.inset(0.5, 0.5), 6.0, self.o.line, 1.0);
        self.s.hit_area(r, Hit::Input(id));
        self.s.inputs.push(Input {
            id,
            rect: r,
            secret,
            mono,
            placeholder: placeholder.to_string(),
            value: value.to_string(),
        });
    }

    fn popup_button(&mut self, r: Rect, text: &str, placeholder: bool, hit: Hit) {
        let fill = if self.hovered(hit) { self.o.card } else { self.o.surface };
        self.s.fill(r, 6.0, fill);
        self.s.stroke(r.inset(0.5, 0.5), 6.0, self.o.line, 1.0);
        self.s.text(
            Rect::new(r.x + 10.0, r.y, r.w - 30.0, r.h),
            text,
            BODY_MEDIUM,
            if placeholder { self.o.ink2 } else { self.o.ink },
            Align::Leading,
        );
        self.s
            .glyph(Glyph::Updown, r.right() - 12.0, r.mid_y(), 9.0, self.o.ink2);
        self.s.hit_area(r, hit);
    }

    #[allow(clippy::too_many_arguments)]
    fn switch(&mut self, x: f32, y: f32, w: f32, title: &str, detail: Option<&str>, on: bool, s: Setting) -> f32 {
        let tw = w - 38.0 - 12.0 - 30.0;
        let mut bottom = y + 17.0;
        self.s
            .text(Rect::new(x, y, tw, 17.0), title, BODY_SEMI, self.o.ink, Align::Leading);
        if let Some(d) = detail {
            bottom = self.para(x, y + 19.0, tw, d, CALLOUT, self.o.ink2);
        }
        let cy = (y + bottom) / 2.0;
        let track = Rect::new(x + w - 38.0, cy - 11.0, 38.0, 22.0);
        self.s.text(
            Rect::new(track.x - 34.0, track.y, 28.0, 22.0),
            if on { "On" } else { "Off" },
            CALLOUT_SEMI,
            self.o.ink2,
            Align::Trailing,
        );
        self.s.fill(track, 11.0, if on { self.o.action } else { self.o.line });
        let kx = if on { track.right() - 11.0 } else { track.x + 11.0 };
        self.s.push(Op::Shadow {
            rect: Rect::new(kx - 9.0, cy - 9.0, 18.0, 18.0),
            radius: 9.0,
            color: Rgba::BLACK.opacity(0.2),
            blur: 1.0,
            dy: 0.5,
        });
        self.s.circle(kx, cy, 9.0, Some(Rgba::WHITE), None);
        self.s
            .hit_area(Rect::new(x, y - 4.0, w, bottom - y + 8.0), Hit::Toggle(s));
        bottom
    }
}

/// Swift's 28+6 point progress capsule. These are read-only indicators.
fn top_bar(pen: &mut Pen, step: Step) {
    let o = pen.o;
    let cy = 22.0 + 17.0;
    pen.s.text(
        Rect::new(28.0, 22.0, 150.0, 34.0),
        "Freefall",
        Font::ui(15.0, 700),
        o.ink,
        Align::Leading,
    );
    let labels = ["Agent", "Permissions", "Voice"];
    let tabs = labels.map(|name| pen.width(name, CALLOUT_SEMI) + 24.0 + 10.0 + 5.0);
    let width = tabs.iter().sum::<f32>() + 2.0 * 2.0 + 6.0;
    let track = Rect::new(WIDTH - 28.0 - width, 22.0, width, 34.0);
    pen.s.fill(track, 17.0, o.card);
    pen.s.stroke(track.inset(0.5, 0.5), 16.5, o.line, 1.0);
    let mut x = track.x + 3.0;
    for (i, name) in labels.iter().enumerate() {
        let current = step.tab() == Some(i);
        let done = step.tab().is_none_or(|n| i < n);
        let color = if current { o.action_text } else { o.ink2 };
        let r = Rect::new(x, 25.0, tabs[i], 28.0);
        if current {
            pen.s.fill(r, 14.0, o.action);
        }
        if done {
            pen.s.glyph(Glyph::Check, x + 17.0, cy, 10.0, color);
        } else {
            pen.s.text(
                Rect::new(x + 12.0, r.y, 10.0, r.h),
                (i + 1).to_string(),
                Font::ui(12.0, 700),
                color,
                Align::Center,
            );
        }
        let weight = if current { 600 } else { 500 };
        pen.s.text(
            Rect::new(x + 27.0, r.y, r.w - 37.0, r.h),
            *name,
            Font::ui(12.0, weight),
            color,
            Align::Leading,
        );
        x = r.right() + 2.0;
    }
}

/// Body hits are clipped independently of the pinned footer. Native child
/// windows cannot inherit Direct2D clipping, so create them only when visible.
pub fn layout(u: &Setup, o: Ob, ms: &dyn Measure) -> (Scene, f32) {
    let height = u.height.max(320.0);
    let mut pen = Pen {
        s: Scene {
            width: WIDTH,
            height,
            ..Scene::default()
        },
        o,
        ms,
        hover: u.hover,
    };
    pen.s.fill(Rect::new(0.0, 0.0, WIDTH, height), 0.0, o.surface);
    top_bar(&mut pen, u.flow.step);
    let band = Rect::new(0.0, 68.0, WIDTH, hero_height(u.flow.step));
    if band.h > 0.0 {
        pen.s.push(Op::RoundRect {
            rect: band,
            radius: 0.0,
            fill: Some(Paint::Stops(o.sky)),
            stroke: None,
        });
        pen.s.push(Op::Clip(Some(band)));
        match u.flow.step {
            Step::Share => {
                let app = (u.capture_mode == CaptureMode::App).then(|| {
                    if u.private_app.trim().is_empty() {
                        "One app"
                    } else {
                        u.private_app.trim()
                    }
                });
                share_art(&mut pen, band, u.recipients, app);
            }
            Step::Permissions => permissions_art(&mut pen, band, u.grants),
            Step::Practice => practice_stage(&mut pen, band, u),
            Step::Agent | Step::Voice => {}
        }
        pen.s.push(Op::Clip(None));
    }
    let footer_top = height - 67.0;
    let view = Rect::new(0.0, band.bottom(), WIDTH, (footer_top - band.bottom()).max(0.0));
    pen.s.push(Op::Clip(Some(view)));
    let x = 40.0;
    let w = WIDTH - 80.0;
    let (title, subtitle) = copy(u);
    let mut y = pen.para(x, view.y + 14.0 - u.scroll, w, title, TITLE, o.ink) + 6.0;
    y = pen.para(x, y, w, subtitle, SUBTITLE, o.ink2) + 14.0;
    y = match u.flow.step {
        Step::Agent => agent_page(&mut pen, u, x, y, w),
        Step::Share => share_page(&mut pen, u, x, y, w),
        Step::Permissions => permissions_page(&mut pen, u, x, y, w),
        Step::Voice => voice_page(&mut pen, u, x, y, w),
        Step::Practice => practice_page(&mut pen, u, x, y, w),
    } + 12.0;
    pen.s.push(Op::Clip(None));
    let content = y + u.scroll - view.y;
    let max_scroll = (content - view.h).max(0.0);
    pen.s.hits.retain_mut(|(r, h)| {
        let bottom = r.bottom().min(view.bottom());
        if matches!(h, Hit::Input(_)) && (r.y < view.y || r.bottom() > view.bottom()) {
            return false;
        }
        r.y = r.y.max(view.y);
        r.h = bottom - r.y;
        r.h > 0.0
    });
    pen.s
        .inputs
        .retain(|f| f.rect.y >= view.y && f.rect.bottom() <= view.bottom());
    footer(&mut pen, u, footer_top);
    (pen.s, max_scroll)
}

fn footer(pen: &mut Pen, u: &Setup, top: f32) {
    let o = pen.o;
    pen.s.hline(top, 0.0, WIDTH, o.line);
    let cy = top + 34.0;
    if u.flow.can_go_back() {
        let r = pen.text_button(40.0, cy, "   Back", false, Hit::Back, true);
        let c = if pen.hovered(Hit::Back) { o.ink } else { o.ink2 };
        pen.s.glyph(Glyph::ChevronLeft, r.x + 8.0, cy, 9.0, c);
    }
    let mut right = WIDTH - 40.0;
    let p = pen.primary(right, cy, u.primary_title(), u.primary_enabled());
    right = p.x - 14.0;
    if u.flow.can_skip() {
        let w = pen.width("Skip", BODY_MEDIUM) + 8.0;
        let r = pen.text_button(right - w, cy, "Skip", false, Hit::Skip, true);
        right = r.x - 14.0;
    }
    let note = match u.flow.step {
        Step::Permissions => Some(format!("{} of 3 allowed", u.grants.iter().filter(|g| **g).count())),
        Step::Practice if !u.flow.can_finish(u.consent) => Some("Agree to what is sent first".to_string()),
        _ => None,
    };
    if let Some(t) = note {
        let w = pen.width(&t, Font::ui(12.0, 500));
        pen.s.text(
            Rect::new(right - w, cy - 10.0, w, 20.0),
            t,
            Font::ui(12.0, 500),
            o.ink2,
            Align::Trailing,
        );
    }
}

// OnboardingAgentStep.swift. Freefall's current brain declines unverified
// sign-in tools on Windows. Keep their status visible without probing PATH.
fn agent_page(pen: &mut Pen, u: &Setup, x: f32, mut y: f32, w: f32) -> f32 {
    let o = pen.o;
    if u.first_look_available || *u.first_look != FirstLook::Idle {
        let title = if *u.first_look == FirstLook::Idle {
            "See it work first: try “scroll down”"
        } else {
            "Try “scroll down” again"
        };
        let b = pen.text_button(
            x - 4.0,
            y + 13.0,
            title,
            true,
            Hit::FirstLook,
            u.first_look_available && *u.first_look != FirstLook::Running,
        );
        let right = b.right() + 10.0;
        let h = u.first_look.line().map_or(0.0, |line| {
            pen.para(right, y, x + w - right, &line, CALLOUT, o.ink2) - y
        });
        y += h.max(26.0) + 16.0;
    }
    y = pen.para(x, y, w, "Signed in on this PC", BODY_SEMI, o.ink) + 8.0;
    y = pen.para(
        x,
        y,
        w,
        "Signed-in agents are unavailable on Windows. Set up a provider below.",
        CALLOUT,
        o.ink2,
    ) + 16.0;
    let glyph = if u.manual_open {
        Glyph::ChevronDown
    } else {
        Glyph::ChevronRight
    };
    let disclosure = Hit::ToggleManual;
    let color = if pen.hovered(disclosure) { o.ink } else { o.ink2 };
    pen.s.glyph(glyph, x + 5.0, y + 13.0, 10.0, color);
    let tw = pen.width("Configure manually", BODY_MEDIUM);
    pen.s.text(
        Rect::new(x + 16.0, y, tw + 2.0, 26.0),
        "Configure manually",
        BODY_MEDIUM,
        color,
        Align::Leading,
    );
    pen.s.hit_area(Rect::new(x - 4.0, y, tw + 26.0, 26.0), disclosure);
    y += 26.0;
    if u.manual_open {
        y += 10.0;
        let start = y;
        let first = pen.s.ops.len();
        let (left, width) = (x + 14.0, w - 28.0);
        let choices: Vec<_> = MANUAL_PROVIDERS
            .iter()
            .enumerate()
            .map(|(i, (value, title))| (*title, *value == u.provider, Hit::Provider(i)))
            .collect();
        y = pen.segments(left, y + 14.0, &choices);
        if MANUAL_PROVIDERS.iter().any(|(name, _)| *name == u.provider) {
            y += 10.0;
            if u.provider == "Local" {
                let name = super::settings::local_model_hint(u.model);
                y = pen.para(left, y, width, &name, CALLOUT, o.ink2);
            } else {
                y = key_row(pen, u, left, y, width);
            }
            y += 10.0;
            let mw = pen.width("Model", CALLOUT_SEMI);
            pen.s.text(
                Rect::new(left, y, mw + 3.0, 28.0),
                "Model",
                CALLOUT_SEMI,
                o.ink2,
                Align::Leading,
            );
            pen.field(
                Rect::new(left + mw + 10.0, y, 220.0, 28.0),
                FieldId::Model,
                false,
                true,
                "Model",
                u.model,
            );
            y += 38.0;
            for line in super::settings::benchmark_lines(u.provider, u.model) {
                y = pen.para(left, y, width, &line, Font::CAPTION, o.ink2) + 2.0;
            }
            y = pen.para(
                left,
                y + 8.0,
                width,
                &disclosure::data_line(u.recipients),
                CALLOUT_SEMI,
                o.ink,
            );
        }
        y += 14.0;
        pen.s.ops.insert(
            first,
            Op::RoundRect {
                rect: Rect::new(x, start, w, y - start),
                radius: 14.0,
                fill: Some(Paint::Solid(o.card)),
                stroke: None,
            },
        );
    }
    y += 16.0;
    if u.provider == "Demo" {
        let tag = pen.status_tag(x, y + 13.0, true, "Demo model");
        let left = tag.right() + 10.0;
        pen.para(left, y, x + w - left, choice::DEMO_LINE, CALLOUT, o.ink2)
            .max(y + 26.0)
    } else {
        pen.text_button(
            x - 4.0,
            y + 13.0,
            "Just looking? Use the Demo model",
            true,
            Hit::UseDemo,
            true,
        )
        .bottom()
    }
}

fn key_row(pen: &mut Pen, u: &Setup, x: f32, y: f32, w: f32) -> f32 {
    let o = pen.o;
    let chosen = u.chosen();
    let Some(account) = chosen.key_account else {
        return y;
    };
    let mut y = y;
    let has_key = (u.key_saved)(account);
    if has_key && !u.draft.replacing {
        let text = if u.check == Phase::Done(Verdict::NotVerified) {
            "Key saved, not verified"
        } else {
            "Key saved in Credential Manager"
        };
        let tag = pen.status_tag(x, y + 15.0, true, text);
        pen.text_button(tag.right() + 6.0, y + 15.0, "Replace", true, Hit::ReplaceKey, true);
    } else {
        let checking = u.check == Phase::Checking;
        let title = if checking { "Checking" } else { "Check and save" };
        let bw = pen.width(title, BODY_SEMI) + 32.0;
        let field = Rect::new(x, y + 1.0, w - bw - 10.0, 28.0);
        pen.field(
            field,
            FieldId::Key,
            true,
            false,
            &format!("Paste your {} key", chosen.name),
            &u.draft.value,
        );
        pen.secondary(
            field.right() + 10.0,
            y + 15.0,
            title,
            None,
            Hit::CheckKey,
            u.draft.can_save() && !checking,
        );
    }
    y += 36.0;
    if let Phase::Done(v) = u.check {
        y += 6.0;
        let can_skip_check = matches!(v, Verdict::Unreachable | Verdict::Refused) && u.draft.can_save();
        let lw = if can_skip_check {
            pen.width("Save without checking", BODY_MEDIUM) + 18.0
        } else {
            0.0
        };
        if v.saves() {
            pen.check_circle(x + 6.5, y + 8.0, true, o.ok);
        } else {
            pen.s.glyph(Glyph::Warning, x + 6.5, y + 8.0, 12.0, o.ink);
        }
        let bottom = pen.para(
            x + 20.0,
            y,
            w - 20.0 - lw,
            v.message(),
            CALLOUT,
            if v.saves() { o.ok } else { o.ink },
        );
        if can_skip_check {
            pen.text_button(
                x + w - lw + 6.0,
                y + 8.0,
                "Save without checking",
                true,
                Hit::SaveUnchecked,
                true,
            );
        }
        y = bottom;
    }
    if u.draft.save_failed {
        y += 6.0;
        pen.s.glyph(Glyph::Warning, x + 6.5, y + 8.0, 12.0, o.ink);
        y = pen.para(
            x + 20.0,
            y,
            w - 20.0,
            "Could not save to Credential Manager. Try again.",
            CALLOUT,
            o.ink,
        );
    }
    y += 6.0;
    pen.para(
        x,
        y,
        w,
        &format!(
            "Get one at {}. Kept as {account} in Windows Credential Manager.",
            chosen.key_hint
        ),
        CALLOUT,
        o.ink2,
    )
}

fn share_page(pen: &mut Pen, u: &Setup, x: f32, y: f32, w: f32) -> f32 {
    let o = pen.o;
    let th = pen.text_h(u.disclosure, TITLE3, w - 32.0);
    let card = Rect::new(x, y, w, th + 32.0);
    pen.s.fill(card, 14.0, o.card);
    pen.s
        .fill(Rect::new(card.x, card.y + 14.0, 4.0, card.h - 28.0), 2.0, o.action);
    pen.s
        .wrapped(Rect::new(x + 16.0, y + 16.0, w - 32.0, th), u.disclosure, TITLE3, o.ink);
    let mut y = card.bottom() + 14.0;
    y = pen.para(
        x,
        y,
        w,
        "Choose an on-device speech model in Voice to keep speech recognition on this PC.",
        CALLOUT,
        o.ink2,
    ) + 14.0;
    if let Some(new) = u.disclosure_new {
        pen.s.circle(x + 7.0, y + 9.0, 7.0, Some(o.ink), None);
        pen.s.glyph(Glyph::Exclaim, x + 7.0, y + 9.0, 8.0, o.surface);
        y = pen.para(x + 22.0, y, w - 22.0, new, BODY_SEMI, o.ink) + 14.0;
    }
    let sw = pen.width("Share", CALLOUT_SEMI);
    pen.s.text(
        Rect::new(x, y, sw + 4.0, 30.0),
        "Share",
        CALLOUT_SEMI,
        o.ink2,
        Align::Leading,
    );
    pen.segments(
        x + sw + 12.0,
        y,
        &[
            (
                "Whole screen",
                u.capture_mode == CaptureMode::Screen,
                Hit::CaptureScope(false),
            ),
            (
                "Private mode: one app",
                u.capture_mode == CaptureMode::App,
                Hit::CaptureScope(true),
            ),
        ],
    );
    y += 30.0 + 12.0;
    if u.capture_mode == CaptureMode::App {
        y = private_app_row(pen, u.private_app, x, y) + 10.0;
        let line = if u.private_app.trim().is_empty() {
            "Private mode: pick an app to share.".to_string()
        } else {
            format!("{}.", u.sending_text.trim_end_matches('.'))
        };
        pen.para(x, y, w, &line, CALLOUT, o.ink2)
    } else {
        pen.para(
            x,
            y,
            w,
            &format!(
                "{} Turn it on here or later in Settings > Privacy.",
                disclosure::PRIVATE_MODE_HINT
            ),
            CALLOUT,
            o.ink2,
        )
    }
}

fn private_app_row(pen: &mut Pen, private_app: &str, x: f32, y: f32) -> f32 {
    let lw = pen.width("App to share", CALLOUT_SEMI);
    pen.s.text(
        Rect::new(x, y, lw + 4.0, 28.0),
        "App to share",
        CALLOUT_SEMI,
        pen.o.ink2,
        Align::Leading,
    );
    let empty = private_app.trim().is_empty();
    let label = if empty { "Pick an app" } else { private_app };
    pen.popup_button(
        Rect::new(x + lw + 12.0, y, 220.0, 28.0),
        label,
        empty,
        Hit::PickPrivateApp,
    );
    y + 28.0
}

fn share_art(pen: &mut Pen, band: Rect, recipients: &[String], private_app: Option<&str>) {
    let chips: Vec<String> = if recipients.is_empty() {
        vec!["This PC only".into()]
    } else {
        recipients.iter().take(3).cloned().collect()
    };
    let font = Font::ui(13.0, 600);
    let chip_w = chips
        .iter()
        .map(|c| pen.width(c, font) + 26.0 + 18.0 + if recipients.is_empty() { 18.0 } else { 0.0 })
        .fold(0.0, f32::max);
    let arrow_w = 5.0 * 5.0 + 5.0 * 6.0 + 10.0;
    let total = 190.0 + 22.0 + arrow_w + 22.0 + chip_w;
    let x0 = (WIDTH - total) / 2.0;
    let cy = band.mid_y();
    let win = Rect::new(x0, cy - 56.0, 190.0, 112.0);
    if private_app.is_some() {
        // Every other window is blacked out before anything is sent.
        pen.s.fill(
            Rect::new(win.mid_x() - 46.0 - 75.0, win.mid_y() - 18.0 - 48.0, 150.0, 96.0),
            10.0,
            Rgba::BLACK.opacity(0.82),
        );
        pen.s.fill(
            Rect::new(win.mid_x() + 62.0 - 60.0, win.mid_y() + 26.0 - 40.0, 120.0, 80.0),
            10.0,
            Rgba::BLACK.opacity(0.82),
        );
    }
    let content = mini_window(pen, win);
    let tile = Rect::new(content.x + 10.0, content.y + 10.0, 56.0, 72.0);
    pen.s.fill(tile, 5.0, Rgba::BLACK.opacity(0.06));
    for (i, lw) in [96.0, 80.0, 104.0, 60.0].iter().enumerate() {
        pen.s.fill(
            Rect::new(tile.right() + 8.0, content.y + 10.0 + i as f32 * 12.0, *lw, 5.0),
            2.5,
            Rgba::BLACK.opacity(0.10),
        );
    }
    let label = private_app.map_or_else(|| "Your screen".to_string(), |a| format!("Only {a}"));
    let lf = Font::ui(12.0, 700);
    let lw = pen.width(&label, lf) + 18.0;
    let pill = Rect::new(win.mid_x() - lw / 2.0, win.mid_y() + 64.0 - 11.0, lw, 22.0);
    pen.s.fill(pill, 11.0, Rgba::WHITE);
    pen.s.stroke(pill.inset(0.5, 0.5), 10.5, hex(0xD5D8DE, 1.0), 1.0);
    pen.s.text(pill, label, lf, hex(0x15171C, 1.0), Align::Center);

    let mut ax = win.right() + 22.0;
    for _ in 0..5 {
        pen.s.circle(ax + 2.5, cy, 2.5, Some(Rgba::WHITE.opacity(0.9)), None);
        ax += 11.0;
    }
    pen.s.glyph(Glyph::Play, ax + 4.0, cy, 11.0, Rgba::WHITE);
    let cx = win.right() + 22.0 + arrow_w + 22.0;
    let n = chips.len() as f32;
    let top = cy - (n * 32.0 + (n - 1.0) * 8.0) / 2.0 + 16.0;
    let icon = if recipients.is_empty() {
        Some(Glyph::Screen)
    } else {
        Some(Glyph::Building)
    };
    for (i, c) in chips.iter().enumerate() {
        sky_chip(pen, cx, top + i as f32 * 40.0, c, icon, recipients.is_empty());
    }
}

fn permissions_page(pen: &mut Pen, u: &Setup, x: f32, mut y: f32, w: f32) -> f32 {
    let o = pen.o;
    let next = u.grants.iter().position(|&granted| !granted);
    for (i, perm) in PERMISSIONS.iter().enumerate() {
        if i > 0 {
            y += 10.0;
        }
        if u.grants[i] {
            let r = Rect::new(x, y, w, 42.0);
            pen.s.fill(r, 12.0, o.card);
            pen.s.stroke(r.inset(0.75, 0.75), 12.0, o.ok, 1.5);
            pen.s.glyph(perm.glyph, x + 28.0, r.mid_y(), 14.0, o.ink2);
            let left = x + w - 14.0 - pen.width("Allowed", CALLOUT_SEMI) - 38.0;
            pen.status_tag(left, r.mid_y(), true, "Allowed");
            pen.s.text(
                Rect::new(x + 54.0, y, left - x - 62.0, r.h),
                perm.name,
                BODY_SEMI,
                o.ink,
                Align::Leading,
            );
            y = r.bottom();
            continue;
        }
        let current = next == Some(i);
        let hit = Hit::OpenPermission(i);
        let button = "Open Settings";
        let bw = if perm.settings.is_none() {
            0.0
        } else if current {
            pen.width(button, BODY_BOLD) + 40.0
        } else {
            pen.width(button, BODY_SEMI) + 32.0
        };
        let label = if current { "Next" } else { "Not yet" };
        let tx = x + w - 14.0 - bw - 14.0 - pen.width(label, CALLOUT_SEMI) - 38.0;
        let left = x + 68.0;
        let tw = tx - left - 8.0;
        let h = (22.0 + pen.text_h(perm.why, CALLOUT, tw)).max(40.0);
        let r = Rect::new(x, y, w, h + 28.0);
        let cy = r.mid_y();
        pen.s.fill(r, 14.0, if current { o.card_on } else { o.card });
        pen.s.stroke(
            r.inset(0.5, 0.5),
            14.0,
            if current { o.action } else { o.line },
            if current { 2.0 } else { 1.0 },
        );
        pen.s.fill(Rect::new(x + 14.0, cy - 20.0, 40.0, 40.0), 10.0, o.surface);
        pen.s.glyph(perm.glyph, x + 34.0, cy, 17.0, o.ink);
        pen.s.text(
            Rect::new(left, y + 14.0, tw, 19.0),
            perm.name,
            TITLE3_SEMI,
            o.ink,
            Align::Leading,
        );
        pen.para(left, y + 36.0, tw, perm.why, CALLOUT, o.ink2);
        pen.status_tag(tx, cy, false, label);
        if perm.settings.is_some() {
            if current {
                let b = Rect::new(x + w - 14.0 - bw, cy - 19.0, bw, 38.0);
                pen.s.fill(
                    b,
                    10.0,
                    if pen.hovered(hit) {
                        o.action.opacity(0.90)
                    } else {
                        o.action
                    },
                );
                pen.s.text(b, button, BODY_BOLD, o.action_text, Align::Center);
                pen.s.hit_area(b, hit);
            } else {
                pen.secondary(x + w - 14.0 - bw, cy, button, None, hit, true);
            }
        }
        y = r.bottom();
    }
    if next.is_some() {
        y = pen.para(
            x,
            y + 12.0,
            w,
            "Not now? Continue, and turn them on later in Settings > Privacy.",
            CALLOUT,
            o.ink2,
        );
    }
    y
}
fn permissions_art(pen: &mut Pen, band: Rect, granted: [bool; 3]) {
    let paper = Rgba::WHITE;
    let ink = hex(0x15171C, 1.0);
    let ink2 = hex(0x50555F, 1.0);
    let green = hex(0x137A50, 1.0);
    let tile = 78.0;
    let gap = 26.0;
    let total = tile * 3.0 + gap * 2.0;
    let mut x = band.mid_x() - total / 2.0;
    let top = band.mid_y() - 54.0;
    for (i, p) in PERMISSIONS.iter().enumerate() {
        let r = Rect::new(x, top, tile, tile);
        pen.s.push(Op::Shadow {
            rect: r.offset(0.0, 5.0),
            radius: 20.0,
            color: Rgba::BLACK.opacity(0.14),
            blur: 10.0,
            dy: 0.0,
        });
        pen.s.fill(r, 20.0, paper);
        pen.s.glyph(p.glyph, r.mid_x(), r.mid_y(), 30.0, ink);
        let (bx, by) = (r.right() - 3.0, r.y + 3.0);
        pen.s.circle(bx, by, 11.0, Some(paper), None);
        if granted[i] {
            pen.s.circle(bx, by, 9.5, Some(green), None);
            pen.s.glyph(Glyph::Check, bx, by, 9.0, Rgba::WHITE);
        } else {
            pen.s.glyph(Glyph::DashedCircle, bx, by, 18.0, ink2);
        }
        let font = Font::ui(13.0, 700);
        let ww = pen.width(p.word, font) + 18.0;
        let c = Rect::new(r.mid_x() - ww / 2.0, r.bottom() + 8.0, ww, 22.0);
        pen.s.fill(c, 11.0, paper.opacity(0.9));
        pen.s.text(c, p.word, font, ink, Align::Center);
        x += tile + gap;
    }
}

fn voice_page(pen: &mut Pen, u: &Setup, x: f32, mut y: f32, w: f32) -> f32 {
    let o = pen.o;
    let cy = y + 20.0;
    let hold = pen.width("Hold", TITLE3_SEMI);
    pen.s
        .text(Rect::new(x, y, hold, 40.0), "Hold", TITLE3_SEMI, o.ink, Align::Leading);
    let mut kx = x + hold + 10.0;
    if u.talk_hotkey == "Ctrl+Space" {
        kx += pen.keycap(kx, cy, "Ctrl", false) + 10.0;
        pen.s
            .text(Rect::new(kx, y, 12.0, 40.0), "+", TITLE3, o.ink2, Align::Center);
        kx += 22.0;
        kx += pen.keycap(kx, cy, "Space", false) + 10.0;
    } else {
        kx += pen.keycap(kx, cy, u.talk_hotkey, false) + 10.0;
    }
    pen.s.text(
        Rect::new(kx, y, x + w - kx, 40.0),
        "to talk, in any app.",
        TITLE3_SEMI,
        o.ink,
        Align::Leading,
    );
    y += 54.0;
    y = pen.para(x, y, w, "Speech to text", BODY_SEMI, o.ink) + 6.0;
    if u.speech.unavailable {
        y = pen.para(x,y,w,"On-device speech needs Python 3.12 or 3.13 in this brain. You can still use the cloud, or set it up later in Settings > Voice.",CALLOUT,o.ink2) + 6.0;
    } else if u.speech.needs_runtime {
        y = pen.para(
            x,
            y,
            w,
            "On-device speech is not part of this brain. You can still use the cloud.",
            CALLOUT,
            o.ink2,
        ) + 6.0;
    }

    let first = pen.s.ops.len();
    let top = y;
    let tx = x + 46.0;
    let tw = w - 196.0;
    for (i, m) in brain::LOCAL_SPEECH_MODELS.iter().enumerate() {
        if i > 0 {
            pen.s.hline(y, x + 14.0, x + w, o.line);
            y += 1.0;
        }
        let state = u.speech.state(m.id);
        let active = u.speech_model == m.id && state == SpeechModelState::Ready;
        let message = match &state {
            SpeechModelState::Failed(why) => why.as_str(),
            _ => m.note,
        };
        let note_h = if let SpeechModelState::Downloading(_) = state {
            16.0
        } else {
            pen.text_h(message, CALLOUT, tw)
        };
        let height = 16.0 + (19.0 + note_h).max(36.0);
        let cy = y + height / 2.0;
        if active {
            pen.check_circle(x + 23.0, cy, true, o.accent_text);
        } else {
            pen.s.glyph(Glyph::Waveform, x + 23.0, cy, 15.0, o.ink2);
        }
        let nw = pen.width(m.name, BODY_SEMI);
        pen.s.text(
            Rect::new(tx, y + 8.0, nw, 17.0),
            m.name,
            BODY_SEMI,
            o.ink,
            Align::Leading,
        );
        let size = if m.is_default {
            format!("Recommended · {}", m.size)
        } else {
            m.size.to_string()
        };
        pen.s.text(
            Rect::new(tx + nw + 6.0, y + 8.0, tw - nw - 6.0, 17.0),
            size,
            CALLOUT,
            o.ink2,
            Align::Leading,
        );
        if let SpeechModelState::Downloading(p) = state {
            let bar = Rect::new(tx, y + 32.0, 180.0, 6.0);
            pen.s.fill(bar, 3.0, o.line);
            let value = p.clamp(0.0, 1.0);
            pen.s
                .fill(Rect::new(bar.x, bar.y, bar.w * value as f32, bar.h), 3.0, o.action);
            let label = format!("Downloading {}%", (value * 100.0) as usize);
            pen.s.text(
                Rect::new(tx + 188.0, y + 27.0, tw - 188.0, 16.0),
                label,
                CALLOUT,
                o.ink2,
                Align::Leading,
            );
        } else {
            let color = if matches!(state, SpeechModelState::Failed(_)) {
                o.ink
            } else {
                o.ink2
            };
            pen.s
                .wrapped(Rect::new(tx, y + 27.0, tw, note_h), message, CALLOUT, color);
        }
        let action = match state {
            SpeechModelState::Missing | SpeechModelState::Failed(_)
                if !u.speech.unavailable && !u.speech.needs_runtime =>
            {
                let label = if state == SpeechModelState::Missing {
                    "Download"
                } else {
                    "Try again"
                };
                Some((label, Hit::DownloadSpeechModel(i), u.speech.working.is_none()))
            }
            SpeechModelState::Ready if !active => Some(("Use", Hit::UseSpeechModel(i), true)),
            SpeechModelState::Downloading(_) => Some(("Cancel", Hit::CancelSpeechDownload, true)),
            _ => None,
        };
        if let Some((text, hit, enabled)) = action {
            let bw = pen.width(text, BODY_SEMI) + 32.0;
            pen.secondary(x + w - 12.0 - bw, cy, text, None, hit, enabled);
        } else if active {
            let bw = pen.width("In use", CALLOUT_SEMI) + 38.0;
            pen.status_tag(x + w - 12.0 - bw, cy, true, "In use");
        } else if state == SpeechModelState::Checking && !u.speech.unavailable && !u.speech.needs_runtime {
            pen.s.text(
                Rect::new(x + w - 140.0, y + 8.0, 128.0, height - 16.0),
                "Checking",
                CALLOUT,
                o.ink2,
                Align::Trailing,
            );
        }
        y += height;
    }
    pen.s.hline(y, x + 14.0, x + w, o.line);
    y += 1.0;
    let local = !u.speech_model.is_empty() || u.voice_local;
    let cloud = !local && u.cloud_speech;
    let cloud_note = "No download. Your voice goes with your request, to the companies you agreed to.";
    let h = 16.0 + (19.0 + pen.text_h(cloud_note, CALLOUT, tw)).max(36.0);
    let cy = y + h / 2.0;
    pen.s.text(
        Rect::new(tx, y + 8.0, tw, 17.0),
        "Cloud",
        BODY_SEMI,
        o.ink,
        Align::Leading,
    );
    pen.para(tx, y + 27.0, tw, cloud_note, CALLOUT, o.ink2);
    if cloud {
        pen.check_circle(x + 23.0, cy, true, o.accent_text);
        let bw = pen.width("In use", CALLOUT_SEMI) + 38.0;
        pen.status_tag(x + w - 12.0 - bw, cy, true, "In use");
    } else {
        pen.s.glyph(Glyph::Cloud, x + 23.0, cy, 15.0, o.ink2);
        let bw = pen.width("Use", BODY_SEMI) + 32.0;
        pen.secondary(x + w - 12.0 - bw, cy, "Use", None, Hit::UseCloudSpeech, true);
    }
    y += h;
    pen.s.ops.insert(
        first,
        Op::RoundRect {
            rect: Rect::new(x, top, w, y - top),
            radius: 14.0,
            fill: Some(Paint::Solid(o.card)),
            stroke: Some((o.line, 1.0)),
        },
    );
    let speech_note = if !local {
        "Nothing downloads until you pick a model. You can continue without one and pick it later in Settings > Voice."
    } else {
        "Your voice stays on this PC, so Live mode stays off. The text of what you say still goes to your model."
    };
    y = pen.para(x, y + 6.0, w, speech_note, CALLOUT, o.ink2) + 14.0;
    y = pen.switch(
        x,
        y,
        w,
        "Also speak replies",
        Some("Off by default. Answers are always written on screen. This reads them out loud too."),
        u.voice_on,
        Setting::VoiceOn,
    );
    if u.voice_on {
        y += 14.0;
        let local = u.voice_engine == VoiceEngine::System;
        let (sx, _) = pen.segments_xy(
            x,
            y + 3.0,
            &[
                ("On this PC", local, Hit::VoiceEngine(false)),
                ("OpenAI", !local, Hit::VoiceEngine(true)),
            ],
        );
        pen.secondary(
            sx + 8.0,
            y + 18.0,
            "Play a test reply",
            Some(Glyph::Speaker),
            Hit::TestVoice,
            true,
        );
        let explanation = if local {
            "Spoken on this PC. Nothing leaves it."
        } else if (u.key_saved)("OPENAI_API_KEY") {
            "Each reply’s text goes to OpenAI."
        } else {
            "Needs an OpenAI key. Until then it speaks on this PC."
        };
        y = pen.para(x, y + 50.0, w, explanation, CALLOUT, o.ink2);
    }
    y
}

fn practice_page(pen: &mut Pen, u: &Setup, x: f32, mut y: f32, w: f32) -> f32 {
    let o = pen.o;
    let title = if u.guide == Guide::Idle { "Show me" } else { "Run again" };
    let b = pen.secondary(x, y + 18.0, title, Some(Glyph::Play), Hit::ShowMe, !u.guide.running());
    pen.s.text(
        Rect::new(b.right() + 12.0, y, w - b.w - 12.0, 36.0),
        u.guide.caption(),
        BODY_MEDIUM,
        o.ink2,
        Align::Leading,
    );
    y += 48.0;
    let label = if u.has_key() {
        "Or try a dry run on your own screen"
    } else {
        "Or try “scroll down” on your screen"
    };
    let enabled = u.flow.may_send(u.consent) && *u.demo != Demo::Running;
    let r = pen.text_button(x - 4.0, y + 13.0, label, true, Hit::TryDryRun, enabled);
    if let Some(line) = u.demo_line() {
        let left = r.right() + 10.0;
        y = pen.para(left, y, x + w - left, &line, CALLOUT, o.ink2).max(y + 26.0);
    } else {
        y += 26.0;
    }
    y += 12.0;
    let tw = pen.width("Mode", CALLOUT_SEMI);
    pen.s
        .text(Rect::new(x, y, tw, 30.0), "Mode", CALLOUT_SEMI, o.ink2, Align::Leading);
    y = pen.segments(
        x + tw + 12.0,
        y,
        &[
            (
                "Background: acts for you",
                u.mode == Mode::Background,
                Hit::Mode(Mode::Background),
            ),
            (
                "Guide: points, you click",
                u.mode == Mode::Guide,
                Hit::Mode(Mode::Guide),
            ),
        ],
    ) + 12.0;
    let key_w = pen.keycap(x, y + 13.0, "esc", true);
    pen.keycap(x + key_w + 4.0, y + 13.0, "esc", true);
    y = pen
        .para(
            x + 90.0,
            y + 4.0,
            w - 90.0,
            "Press Esc twice to stop everything, any time.",
            BODY_SEMI,
            o.ink,
        )
        .max(y + 26.0)
        + 6.0;
    pen.s.glyph(Glyph::Hand, x + 8.0, y + 9.0, 16.0, o.ink);
    let safety = if u.confirm_risky {
        "It asks first before sends, deletes, purchases, payments and passwords."
    } else {
        "Asking first is off. Turn it on in Settings > Safety."
    };
    y = pen.para(x + 90.0, y, w - 90.0, safety, BODY_SEMI, o.ink) + 12.0;
    let top = y;
    let first = pen.s.ops.len();
    y = pen.switch(
        x + 12.0,
        y + 12.0,
        w - 24.0,
        "Open Freefall at login",
        None,
        u.open_at_sign_in,
        Setting::OpenAtSignIn,
    ) + 10.0;
    y = pen.switch(
        x + 12.0,
        y,
        w - 24.0,
        "Remember my recent tasks",
        Some("Kept on this PC. A short summary goes with each request."),
        u.memory_enabled,
        Setting::Memory,
    ) + 12.0;
    pen.s.ops.insert(
        first,
        Op::RoundRect {
            rect: Rect::new(x, top, w, y - top),
            radius: 14.0,
            fill: Some(Paint::Solid(o.card)),
            stroke: None,
        },
    );
    y += 12.0;
    let shortcut_start = pen.s.ops.len();
    if !u.hotkey.is_empty() && u.hotkey_note.is_none() {
        let kw = pen.keycap(x, y + 20.0, u.hotkey, false);
        y = pen
            .para(
                x + kw + 10.0,
                y + 11.0,
                w - kw - 10.0,
                "opens Freefall from any app, even when its taskbar icon is hidden.",
                BODY_SEMI,
                o.ink,
            )
            .max(y + 40.0);
    } else {
        y = pen.para(
            x,
            y,
            w,
            "Open Freefall any time from its taskbar icon, or open the app again from Start.",
            BODY_SEMI,
            o.ink,
        );
    }
    // Keep the shortcut row together when it straddles the footer.
    // Its measured extent still contributes to scroll range.
    if y > u.height - 67.0 {
        pen.s.ops.truncate(shortcut_start);
    }
    if let Some(note) = u.hotkey_note {
        pen.s.glyph(Glyph::Warning, x + 6.5, y + 14.0, 12.0, o.ink);
        y = pen.para(x + 20.0, y + 6.0, w - 20.0, note, CALLOUT, o.ink);
    }
    y
}

fn mini_window(pen: &mut Pen, r: Rect) -> Rect {
    let paper = Rgba::WHITE;
    pen.s.push(Op::Shadow {
        rect: r,
        radius: 10.0,
        color: Rgba::BLACK.opacity(0.16),
        blur: 14.0,
        dy: 8.0,
    });
    pen.s.fill(r, 10.0, paper);
    // Three signature window dots matching the onboarding artwork.
    for (i, c) in [0xFF5F57u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
        pen.s
            .circle(r.x + 14.0 + i as f32 * 13.0, r.y + 13.0, 4.0, Some(hex(*c, 1.0)), None);
    }
    Rect::new(r.x, r.y + 17.0, r.w, r.h - 17.0)
}

fn sky_chip(pen: &mut Pen, x: f32, cy: f32, text: &str, icon: Option<Glyph>, on: bool) -> f32 {
    let orange = hex(0xC93C12, 1.0);
    let ink = hex(0x15171C, 1.0);
    let font = Font::ui(13.0, 600);
    let iw = if icon.is_some() { 18.0 } else { 0.0 };
    let cw = if on { 18.0 } else { 0.0 };
    let w = pen.width(text, font) + 26.0 + iw + cw;
    let r = Rect::new(x, cy - 16.0, w, 32.0);
    pen.s.push(Op::Shadow {
        rect: r.offset(0.0, 3.0),
        radius: 16.0,
        color: Rgba::BLACK.opacity(0.12),
        blur: 6.0,
        dy: 0.0,
    });
    pen.s.fill(r, 16.0, Rgba::WHITE.opacity(if on { 1.0 } else { 0.88 }));
    if on {
        pen.s.stroke(r.inset(1.0, 1.0), 15.0, orange, 2.0);
    }
    if let Some(g) = icon {
        pen.s.glyph(g, r.x + 13.0 + 6.0, cy, 12.0, ink);
    }
    pen.s.text(
        Rect::new(r.x + 13.0 + iw, r.y, w - 26.0 - iw - cw + 2.0, r.h),
        text,
        font,
        ink,
        Align::Leading,
    );
    if on {
        pen.s.circle(r.right() - 13.0 - 6.0, cy, 6.0, Some(orange), None);
        pen.s.glyph(Glyph::Check, r.right() - 13.0 - 6.0, cy, 6.0, Rgba::WHITE);
    }
    w
}

fn practice_stage(pen: &mut Pen, band: Rect, u: &Setup) {
    let phase = u.guide;
    let (ox, oy) = (band.x, band.y);
    let paper = Rgba::WHITE;
    let ink = hex(0x15171C, 1.0);
    let ink2 = hex(0x50555F, 1.0);
    let line = hex(0xD5D8DE, 1.0);
    let orange = hex(0xC93C12, 1.0);
    let card = Rect::new(ox + 150.0, oy + 22.0, 380.0, 126.0);
    pen.s.push(Op::Shadow {
        rect: card,
        radius: 12.0,
        color: Rgba::BLACK.opacity(0.18),
        blur: 18.0,
        dy: 10.0,
    });
    pen.s.fill(card, 12.0, paper);
    let (cx, mut cy) = (card.x + 16.0, card.y + 14.0);
    for (i, c) in [0xFF5F57u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
        pen.s
            .circle(cx + 4.5 + i as f32 * 14.0, cy + 8.5, 4.5, Some(hex(*c, 1.0)), None);
    }
    pen.s.text(
        Rect::new(cx + 48.0, cy, 240.0, 17.0),
        "Practice: Directory",
        Font::ui(13.0, 600),
        ink,
        Align::Leading,
    );
    cy += 17.0 + 10.0;
    let typing = matches!(phase, Guide::ClickField | Guide::Typing);
    let field = Rect::new(cx, cy, 230.0, 28.0);
    pen.s.fill(field, 7.0, paper);
    pen.s.stroke(
        field.inset(0.5, 0.5),
        7.0,
        if typing { orange } else { line },
        if typing { 2.0 } else { 1.0 },
    );
    pen.s
        .circle(field.x + 13.0, field.mid_y() - 1.0, 4.0, None, Some((ink2, 1.3)));
    pen.s.push(Op::Line {
        from: (field.x + 16.0, field.mid_y() + 2.0),
        to: (field.x + 19.0, field.mid_y() + 5.0),
        color: ink2,
        width: 1.3,
    });
    let query = phase as u8 >= Guide::Typing as u8;
    pen.s.text(
        Rect::new(field.x + 26.0, field.y, 190.0, field.h),
        if query { "Jev" } else { "Search people" },
        Font::ui(13.0, 400),
        if query { ink } else { ink2 },
        Align::Leading,
    );
    let button = Rect::new(field.right() + 8.0, cy, 76.0, 28.0);
    let pressing = phase == Guide::PressSearch;
    pen.s.fill(button, 7.0, hex(0xEEF0F3, 1.0));
    pen.s.stroke(
        button.inset(0.5, 0.5),
        7.0,
        if pressing { orange } else { line },
        if pressing { 2.0 } else { 1.0 },
    );
    pen.s.text(button, "Search", Font::ui(13.0, 600), ink, Align::Center);
    cy += 28.0 + 10.0;
    let mut rx = cx;
    if phase == Guide::Done {
        pen.s.circle(rx + 6.0, cy + 8.0, 6.0, Some(hex(0x137A50, 1.0)), None);
        pen.s.glyph(Glyph::Check, rx + 6.0, cy + 8.0, 6.0, paper);
        rx += 18.0;
    }
    pen.s.text(
        Rect::new(rx, cy, 300.0, 16.0),
        if phase == Guide::Done {
            "Results for Jev: Jev Lindqvist"
        } else {
            "No search yet"
        },
        MONO_SMALL,
        ink2,
        Align::Leading,
    );
    if phase == Guide::Asked {
        let t = "\u{201C}Search the directory for Jev\u{201D}";
        let f = Font::ui(13.0, 600);
        let w = pen.width(t, f) + 24.0;
        let r = Rect::new(ox + 470.0, oy + 64.0, w, 32.0);
        pen.s.push(Op::Shadow {
            rect: r.offset(0.0, 4.0),
            radius: 16.0,
            color: Rgba::BLACK.opacity(0.14),
            blur: 8.0,
            dy: 0.0,
        });
        pen.s.fill(r, 16.0, paper);
        pen.s.text(r, t, f, ink, Align::Center);
    }
    let (tx, ty) = phase.position(u.guide_elapsed, u.reduce_motion);
    let state = match phase {
        Guide::Idle => BuddyState::Idle,
        Guide::Asked => BuddyState::Thinking,
        Guide::Done => BuddyState::Done,
        _ => BuddyState::Working,
    };
    let size = 28.0 * 1.4;
    let k = size / 28.0;
    pen.s.push(Op::Drop {
        x: ox + tx - 3.0 * k,
        y: oy + ty - 3.0 * k,
        size,
        state,
        shimmer: (phase == Guide::Asked && !u.reduce_motion).then(|| ((u.clock % 1.1) / 1.1) as f32),
    });
    if phase.running() && phase != Guide::Asked {
        let t = phase.caption();
        let f = Font::ui(12.0, 600);
        let w = pen.width(t, f) + 20.0;
        let r = Rect::new(ox + tx + 30.0, oy + ty + 22.0, w, 26.0);
        pen.s.fill(r, 13.0, orange);
        pen.s.text(r, t, f, Rgba::WHITE, Align::Center);
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::Estimate;
    use super::*;

    fn setup<'a>(
        flow: &'a Flow,
        provider: &'a str,
        draft: &'a Draft,
        demo: &'a Demo,
        speech: &'a SpeechInstall,
        saved: &'a dyn Fn(&str) -> bool,
    ) -> Setup<'a> {
        Setup {
            flow,
            provider,
            model: brain::provider(provider).default_model,
            key_saved: saved,
            manual_open: true,
            first_look: &FirstLook::Idle,
            first_look_available: true,
            speech,
            speech_model: "",
            reduce_motion: false,
            guide_elapsed: None,
            recipients: &[],
            disclosure: "Freefall sends your screen, your voice and the text of the app you are using to OpenAI, while it is running. Memory is on: your requests also carry a short list of your recent tasks and stated preferences, kept only on this PC in ~/.freefall.",
            disclosure_new: None,
            consent: false,
            capture_mode: CaptureMode::Screen,
            private_app: "",
            sending_text: "Shared with OpenAI when you ask: your screen and app text",
            draft,
            grants: [true, false, false],
            check: Phase::Idle,
            mode: Mode::Background,
            confirm_risky: true,
            voice_local: false,
            cloud_speech: false,
            voice_on: false,
            voice_engine: VoiceEngine::System,
            talk_hotkey: "Ctrl+Space",
            open_at_sign_in: false,
            memory_enabled: true,
            hotkey: "Ctrl+Alt+Space",
            hotkey_note: None,
            guide: Guide::Idle,
            demo,
            demo_note: None,
            clock: 0.0,
            hover: None,
            scroll: 0.0,
            height: HEIGHT,
        }
    }

    #[test]
    fn resume_and_skip_never_bypass_a_required_gate() {
        let mut flow = Flow::default();
        assert_eq!(flow.step, Step::Agent);
        assert!(flow.skip(false));
        assert_eq!(flow.step, Step::Share);
        assert!(!flow.skip(true));
        assert!(!flow.next(false, true));
        assert!(!flow.may_send(true));
        assert!(flow.next(true, false));
        assert_eq!(flow.step, Step::Permissions);
        assert!(!flow.can_skip());
        assert!(flow.next(true, false));
        assert!(flow.skip(true));
        assert_eq!(flow.step, Step::Practice);
        assert!(!flow.may_send(false));
        assert!(!flow.next(false, false));
        assert!(flow.next(true, false));
        assert!(flow.finished);
        assert!(!flow.back());
        for key in ["permissions", "voice", "practice", "firstTry", "modes"] {
            assert_eq!(Flow::resume(Some(key), false, true).step, Step::Share);
        }
        let mut granted = Flow::resume(Some("permissions"), true, true);
        assert_eq!(granted.step, Step::Voice);
        assert!(granted.seen(Step::Permissions));
        assert!(granted.back());
        assert_eq!(granted.step, Step::Permissions);
        assert_eq!(Flow::resume(Some("firstTry"), true, true).step, Step::Practice);
        assert_eq!(Flow::resume(Some("model"), true, false).step, Step::Agent);
    }

    #[test]
    fn original_page_geometry_and_controls() {
        let draft = Draft::default();
        let speech = SpeechInstall::default();
        for appearance in [Appearance::Light, Appearance::Dark] {
            for (step, title, hero) in [
                (Step::Agent, "Pick your agent", 0.0),
                (Step::Share, "What is sent, and to whom", 160.0),
                (Step::Permissions, "Let Freefall see, hear and act", 132.0),
                (Step::Voice, "Talk to it", 0.0),
                (Step::Practice, "Try it safely", 168.0),
            ] {
                let flow = Flow::walked(step);
                let mut u = setup(&flow, "OpenAI", &draft, &Demo::Idle, &speech, &|_| false);
                u.consent = true;
                let (s, _) = layout(&u, Ob::new(appearance), &Estimate);
                assert_eq!((s.width, s.height), (720.0, 700.0));
                assert!(s.texts().contains(&title));
                assert!(
                    s.ops.iter().any(
                        |op| matches!(op,Op::Text{rect,text,..} if text==title && rect.x==40.0 && rect.y==82.0+hero)
                    )
                );
                for tab in ["Agent", "Permissions", "Voice"] {
                    assert!(s.texts().contains(&tab));
                }
                assert!(
                    s.hits
                        .iter()
                        .any(|(r, h)| *h == Hit::Primary && r.h == 38.0 && r.right() == 680.0)
                );
                assert_eq!(s.hits.iter().any(|(_, h)| *h == Hit::Skip), flow.can_skip());
                assert_eq!(s.hits.iter().any(|(_, h)| *h == Hit::Back), flow.can_go_back());
                assert!(
                    s.hits
                        .iter()
                        .all(|(r, _)| r.x >= 0.0 && r.y >= 0.0 && r.right() <= WIDTH && r.bottom() <= HEIGHT)
                );
                if step == Step::Agent {
                    assert!(s.inputs.iter().any(|inp| inp.id == FieldId::Key && inp.secret));
                    assert!(s.hits.iter().any(|(_, h)| *h == Hit::FirstLook));
                    assert_eq!(s.hits.iter().filter(|(_, h)| matches!(h, Hit::Provider(_))).count(), 6);
                    u.manual_open = false;
                    let (folded, _) = layout(&u, Ob::new(appearance), &Estimate);
                    assert!(folded.inputs.is_empty());
                    assert!(folded.hits.iter().any(|(_, h)| *h == Hit::UseDemo));
                }
                if step == Step::Share {
                    u.capture_mode = CaptureMode::App;
                    let (s, _) = layout(&u, Ob::new(appearance), &Estimate);
                    assert!(!s.hits.iter().any(|(_, h)| *h == Hit::Primary));
                }
            }
        }
    }

    #[test]
    fn safe_scroll_and_voice_download() {
        let flow = Flow::walked(Step::Voice);
        let draft = Draft::default();
        let mut speech = SpeechInstall::new();
        for m in brain::LOCAL_SPEECH_MODELS {
            speech.feed_status(&format!("{} missing", m.id));
        }
        assert!(speech.begin(brain::LOCAL_SPEECH_MODELS[0].id));
        speech.feed_install("progress 0.5");
        let mut u = setup(&flow, "Demo", &draft, &Demo::Idle, &speech, &|_| false);
        u.height = 460.0;
        let (scene, max) = layout(&u, Ob::new(Appearance::Light), &Estimate);
        assert!(max > 0.0);
        assert!(scene.texts().contains(&"Downloading 50%"));
        assert!(scene.hits.iter().any(|(_, h)| *h == Hit::CancelSpeechDownload));
        assert!(!scene.hits.iter().any(|(_, h)| matches!(h, Hit::DownloadSpeechModel(_))));
        u.scroll = max;
        let (scene, _) = layout(&u, Ob::new(Appearance::Light), &Estimate);
        assert!(scene.hits.iter().all(|(r,h)|matches!(h,Hit::Back|Hit::Skip|Hit::Primary) || (r.y>=68.0 && r.bottom()<=393.0)));
        assert!(scene.hits.iter().any(|(_, h)| *h == Hit::Toggle(Setting::VoiceOn)));
    }

    #[test]
    fn voice_does_not_claim_cloud_speech_until_selected() {
        let flow = Flow::walked(Step::Voice);
        let draft = Draft::default();
        let speech = SpeechInstall::new();
        let mut u = setup(&flow, "Demo", &draft, &Demo::Idle, &speech, &|_| false);
        let (s, _) = layout(&u, Ob::new(Appearance::Dark), &Estimate);
        assert!(s.hits.iter().any(|(_, h)| *h == Hit::UseCloudSpeech));
        assert!(!s.texts().contains(&"In use"));
        u.cloud_speech = true;
        let (s, _) = layout(&u, Ob::new(Appearance::Dark), &Estimate);
        assert!(s.texts().contains(&"In use"));
        assert!(!s.hits.iter().any(|(_, h)| *h == Hit::UseCloudSpeech));
    }

    #[test]
    fn practice_shortcut_scrolls_fully_into_view() {
        let flow = Flow::walked(Step::Practice);
        let draft = Draft::default();
        let speech = SpeechInstall::new();
        let mut u = setup(&flow, "Demo", &draft, &Demo::Idle, &speech, &|_| false);
        let (s, max) = layout(&u, Ob::new(Appearance::Dark), &Estimate);
        assert!(max > 0.0);
        assert!(!s.texts().contains(&u.hotkey));
        u.scroll = max;
        let (s, _) = layout(&u, Ob::new(Appearance::Dark), &Estimate);
        assert!(
            s.ops
                .iter()
                .any(|op| matches!(op,Op::Text{rect,text,..} if text==u.hotkey && rect.bottom() <= HEIGHT-67.0))
        );
    }

    #[test]
    fn practice_and_navigation_obey_reduced_motion() {
        for (i, phase) in Guide::SCRIPT.iter().enumerate() {
            assert_eq!(Guide::at(1.1 * i as f64 + 0.001, false), *phase);
            assert_eq!(Guide::at(0.7 * i as f64 + 0.001, true), *phase);
        }
        assert_eq!(Guide::ClickField.position(Some(0.82), true), (316.0, 77.0));
        let old = Scene::default();
        let mut new = Scene::default();
        new.hit_area(Rect::default(), Hit::Primary);
        assert!(transition(&old, &mut new, 0.1, true));
        assert!(new.hits.is_empty());
        assert!(
            new.ops
                .iter()
                .all(|op| !matches!(op,Op::Layer{shift_x,..} if *shift_x!=0.0))
        );
        assert!(!transition(&old, &mut new, 0.15, true));
    }
}

//! The app's model, key and brain setup, as the macOS app does it: the
//! first-run window, Settings > Models, keys in Credential Manager (checked
//! before saving on the first-run page), the disclosure for the selected
//! model, and the brain the app starts with that model and its keys.

use std::io::{Read, Seek, SeekFrom};
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use freefall_client_core::protocol::Mode;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DeleteObject, GetDC, HDC, InvalidateRect, OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT, TextOutW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::{APP, App, EM_SETSEL, Page, PageKind, WM_APP_EVENT};
use crate::ui::draw::{FieldId, Hit, Input, Setting};
use crate::ui::keycheck::{self, Draft, Phase, Verdict};
use crate::ui::model::Status;
use crate::ui::onboarding::{self, Demo, Flow, Guide, Step};
use crate::ui::{brain, choice, disclosure};
use crate::win::gui::render::wide;
use crate::win::gui::{keys, net, system};

/// Enter in a text field: wParam is the field.
pub(super) const WM_APP_FIELD: u32 = WM_APP + 6;

/// A native text field on a page.
pub(super) struct Field {
    pub id: FieldId,
    pub hwnd: HWND,
    /// The value the app last put in it.
    pub pushed: String,
    pub placeholder: String,
    pub mono: bool,
    pub font_scale: f32,
    pub font: windows::Win32::Graphics::Gdi::HFONT,
}

/// The first-run window's state.
#[derive(Default)]
pub(super) struct SetupState {
    pub flow: Flow,
    manual_closed: bool,
    previous: Option<(crate::ui::draw::Scene, f64)>,
    first_look: crate::ui::first_look::FirstLook,
    first_rx: Option<std::sync::mpsc::Receiver<crate::ui::first_look::FirstLook>>,
    pub draft: Draft,
    pub check: Phase,
    pub guide_start: Option<f64>,
    pub guide: Guide,
    pub scroll: f32,
    pub hover: Option<Hit>,
}

/// A finished key check: provider, the key that was checked, the verdict.
pub(super) type KeyChecked = (String, String, Verdict);

fn zero_string(s: &mut String) {
    // SAFETY: volatile zeroing of our own UTF-8 buffer before clearing.
    unsafe {
        for b in s.as_bytes_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    s.clear();
}

fn field_id(n: usize) -> FieldId {
    match n {
        0 => FieldId::BrainUrl,
        1 => FieldId::Model,
        2 => FieldId::Key,
        3 => FieldId::AppNote,
        _ => FieldId::HistorySearch,
    }
}

fn field_index(id: FieldId) -> usize {
    match id {
        FieldId::BrainUrl => 0,
        FieldId::Model => 1,
        FieldId::Key => 2,
        FieldId::AppNote => 3,
        FieldId::HistorySearch => 4,
    }
}

impl App {
    // ---- what the selected model means ----

    pub(super) fn key_saved(&self, account: &str) -> bool {
        self.saved_keys.contains(&account)
    }

    pub(super) fn refresh_keys(&mut self) {
        let saved = brain::key_accounts().into_iter().filter(|a| keys::has(a)).collect();
        self.saved_keys = saved;
    }

    /// Who receives data with the selected model, the disclosure for them,
    /// whether the consent covers them, and the offer when it cannot work.
    pub(super) fn refresh_disclosure(&mut self) {
        let config = (!system::is_fake()).then(system::brain_config_text).flatten();
        let env = |k: &str| (!system::is_fake()).then(|| std::env::var(k).ok()).flatten();
        let ollama = disclosure::base_url("ollama", &env, config.as_deref());
        let live_spec = (self.model.live || self.wants_live).then_some(self.settings.live_provider.as_str());
        let voice_local = self.settings.voice_stays_local();
        let recipients = disclosure::recipients(
            &self.settings.provider,
            &self.settings.model,
            live_spec,
            self.key_saved("OPENAI_API_KEY"),
            ollama.as_deref(),
            voice_local,
        );
        let consent = &self.settings.disclosure;
        self.model.consent = consent.covers(&recipients);
        self.model.disclosure_new = if consent.accepted.is_some() {
            disclosure::new_recipients_line(&consent.unaccepted(&recipients))
        } else {
            None
        };
        self.model.disclosure = disclosure::first_run(&recipients, voice_local, self.settings.memory_enabled);
        self.model.recipients = recipients;
        self.model.provider_scripted = brain::provider(&self.settings.provider).scripted();
        let saved = self.saved_keys.clone();
        self.model.offer = choice::offer(&self.settings.provider, &|a| saved.contains(&a));
    }

    /// "I understand": the consent grows to name everyone who receives data now.
    pub(super) fn accept_disclosure(&mut self) {
        let r = self.model.recipients.clone();
        self.settings.disclosure.accept(&r);
        self.store.save_settings(&self.settings);
        self.reset_session();
        self.refresh_disclosure();
    }

    /// A provider picked in Settings or on the first-run page: its default
    /// model, and the brain the app started restarts with it.
    pub(super) fn choose_provider(&mut self, name: &str) {
        let p = brain::provider(name);
        if p.name == self.settings.provider {
            return;
        }
        self.settings.provider = p.name.to_string();
        self.settings.model = crate::ui::settings::preselected_model(p.name).to_string();
        self.store.save_settings(&self.settings);
        for pg in self.pages.iter_mut() {
            pg.setup.draft = Draft::default();
            pg.setup.check = Phase::Idle;
        }
        self.brain_settings_changed();
    }

    pub(super) fn commit_model(&mut self, text: &str) {
        let t = text.trim();
        let m = if t.is_empty() {
            brain::provider(&self.settings.provider).default_model.to_string()
        } else {
            t.to_string()
        };
        if m != self.settings.model {
            self.settings.model = m;
            self.store.save_settings(&self.settings);
            self.brain_settings_changed();
        }
    }

    pub(super) fn commit_brain_url(&mut self, text: &str) {
        let t = text.trim();
        if t == self.settings.brain {
            return;
        }
        if !brain::valid_brain_url(t) {
            self.model.brain_note = Some(brain::BRAIN_URL_RULE.to_owned());
            return;
        }
        self.settings.brain = t.to_string();
        self.store.save_settings(&self.settings);
        // A brain the app started serves the old address: stop it and drop any old session.
        self.reset_session();
        self.stop_brain();
        self.brain_failed = false;
        self.check_brain();
    }

    /// A key was saved for `account`. On the Demo model this selects that
    /// key's provider; a brain the app started picks the key up.
    pub(super) fn key_was_saved(&mut self, account: &str) {
        self.refresh_keys();
        if let Some(name) = choice::provider_after_saving_key(&self.settings.provider, account) {
            self.settings.provider = name.to_string();
            self.settings.model = crate::ui::settings::preselected_model(name).to_string();
            self.store.save_settings(&self.settings);
        }
        self.brain_settings_changed();
    }

    /// A key or the model changed: restart the brain the app started so it
    /// picks them up, or look at the one someone else started again.
    pub(super) fn brain_settings_changed(&mut self) {
        self.refresh_disclosure();
        // A new model or key deserves a new try.
        self.brain_failed = false;
        self.brain_why = None;
        let running = self.brain.is_some();
        match brain::settings_change(running, self.model.status == Status::Connected) {
            brain::SettingsChange::Nothing => {}
            brain::SettingsChange::Reconnect => self.check_brain(),
            brain::SettingsChange::Restart => {
                if self.brain_fingerprint != Some(self.wanted_fingerprint()) {
                    self.reset_session();
                    self.stop_brain();
                    self.brain_failed = false;
                    self.brain_why = None;
                    self.check_brain();
                }
            }
        }
        self.relayout_pages();
        self.relayout();
    }

    // ---- the brain the app starts ----

    fn brain_keys(&self) -> Vec<(String, String)> {
        if system::is_fake() {
            return Vec::new();
        }
        brain::brain_key_accounts(&self.settings.provider, &self.settings.live_provider)
            .into_iter()
            .map(|a| (a.to_string(), keys::read(a).unwrap_or_default()))
            .collect()
    }

    fn wanted_fingerprint(&self) -> u64 {
        let mut keys = self.brain_keys();
        if let Some(stt) = self.settings.effective_stt() {
            keys.push(("__stt".into(), stt));
        }
        if !self.settings.voice_language.is_empty() {
            keys.push(("__lang".into(), self.settings.voice_language.clone()));
        }
        brain::fingerprint(&brain::spec(&self.settings.provider, &self.settings.model), &keys)
    }

    pub(super) fn log_path() -> std::path::PathBuf {
        system::data_dir().join("brain.log")
    }

    /// Start the brain with the selected model and its keys. False when
    /// there is nothing to start (a remote brain URL, no brain installed).
    pub(super) fn start_brain(&mut self) -> bool {
        if self.brain.is_some() || self.brain_failed {
            return false;
        }
        let Some((host, port)) = brain::local_endpoint(&self.settings.brain) else {
            return false;
        };
        let Some((python, flags, bundled)) = std::env::current_exe().ok().and_then(|e| system::brain_command(&e))
        else {
            self.model.brain_note = Some(brain::NOT_INSTALLED.into());
            return false;
        };
        let spec = brain::spec(&self.settings.provider, &self.settings.model);
        let keys = self.brain_keys();
        let stt_spec = self.settings.effective_stt();
        let (spec, stt_spec) = if system::is_fake() {
            ("fake:demo", Some("fake:search"))
        } else {
            (spec.as_str(), stt_spec.as_deref())
        };
        // A fresh owner token per start: the brain serves only the session
        // that proves it, and proves it back (core/src/owner.rs).
        let token = match freefall_client_core::owner::random_hex() {
            Ok(t) => t,
            Err(e) => {
                self.brain_failed = true;
                self.model.brain_note = Some(format!("The brain did not start: {e}"));
                return false;
            }
        };
        let _ = std::fs::create_dir_all(system::data_dir());
        let log = std::fs::File::create(Self::log_path()).ok();
        let err = log.as_ref().and_then(|f| f.try_clone().ok());
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(&python);
        cmd.args(&flags)
            .args(brain::serve_arguments_with_voice(
                &host,
                port,
                spec,
                stt_spec,
                (!self.settings.voice_language.is_empty()).then_some(self.settings.voice_language.as_str()),
            ))
            .envs(brain::child_environment(&keys))
            .creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */)
            // The brain quits when this pipe closes: with the app, even after a crash.
            .stdin(Stdio::piped())
            .stdout(log.map_or_else(Stdio::null, Stdio::from))
            .stderr(err.map_or_else(Stdio::null, Stdio::from));
        if system::is_fake() {
            system::isolate_fake_child(&mut cmd);
            cmd.args(["--decider", "local"]);
        }
        cmd.env(freefall_client_core::owner::TOKEN_ENV, &token)
            .env("FREEFALL_EXIT_WITH_APP", "1");
        if let Some(dir) = python.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            // A checkout's root, so a relative config path works as from a terminal.
            if !bundled && !system::is_fake() {
                cmd.current_dir(dir);
            }
        }
        match cmd.spawn() {
            Ok(child) => {
                self.brain = Some(child);
                self.brain_started = Some(Instant::now());
                self.brain_fingerprint = Some(self.wanted_fingerprint());
                self.brain_bundled = bundled;
                self.brain_port = port;
                self.brain_secrets = keys.into_iter().map(|(_, v)| v).filter(|v| !v.is_empty()).collect();
                self.brain_secrets.push(token.clone());
                self.brain_token = Some(token);
                true
            }
            Err(e) => {
                self.brain_failed = true;
                self.model.brain_note = Some(format!("The brain did not start: {e}"));
                false
            }
        }
    }

    pub(super) fn stop_brain(&mut self) {
        if let Some(mut child) = self.brain.take() {
            // Closing stdin lets the brain exit through its cleanup and delete
            // ~/.freefall/control-<port>.json (#1476); kill only if it hangs,
            // and bound the wait so quit never blocks indefinitely (#1559).
            drop(child.stdin.take());
            let grace = Instant::now() + Duration::from_secs(2);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < grace {
                std::thread::sleep(Duration::from_millis(25));
            }
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let deadline = Instant::now() + Duration::from_secs(3);
                while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        self.brain_started = None;
        self.brain_fingerprint = None;
        self.brain_secrets.clear();
        self.brain_token = None;
    }

    /// Where a session goes and with which owner token. The brain the app
    /// started: its literal address and its token, and it must prove the
    /// token back. With "Start the brain automatically" on, no other program
    /// on that port gets a session (as on the Mac); a brain the user runs on
    /// purpose works with it off. `checking`: a connection check, which may
    /// go on to start the brain when nothing answers.
    pub(super) fn brain_connection(&self, checking: bool) -> Result<(String, Option<String>), String> {
        if self.brain.is_some()
            && let Some(token) = &self.brain_token
            && let Some(url) = brain::own_brain_url(&self.settings.brain)
        {
            return Ok((url, Some(token.clone())));
        }
        if system::is_fake() {
            return Err(brain::OWN_BRAIN_MISSING.into());
        }
        if self.settings.start_brain
            && let Some((host, port)) = brain::local_endpoint(&self.settings.brain)
        {
            if super::listening(&host, port) {
                return Err(brain::foreign_listener_note(port));
            }
            if !checking {
                return Err(brain::OWN_BRAIN_MISSING.into());
            }
        }
        Ok((self.settings.brain.clone(), None))
    }

    /// Called now and then: did the brain the app started stop? Then say
    /// why, from the end of its log, in one sentence.
    pub(super) fn poll_brain(&mut self) {
        let Some(child) = self.brain.as_mut() else {
            return;
        };
        if !matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        self.brain = None;
        self.brain_started = None;
        self.brain_fingerprint = None;
        self.brain_token = None;
        self.brain_failed = true;
        let tail = read_tail(&Self::log_path(), 4096);
        let why = brain::explain(&tail, self.brain_port, self.brain_bundled);
        self.model.brain_note = Some(brain::redact(&why, &self.brain_secrets));
        self.brain_why = self.model.brain_note.clone();
        self.brain_secrets.clear();
        self.model.status = Status::Unreachable;
        if self.demo == Demo::Running {
            self.demo = Demo::Failed(self.model.brain_note.clone().unwrap_or_default());
        }
        self.relayout_pages();
        self.relayout();
    }

    /// What Settings says under the brain: why it is not there, or that it
    /// is one the app did not start (keys saved here do not reach it).
    pub(super) fn brain_facts_note(&self) -> Option<String> {
        if self.model.status == Status::Connected {
            if self.brain.is_none() {
                let p = brain::provider(&self.settings.provider);
                let saved = p.key_account.is_some_and(|a| self.key_saved(a));
                return Some(brain::external_brain_note(&self.settings.brain, p.name, saved));
            }
            return None;
        }
        self.model.brain_note.clone()
    }

    /// Before a task: if the app is starting the brain, the task thread
    /// waits for it to listen (up to 45 s). Starts it first when nothing
    /// answers and the app may.
    pub(super) fn brain_to_wait_for(&mut self) -> Option<(String, u16)> {
        let endpoint = brain::local_endpoint(&self.settings.brain)?;
        if self.model.status == Status::Connected || (self.brain.is_none() && super::listening(&endpoint.0, endpoint.1))
        {
            // Up already (maybe one someone else started): nothing to start or wait for.
            return None;
        }
        if self.brain.is_none() && self.settings.start_brain {
            self.brain_failed = false;
            self.start_brain();
        }
        self.brain.is_some().then_some(endpoint)
    }

    // ---- key checks (first-run page) ----

    pub(super) fn check_key(&mut self, i: usize, sender: Sender<KeyChecked>) {
        if system::is_fake() {
            return;
        }
        let provider = self.settings.provider.clone();
        let st = &mut self.pages[i].setup;
        if !st.draft.can_save() || st.check == Phase::Checking || brain::provider(&provider).key_account.is_none() {
            return;
        }
        st.check = Phase::Checking;
        let key = st.draft.value.trim().to_string();
        let hwnd = self.popover.0 as isize;
        std::thread::spawn(move || {
            // Where the brain will send this key: a custom base URL (a gateway) when one is set.
            let config = system::brain_config_text();
            let env = |k: &str| std::env::var(k).ok();
            let base = keycheck::vendor(&provider).and_then(|v| disclosure::base_url(v, &env, config.as_deref()));
            let cleartext = std::env::var("FREEFALL_ALLOW_CLEARTEXT_BASE_URL").is_ok_and(|v| v == "1");
            let verdict = keycheck::check(&provider, &key, base.as_deref(), cleartext, net::status);
            let _ = sender.send((provider, key, verdict));
            // SAFETY: wakes the UI thread; the window outlives the check.
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_EVENT, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn key_checked(&mut self, (provider, key, verdict): KeyChecked) {
        let Some(i) = self.pages.iter().position(|p| p.kind == PageKind::Onboarding) else {
            return;
        };
        let st = &self.pages[i].setup;
        if self.settings.provider != provider || st.draft.value.trim() != key {
            return; // changed meanwhile
        }
        self.pages[i].setup.check = Phase::Done(verdict);
        if verdict.saves() {
            self.save_setup_key(i);
        }
    }

    pub(super) fn save_setup_key(&mut self, i: usize) {
        let Some(account) = brain::provider(&self.settings.provider).key_account else {
            return;
        };
        if self.pages[i].setup.draft.save(|v| keys::save(account, v)) {
            self.clear_field(i, FieldId::Key);
            self.key_was_saved(account);
        }
    }

    pub(super) fn save_settings_key(&mut self, i: usize) {
        let accounts = brain::key_accounts();
        let account = accounts[self.pages[i].settings.key_account.min(accounts.len() - 1)];
        if self.pages[i].settings.draft.save(|v| keys::save(account, v)) {
            self.clear_field(i, FieldId::Key);
            self.key_was_saved(account);
        }
    }

    // ---- the first-run window ----

    pub(super) fn open_onboarding(&mut self, fresh: bool) {
        let flow = if fresh {
            Flow::default()
        } else {
            Flow::resume(
                self.settings.onboarding_step.as_deref(),
                self.model.consent,
                system::permissions().into_iter().all(|v| v),
            )
        };
        if flow.step == Step::Voice {
            self.refresh_speech_models();
        }
        if let Some(i) = self.pages.iter().position(|p| p.kind == PageKind::Onboarding) {
            if fresh {
                self.pages[i].setup = SetupState {
                    flow,
                    ..SetupState::default()
                };
                self.layout_page(i);
            }
        } else {
            self.open_page(PageKind::Onboarding);
            if let Some(i) = self.pages.iter().position(|p| p.kind == PageKind::Onboarding) {
                self.pages[i].setup.flow = flow;
                self.layout_page(i);
            }
        }
        self.remember_step();
    }

    fn remember_step(&mut self) {
        if self.settings.onboarded {
            return;
        }
        if let Some(pg) = self.pages.iter().find(|p| p.kind == PageKind::Onboarding) {
            self.settings.onboarding_step = Some(pg.setup.flow.step.key().to_string());
            self.store.save_settings(&self.settings);
        }
    }

    pub(super) fn onboarding_scene(&self, pg: &Page) -> (crate::ui::draw::Scene, f32) {
        let st = &pg.setup;
        let saved = self.saved_keys.clone();
        let key_saved = move |a: &str| saved.contains(&a);
        let open_at_sign_in = system::opens_at_sign_in();
        let sending_text = self.model.sending_text();
        let demo_note = match self.demo {
            Demo::Running => self
                .model
                .brain_note
                .as_deref()
                .filter(|_| self.model.status != Status::Connected),
            Demo::Done { .. } if self.demo_instant => Some("instant"),
            _ => None,
        };
        let u = onboarding::Setup {
            flow: &st.flow,
            provider: &self.settings.provider,
            model: &self.settings.model,
            key_saved: &key_saved,
            manual_open: !st.manual_closed,
            first_look: &st.first_look,
            first_look_available: self.first_look_command().is_some(),
            speech: &self.speech_install,
            speech_model: &self.settings.speech_model,
            reduce_motion: system::reduced_motion(),
            guide_elapsed: st.guide_start.map(|start| self.now() - start),
            recipients: &self.model.recipients,
            disclosure: &self.model.disclosure,
            disclosure_new: self.model.disclosure_new.as_deref(),
            consent: self.model.consent,
            capture_mode: self.settings.capture_mode,
            private_app: &self.settings.private_app,
            sending_text: &sending_text,
            draft: &st.draft,
            grants: if st.flow.step == Step::Permissions {
                system::permissions()
            } else {
                [true; 3]
            },
            check: st.check,
            mode: self.model.mode,
            confirm_risky: self.settings.confirm_risky,
            voice_local: self.settings.voice_local,
            cloud_speech: self.settings.cloud_speech,
            voice_on: self.settings.voice_on,
            voice_engine: self.settings.voice_engine,
            talk_hotkey: &self.talk_hotkey_display,
            open_at_sign_in,
            memory_enabled: self.settings.memory_enabled,
            hotkey: &self.model.hotkey,
            hotkey_note: self.hotkey_note.as_deref(),
            guide: st.guide,
            demo: &self.demo,
            demo_note,
            clock: self.now(),
            hover: st.hover,
            scroll: st.scroll,
            height: client_height(pg.hwnd, pg.scale).unwrap_or(onboarding::HEIGHT),
        };
        let (mut scene, max_scroll) =
            onboarding::layout(&u, onboarding::Ob::new(self.palette.appearance), &self.renderer);
        if let Some((old, started)) = &st.previous {
            onboarding::transition(old, &mut scene, self.now() - started, u.reduce_motion);
        }
        (scene, max_scroll)
    }

    /// A move on the first-run page; finishing closes the window.
    fn move_flow(&mut self, i: usize, change: impl FnOnce(&mut Flow, bool) -> bool) {
        let consent = self.model.consent;
        let st = &mut self.pages[i].setup;
        if !change(&mut st.flow, consent) {
            return;
        }
        st.scroll = 0.0;
        if st.flow.finished {
            self.finish_onboarding(i);
            return;
        }
        if st.flow.step == Step::Voice {
            self.refresh_speech_models();
        }
        let mut old = self.pages[i].scene.clone();
        old.inputs.clear();
        self.pages[i].setup.previous = Some((old, self.now()));
        self.remember_step();
    }

    fn finish_onboarding(&mut self, i: usize) {
        self.settings.onboarded = true;
        self.settings.onboarding_step = None;
        self.store.save_settings(&self.settings);
        let hwnd = self.pages[i].hwnd;
        self.close_page(i);
        // SAFETY: our own window.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        self.show_popover();
    }

    fn first_look_command(&self) -> Option<std::process::Command> {
        use std::os::windows::process::CommandExt;
        if !self.settings.start_brain || matches!(self.model.status, Status::Connecting | Status::Connected) {
            return None;
        }
        brain::local_endpoint(&self.settings.brain)?;
        let (path, flags, _) = system::brain_command(&std::env::current_exe().ok()?)?;
        let mut cmd = std::process::Command::new(path);
        cmd.args(flags).creation_flags(0x0800_0000);
        Some(cmd)
    }

    pub(super) fn onboarding_click(&mut self, i: usize, hit: Hit) {
        match hit {
            Hit::FirstLook => {
                let Some(mut cmd) = self.first_look_command() else {
                    return;
                };
                let st = &mut self.pages[i].setup;
                if st.first_rx.is_none() {
                    system::isolate_fake_child(&mut cmd);
                    st.first_look = crate::ui::first_look::FirstLook::Running;
                    st.first_rx = Some(crate::ui::first_look::start(cmd));
                }
            }
            Hit::ToggleManual => self.pages[i].setup.manual_closed ^= true,
            Hit::DownloadSpeechModel(_) | Hit::UseSpeechModel(_) | Hit::CancelSpeechDownload | Hit::UseCloudSpeech => {
                self.settings_click(i, hit);
            }
            Hit::Provider(n) => {
                if let Some((name, _)) = onboarding::MANUAL_PROVIDERS.get(n) {
                    self.choose_provider(name);
                }
            }
            Hit::UseDemo => self.choose_provider("Demo"),
            Hit::CheckKey => {
                let tx = self.checks_tx.clone();
                self.check_key(i, tx);
            }
            Hit::SaveUnchecked => {
                self.save_setup_key(i);
                if self.pages.get(i).is_some_and(|p| p.setup.draft == Draft::default()) {
                    self.pages[i].setup.check = Phase::Done(Verdict::NotVerified);
                }
            }
            Hit::ReplaceKey => {
                self.pages[i].setup.draft.begin_replacement();
                self.pages[i].setup.check = Phase::Idle;
            }
            Hit::CaptureScope(private) => {
                self.settings.capture_mode = if private {
                    crate::ui::store::CaptureMode::App
                } else {
                    crate::ui::store::CaptureMode::Screen
                };
                self.store.save_settings(&self.settings);
                self.sync_capture_model();
                self.sync_draw_overlay_capture();
                self.sync_capture_affinity();
                self.reset_session();
            }
            Hit::PickPrivateApp => self.pick_private_app(i, hit),
            Hit::VoiceLocal(local) => {
                self.settings.voice_local = local;
                if local {
                    self.settings.cloud_speech = false;
                }
                if local && self.model.live {
                    self.set_live(false);
                }
                self.store.save_settings(&self.settings);
                self.brain_settings_changed();
            }
            Hit::VoiceEngine(openai) => {
                self.settings.voice_engine = if openai {
                    crate::ui::store::VoiceEngine::OpenAI
                } else {
                    crate::ui::store::VoiceEngine::System
                };
                self.settings.voice_name.clear();
                self.store.save_settings(&self.settings);
                self.refresh_disclosure();
            }
            Hit::TestVoice => self.play_test_reply(None),
            Hit::Primary => {
                let cur = self.pages[i].setup.flow.step;
                if cur == Step::Share {
                    self.accept_disclosure();
                }
                let granted = system::permissions().into_iter().all(|v| v);
                self.move_flow(i, |f, c| f.next(c, granted));
            }
            Hit::Back => self.move_flow(i, |f, _| f.back()),
            Hit::Skip => self.move_flow(i, |f, c| f.skip(c)),
            Hit::ShowMe => {
                let now = self.now();
                let st = &mut self.pages[i].setup;
                st.guide_start = Some(now);
                st.guide = Guide::at(0.0, system::reduced_motion());
            }
            Hit::TryDryRun => self.run_demo(i),
            Hit::OpenPermission(n) => {
                if let Some(uri) = onboarding::PERMISSIONS.get(n).and_then(|p| p.settings) {
                    system::open_settings(uri);
                }
            }
            Hit::Mode(m) => {
                if m == Mode::Drive && !self.settings.drive_consent {
                    return;
                }
                self.model.mode = m;
                self.settings.mode = m;
                self.store.save_settings(&self.settings);
                self.reset_session();
            }
            Hit::Input(id) => self.focus_field(i, id),
            _ => {}
        }
    }

    pub(super) fn pick_private_app(&mut self, i: usize, hit: Hit) {
        let apps = system::private_apps(&self.settings.private_app);
        let mut items: Vec<&str> = vec!["Pick an app"];
        items.extend(apps.iter().map(String::as_str));
        let checked = if self.settings.private_app.is_empty() {
            Some(0)
        } else {
            apps.iter()
                .position(|a| a.eq_ignore_ascii_case(&self.settings.private_app))
                .map(|idx| idx + 1)
        };
        if let Some(sel) = self.popup(i, hit, &items, checked) {
            self.settings.private_app = if sel == 0 {
                String::new()
            } else {
                apps.get(sel - 1).cloned().unwrap_or_default()
            };
            system::pin_private_app(&mut self.settings);
            self.store.save_settings(&self.settings);
            self.sync_capture_model();
            self.sync_draw_overlay_capture();
            self.sync_capture_affinity();
            self.reset_session();
        }
    }

    pub(super) fn sync_capture_model(&mut self) {
        self.model.capture_mode = self.settings.capture_mode;
        self.model.private_app = self.settings.private_app.clone();
        self.refresh_disclosure();
    }

    /// The practice dry run on your own screen: the picked model in a dry
    /// run, or the instant command with no key.
    fn run_demo(&mut self, i: usize) {
        if !self.pages[i].setup.flow.may_send(self.model.consent) || self.demo == Demo::Running || self.model.busy() {
            return;
        }
        let p = brain::provider(&self.settings.provider);
        let has_key = p.key_account.is_none_or(|a| self.key_saved(a));
        self.demo_instant = !has_key;
        self.demo = Demo::Running;
        let text = if has_key {
            onboarding::DRY_RUN_TEXT
        } else {
            onboarding::INSTANT_DEMO
        };
        self.start_task_in(text.to_string(), Some(Mode::DryRun), false);
    }

    /// A task ended: if it was the practice run, say how it went.
    pub(super) fn demo_ended(&mut self, error: Option<String>) {
        if self.demo != Demo::Running {
            return;
        }
        self.demo = match error {
            Some(e) => Demo::Failed(e),
            None => Demo::Done {
                planned: self.model.history.first().map_or(0, |r| r.steps.len()),
            },
        };
    }

    /// The practice script steps every 1.1 s.
    pub(super) fn tick_guide(&mut self) {
        let now = self.now();
        let mut changed = Vec::new();
        let mut speak_demo = false;
        for (i, pg) in self.pages.iter_mut().enumerate() {
            if let Some((_, started)) = &pg.setup.previous {
                if now - started >= if system::reduced_motion() { 0.15 } else { 0.58 } {
                    pg.setup.previous = None;
                }
                changed.push(i);
            }
            if let Some(start) = pg.setup.guide_start {
                let g = Guide::at(now - start, system::reduced_motion());
                if g != pg.setup.guide || !system::reduced_motion() {
                    pg.setup.guide = g;
                    changed.push(i);
                }
                if g == Guide::Done {
                    pg.setup.guide_start = None;
                    if self.settings.voice_on {
                        speak_demo = true;
                    }
                }
            }
            if let Some(rx) = &pg.setup.first_rx {
                use std::sync::mpsc::TryRecvError;
                let result = match rx.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => continue,
                    Err(TryRecvError::Disconnected) => crate::ui::first_look::FirstLook::Failed,
                };
                pg.setup.first_look = result;
                pg.setup.first_rx = None;
                changed.push(i);
            }
        }
        if speak_demo {
            self.play_test_reply(Some("Found one result: Jev Lindqvist."));
        }
        // The permissions page follows what is switched on in Windows
        // Settings meanwhile, about once a second (as on macOS).
        if self.frames % 30 == 0 {
            for (i, pg) in self.pages.iter().enumerate() {
                if pg.kind == PageKind::Onboarding && pg.setup.flow.step == Step::Permissions && !changed.contains(&i) {
                    changed.push(i);
                }
            }
        }
        for i in changed {
            self.layout_page(i);
        }
    }

    // ---- Settings > Models ----

    pub(super) fn models_click(&mut self, i: usize, hit: Hit) {
        match hit {
            Hit::PickProvider => {
                let names: Vec<&str> = brain::PROVIDERS.iter().map(|p| p.name).collect();
                let current = names.iter().position(|n| *n == self.settings.provider);
                if let Some(n) = self.popup(i, hit, &names, current)
                    && let Some(&name) = names.get(n)
                {
                    self.choose_provider(name);
                }
            }
            Hit::PickKeyAccount => {
                let accounts = brain::key_accounts();
                let current = self.pages[i].settings.key_account;
                if let Some(n) = self.popup(i, hit, &accounts, Some(current))
                    && let Some(pg) = self.pages.get_mut(i)
                {
                    pg.settings.key_account = n;
                    pg.settings.draft = Draft::default();
                }
            }
            Hit::SaveKey => self.save_settings_key(i),
            Hit::ReplaceKey => self.pages[i].settings.draft.begin_replacement(),
            Hit::Input(id) => self.focus_field(i, id),
            _ => {}
        }
    }

    /// A popup menu under a control; the chosen index.
    pub(super) fn popup(&self, i: usize, hit: Hit, items: &[&str], checked: Option<usize>) -> Option<usize> {
        let pg = &self.pages[i];
        let r = pg.scene.hits.iter().find(|(_, h)| *h == hit)?.0;
        // SAFETY: a menu shown and destroyed here, on our own window.
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            for (n, item) in items.iter().enumerate() {
                let text = wide(&crate::ui::i18n::tr(item));
                let flags = if checked == Some(n) {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let _ = AppendMenuW(menu, flags, 100 + n, PCWSTR(text.as_ptr()));
            }
            let mut p = POINT {
                x: (r.x * pg.scale) as i32,
                y: (r.bottom() * pg.scale) as i32,
            };
            let _ = ClientToScreen(pg.hwnd, &mut p);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                p.x,
                p.y,
                None,
                pg.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            (cmd.0 as usize).checked_sub(100).filter(|n| *n < items.len())
        }
    }

    // ---- native text fields ----

    /// Make, place and fill the page's edit controls for its scene's inputs.
    pub(super) fn sync_fields(&mut self, i: usize) {
        let inputs: Vec<Input> = self.pages[i].scene.inputs.clone();
        let scale = self.pages[i].scale;
        let parent = self.pages[i].hwnd;
        // Gone from the scene: destroy.
        let mut k = 0;
        while k < self.pages[i].fields.len() {
            if inputs.iter().any(|inp| inp.id == self.pages[i].fields[k].id) {
                k += 1;
            } else {
                let mut f = self.pages[i].fields.remove(k);
                if matches!(f.id, FieldId::Key) {
                    zero_string(&mut f.pushed);
                }
                // SAFETY: our own child window and font.
                unsafe {
                    let _ = RemoveWindowSubclass(f.hwnd, Some(field_proc), field_index(f.id));
                    let _ = DestroyWindow(f.hwnd);
                    if !f.font.is_invalid() {
                        let _ = DeleteObject(f.font.into());
                    }
                }
            }
        }
        for inp in inputs {
            let pos = self.pages[i].fields.iter().position(|f| f.id == inp.id);
            let n = match pos {
                Some(n) => n,
                None => {
                    // SAFETY: a child edit control of our own window.
                    let made = unsafe {
                        let style = WS_CHILD
                            | WS_VISIBLE
                            | WS_TABSTOP
                            | WINDOW_STYLE(0x0080 /* ES_AUTOHSCROLL */)
                            | if inp.secret {
                                WINDOW_STYLE(0x0020 /* ES_PASSWORD */)
                            } else {
                                WINDOW_STYLE(0)
                            };
                        let instance = GetModuleHandleW(None).ok().map(Into::into);
                        CreateWindowExW(
                            WINDOW_EX_STYLE(0),
                            w!("EDIT"),
                            w!(""),
                            style,
                            0,
                            0,
                            10,
                            10,
                            Some(parent),
                            None,
                            instance,
                            None,
                        )
                    };
                    let Ok(hwnd) = made else { continue };
                    // SAFETY: subclassing our own control.
                    unsafe {
                        let _ = SetWindowSubclass(hwnd, Some(field_proc), field_index(inp.id), 0);
                        if inp.secret {
                            // A bullet, as in Windows' own password boxes.
                            SendMessageW(hwnd, 0x00CC /* EM_SETPASSWORDCHAR */, Some(WPARAM(0x25CF)), None);
                        }
                    }
                    self.pages[i].fields.push(Field {
                        id: inp.id,
                        hwnd,
                        pushed: String::new(),
                        placeholder: String::new(),
                        mono: inp.mono,
                        font_scale: 0.0,
                        font: Default::default(),
                    });
                    self.pages[i].fields.len() - 1
                }
            };
            let f = &mut self.pages[i].fields[n];
            f.placeholder = crate::ui::i18n::tr(&inp.placeholder).into_owned();
            // SAFETY: placing and filling our own control.
            unsafe {
                if f.font_scale != scale {
                    let family = wide(system::edit_font_family(f.mono));
                    let size = if f.mono { 12.0 } else { 13.0 };
                    let font = CreateFontW(
                        -(size * scale).round() as i32,
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        CLEARTYPE_QUALITY,
                        0,
                        PCWSTR(family.as_ptr()),
                    );
                    SendMessageW(f.hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                    if !f.font.is_invalid() {
                        let _ = DeleteObject(f.font.into());
                    }
                    f.font = font;
                    f.font_scale = scale;
                }
                let line = (18.0 * scale).round() as i32;
                let r = inp.rect;
                let _ = SetWindowPos(
                    f.hwnd,
                    None,
                    ((r.x + 7.0) * scale).round() as i32,
                    (r.mid_y() * scale).round() as i32 - line / 2,
                    ((r.w - 14.0) * scale).round() as i32,
                    line,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if inp.value != f.pushed {
                    let text = wide(&inp.value);
                    let _ = SetWindowTextW(f.hwnd, PCWSTR(text.as_ptr()));
                    f.pushed = inp.value.clone();
                }
                let _ = InvalidateRect(Some(f.hwnd), None, true);
            }
        }
    }

    pub(super) fn field_text(&self, i: usize, id: FieldId) -> Option<String> {
        let f = self.pages[i].fields.iter().find(|f| f.id == id)?;
        let mut buf = vec![0u16; 4096];
        // SAFETY: reads our own control into a local buffer.
        let n = unsafe { GetWindowTextW(f.hwnd, &mut buf) }.max(0) as usize;
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    pub(super) fn clear_field(&mut self, i: usize, id: FieldId) {
        if let Some(f) = self.pages[i].fields.iter_mut().find(|f| f.id == id) {
            // SAFETY: our own control.
            unsafe {
                let _ = SetWindowTextW(f.hwnd, w!(""));
            }
            if matches!(id, FieldId::Key) {
                zero_string(&mut f.pushed);
            } else {
                f.pushed.clear();
            }
        }
    }

    pub(super) fn focus_field(&self, i: usize, id: FieldId) {
        if let Some(f) = self.pages.get(i).and_then(|p| p.fields.iter().find(|f| f.id == id)) {
            // SAFETY: our own control.
            unsafe {
                let _ = SetFocus(Some(f.hwnd));
            }
        }
    }

    /// A field's text changed (EN_CHANGE): keys, notes, and history search update live.
    pub(super) fn field_changed(&mut self, i: usize, id: FieldId) {
        let text = self.field_text(i, id).unwrap_or_default();
        match id {
            FieldId::Key => {
                let pg = &mut self.pages[i];
                match pg.kind {
                    PageKind::Onboarding => {
                        pg.setup.draft.value = text;
                        pg.setup.draft.save_failed = false;
                        if pg.setup.check != Phase::Checking {
                            pg.setup.check = Phase::Idle;
                        }
                    }
                    _ => {
                        pg.settings.draft.value = text;
                        pg.settings.draft.save_failed = false;
                    }
                }
                self.layout_page(i);
            }
            FieldId::AppNote => {
                self.pages[i].settings.note_draft = text;
                self.layout_page(i);
            }
            FieldId::HistorySearch => {
                self.pages[i].history.query = text;
                self.pages[i].history.list_scroll = 0.0;
                self.layout_page(i);
            }
            _ => {}
        }
    }

    /// Enter in a field, or the field lost the focus: apply it.
    pub(super) fn field_done(&mut self, i: usize, id: FieldId, enter: bool) {
        let text = self.field_text(i, id).unwrap_or_default();
        match id {
            FieldId::Model => self.commit_model(&text),
            FieldId::BrainUrl => self.commit_brain_url(&text),
            FieldId::Key if enter => match self.pages[i].kind {
                PageKind::Onboarding => {
                    let tx = self.checks_tx.clone();
                    self.check_key(i, tx);
                }
                _ => self.save_settings_key(i),
            },
            FieldId::AppNote if enter => self.add_app_note(i),
            FieldId::Key | FieldId::AppNote | FieldId::HistorySearch => {}
        }
        self.relayout_pages();
        self.relayout();
    }

    /// Colours for a field's text and background.
    pub(super) fn field_colors(&mut self, i: usize, hdc: HDC) -> LRESULT {
        let (ink, bg) = match self.pages[i].kind {
            PageKind::Onboarding => {
                let o = onboarding::Ob::new(self.palette.appearance);
                (o.ink, o.surface)
            }
            _ => (self.palette.ink, self.palette.surface),
        };
        let key = bg.colorref();
        let brush = *self
            .field_brushes
            .entry(key)
            // SAFETY: a brush kept for the app's life.
            .or_insert_with(|| unsafe { CreateSolidBrush(COLORREF(key)) });
        // SAFETY: colours for our field's DC.
        unsafe {
            SetTextColor(hdc, COLORREF(ink.colorref()));
            SetBkColor(hdc, COLORREF(key));
        }
        LRESULT(brush.0 as isize)
    }

    /// The page's messages for its fields; None when not one of them.
    pub(super) fn field_message(&mut self, i: usize, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_COMMAND => {
                let code = (wparam.0 >> 16) as u32;
                let hwnd = HWND(lparam.0 as *mut _);
                let id = self.pages[i].fields.iter().find(|f| f.hwnd == hwnd)?.id;
                match code {
                    EN_CHANGE => self.field_changed(i, id),
                    EN_KILLFOCUS => self.field_done(i, id, false),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_APP_FIELD => {
                self.field_done(i, field_id(wparam.0), true);
                Some(LRESULT(0))
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let target = HWND(lparam.0 as *mut _);
                self.pages[i]
                    .fields
                    .iter()
                    .any(|f| f.hwnd == target)
                    .then(|| self.field_colors(i, HDC(wparam.0 as *mut _)))
            }
            _ => None,
        }
    }

    pub(super) fn destroy_fields(&mut self, i: usize) {
        for mut f in self.pages[i].fields.drain(..) {
            if matches!(f.id, FieldId::Key) {
                zero_string(&mut f.pushed);
            }
            // SAFETY: remove our subclass before the parent destroys the child, then free our font.
            unsafe {
                let _ = RemoveWindowSubclass(f.hwnd, Some(field_proc), field_index(f.id));
                if !f.font.is_invalid() {
                    let _ = DeleteObject(f.font.into());
                }
            }
        }
    }

    pub(super) fn free_brushes(&mut self) {
        for (_, b) in self.field_brushes.drain() {
            // SAFETY: brushes this app made.
            unsafe {
                let _ = DeleteObject(b.into());
            }
        }
    }

    /// A placeholder for a field, for its paint handler.
    fn placeholder(&self, hwnd: HWND) -> Option<(String, crate::ui::theme::Rgba)> {
        let (kind, f) = self
            .pages
            .iter()
            .find_map(|p| p.fields.iter().find(|f| f.hwnd == hwnd).map(|f| (p.kind, f)))?;
        let color = match kind {
            PageKind::Onboarding => {
                let o = onboarding::Ob::new(self.palette.appearance);
                o.ink2.opacity(0.75).over(o.surface)
            }
            _ => self.palette.ink3,
        };
        Some((f.placeholder.clone(), color))
    }

    /// Keys on the first-run window itself: Enter is the primary button,
    /// Esc goes back (as on macOS).
    pub(super) fn onboarding_key(&mut self, i: usize, vk: u16) {
        let hit = if vk == VK_RETURN.0 {
            Hit::Primary
        } else if vk == VK_ESCAPE.0 {
            Hit::Back
        } else {
            return;
        };
        let enabled = self.pages[i].scene.hits.iter().any(|(_, h)| *h == hit);
        if enabled {
            self.page_click(i, hit);
        }
    }

    /// A task waits this long at most for the brain the app is starting.
    pub(super) const BRAIN_WAIT: Duration = Duration::from_secs(45);

    pub(super) fn toggle(&mut self, s: Setting) {
        match s {
            Setting::Companion => {
                self.settings.show_companion = !self.settings.show_companion;
                if !self.settings.show_companion {
                    // SAFETY: hide our own window.
                    unsafe {
                        let _ = ShowWindow(self.companion.hwnd, SW_HIDE);
                    }
                }
            }
            Setting::FollowPointer => self.settings.follow_pointer = !self.settings.follow_pointer,
            Setting::StartBrain => {
                self.settings.start_brain = !self.settings.start_brain;
                self.brain_failed = false;
            }
            Setting::OpenAtSignIn => system::set_open_at_sign_in(!system::opens_at_sign_in()),
            Setting::DriveConsent => {
                self.settings.drive_consent = !self.settings.drive_consent;
                self.model.drive_consent = self.settings.drive_consent;
                if !self.settings.drive_consent && self.settings.mode == Mode::Drive {
                    self.settings.mode = Mode::Background;
                    self.model.mode = Mode::Background;
                }
                self.reset_session();
            }
            Setting::ConfirmRisky => {
                self.settings.confirm_risky = !self.settings.confirm_risky;
                self.reset_session();
            }
            Setting::DrawingOn => {
                self.settings.drawing_on = !self.settings.drawing_on;
                self.set_drawing_paused(!self.settings.drawing_on);
            }
            Setting::DrawingsVisible => {
                self.settings.drawings_visible = !self.settings.drawings_visible;
                self.sync_draw_overlay_capture();
                self.reset_session();
            }
            Setting::LetModelSeeFreefall => {
                self.settings.let_model_see_freefall = !self.settings.let_model_see_freefall;
                self.sync_capture_affinity();
            }
            Setting::Memory => {
                self.settings.memory_enabled = !self.settings.memory_enabled;
                self.refresh_disclosure();
                self.sync_memory_to_worker();
            }
            Setting::PrivateMode => {
                self.settings.capture_mode = match self.settings.capture_mode {
                    crate::ui::store::CaptureMode::Screen => crate::ui::store::CaptureMode::App,
                    crate::ui::store::CaptureMode::App => crate::ui::store::CaptureMode::Screen,
                };
                self.sync_capture_model();
                self.sync_draw_overlay_capture();
                self.sync_capture_affinity();
                self.reset_session();
            }
            Setting::VoiceLocal => {
                self.settings.voice_local = !self.settings.voice_local;
                if self.settings.voice_local {
                    self.settings.cloud_speech = false;
                }
                if self.settings.voice_local && self.model.live {
                    self.set_live(false);
                }
                self.brain_settings_changed();
            }
            Setting::VoiceOn => {
                self.settings.voice_on = !self.settings.voice_on;
                if !self.settings.voice_on {
                    self.stop_speech();
                }
            }
            Setting::UpdateDaily => self.settings.update_daily = !self.settings.update_daily,
        }
        self.store.save_settings(&self.settings);
    }

    pub(super) fn retry_brain(&mut self) {
        self.brain_failed = false;
        self.brain_why = None;
        self.model.brain_note = None;
        self.check_brain();
    }
}

/// The client height of a window in DIPs.
fn client_height(hwnd: HWND, scale: f32) -> Option<f32> {
    let mut r = RECT::default();
    // SAFETY: plain query on our own window.
    unsafe { GetClientRect(hwnd, &mut r).ok()? };
    (r.bottom > 0).then(|| r.bottom as f32 / scale)
}

/// The last `n` bytes of a file, as text.
fn read_tail(p: &std::path::Path, n: u64) -> String {
    let Ok(mut f) = std::fs::File::open(p) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(n)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// A text field in Settings or the first-run window: Enter applies it, Tab
/// moves on, an empty field shows its placeholder.
unsafe extern "system" fn field_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: subclass procedure on our own edit control.
    unsafe {
        match msg {
            WM_KEYDOWN if wparam.0 == VK_RETURN.0 as usize => {
                let _ = PostMessageW(GetParent(hwnd).ok(), WM_APP_FIELD, WPARAM(id), LPARAM(0));
                return LRESULT(0);
            }
            WM_KEYDOWN if wparam.0 == VK_TAB.0 as usize => {
                let prev = GetKeyState(VK_SHIFT.0 as i32) < 0;
                if let Ok(parent) = GetParent(hwnd)
                    && let Ok(next) = GetNextDlgTabItem(parent, Some(hwnd), prev)
                {
                    let _ = SetFocus(Some(next));
                }
                return LRESULT(0);
            }
            WM_CHAR if wparam.0 == 1 => {
                SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                return LRESULT(0);
            }
            WM_CHAR if wparam.0 == 13 || wparam.0 == 9 || wparam.0 == 27 => return LRESULT(0),
            WM_PAINT => {
                let r = DefSubclassProc(hwnd, msg, wparam, lparam);
                if GetWindowTextLengthW(hwnd) == 0 {
                    let ph = APP.with(|a| {
                        a.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().and_then(|a| a.placeholder(hwnd)))
                    });
                    if let Some((text, color)) = ph {
                        let dc = GetDC(Some(hwnd));
                        let font = SendMessageW(hwnd, WM_GETFONT, None, None);
                        let old = SelectObject(dc, windows::Win32::Graphics::Gdi::HGDIOBJ(font.0 as *mut _));
                        SetBkMode(dc, TRANSPARENT);
                        SetTextColor(dc, COLORREF(color.colorref()));
                        let t: Vec<u16> = text.encode_utf16().collect();
                        let _ = TextOutW(dc, 2, 0, &t);
                        SelectObject(dc, old);
                        ReleaseDC(Some(hwnd), dc);
                    }
                }
                return r;
            }
            WM_SETFOCUS | WM_KILLFOCUS | WM_CHAR | WM_KEYUP | WM_PASTE | WM_CUT => {
                let r = DefSubclassProc(hwnd, msg, wparam, lparam);
                let _ = InvalidateRect(Some(hwnd), None, true);
                return r;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

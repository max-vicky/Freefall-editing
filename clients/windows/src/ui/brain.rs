//! Starting the local brain from the app, as the macOS app's
//! `BrainLaunch` does: the providers it offers, the `serve` command line,
//! the keys it hands over, the mode a session really gets, and what to tell
//! the user when the brain does not start. Pure, so it is tested anywhere;
//! the process itself lives in `win::gui::app`.

use freefall_client_core::protocol::Mode;

/// A provider the app offers, with the brain's vendor prefix and key name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// Shown in the UI and saved in settings.json.
    pub name: &'static str,
    /// The brain's spec prefix.
    pub vendor: &'static str,
    /// The Credential Manager entry, which is also the environment variable.
    pub key_account: Option<&'static str>,
    pub default_model: &'static str,
    /// Where to get a key, in plain words.
    pub key_hint: &'static str,
}

impl Provider {
    /// Replays a fixed script without looking at the screen: dry run only.
    pub fn scripted(&self) -> bool {
        self.vendor == "fake"
    }
}

/// Default loopback Whisper server URL for "Voice stays on this PC".
pub const VOICE_LOCAL_URL: &str = "http://127.0.0.1:8178/v1";

/// Spoken languages offered in Settings > Voice (ISO 639-1; empty = auto-detect).
pub const VOICE_LANGUAGES: [(&str, &str); 13] = [
    ("", "Detect automatically"),
    ("en", "English"),
    ("zh", "Chinese"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("pt", "Portuguese (Brazil)"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ru", "Russian"),
    ("it", "Italian"),
];

/// On-device speech models managed by `freefall speech-model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalSpeechModel {
    pub id: &'static str,
    pub name: &'static str,
    pub size: &'static str,
    pub note: &'static str,
    pub is_default: bool,
}

pub const LOCAL_SPEECH_MODELS: [LocalSpeechModel; 4] = [
    LocalSpeechModel {
        id: "parakeet:v3",
        name: "Parakeet v3",
        size: "670 MB",
        note: "Fast, accurate, 25 European languages.",
        is_default: true,
    },
    LocalSpeechModel {
        id: "canary:180m-flash",
        name: "Canary 180M Flash",
        size: "580 MB",
        note: "Lightweight multilingual model (English, German, French, Spanish).",
        is_default: false,
    },
    LocalSpeechModel {
        id: "whisper:small",
        name: "Whisper Small",
        size: "250 MB",
        note: "Smallest download, 99 languages including Chinese.",
        is_default: false,
    },
    LocalSpeechModel {
        id: "whisper:turbo",
        name: "Whisper Turbo",
        size: "1.1 GB",
        note: "Best accuracy across 99 languages including Chinese.",
        is_default: false,
    },
];

/// Providers available through the Windows brain. The signed-in account
/// bridges require executable ownership checks that are macOS-only upstream.
pub const PROVIDERS: [Provider; 7] = [
    Provider {
        name: "OpenRouter",
        vendor: "openrouter",
        key_account: Some("OPENROUTER_API_KEY"),
        default_model: "google/gemini-3.1-flash-lite",
        key_hint: "One key for many models: openrouter.ai/keys",
    },
    Provider {
        name: "OpenAI",
        vendor: "openai",
        key_account: Some("OPENAI_API_KEY"),
        default_model: "gpt-6-luna",
        key_hint: "platform.openai.com/api-keys",
    },
    Provider {
        name: "Anthropic",
        vendor: "anthropic",
        key_account: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-haiku-5-5",
        key_hint: "console.anthropic.com/settings/keys",
    },
    Provider {
        name: "Gemini",
        vendor: "gemini",
        key_account: Some("GEMINI_API_KEY"),
        default_model: "gemini-3.1-flash-lite",
        key_hint: "aistudio.google.com/apikey",
    },
    Provider {
        name: "DeepSeek",
        vendor: "deepseek",
        key_account: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-flash",
        key_hint: "platform.deepseek.com/api_keys",
    },
    Provider {
        name: "Local",
        vendor: "ollama",
        key_account: None,
        default_model: "qwen2.5vl:7b",
        key_hint: "Runs on this PC with Ollama, no key needed",
    },
    Provider {
        name: "Demo",
        vendor: "fake",
        key_account: None,
        default_model: "demo",
        key_hint: "A scripted model for a first look: no key, no network",
    },
];

/// The provider called `name` (any case), else the first one.
pub fn provider(name: &str) -> Provider {
    PROVIDERS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .copied()
        .unwrap_or(PROVIDERS[0])
}

/// Every key the app can keep (Settings > Models > API keys).
pub fn key_accounts() -> Vec<&'static str> {
    PROVIDERS.iter().filter_map(|p| p.key_account).collect()
}

/// "OpenRouter" + "google/gemini-3.1-flash-lite" -> "openrouter:google/gemini-3.1-flash-lite".
pub fn spec(provider_name: &str, model: &str) -> String {
    let p = provider(provider_name);
    let m = model.trim();
    format!("{}:{}", p.vendor, if m.is_empty() { p.default_model } else { m })
}

/// The mode a session really gets. The Demo model is always a dry run (its
/// script would click and type blindly) or Guide (which never acts), and
/// Drive needs consent.
pub fn effective_mode(requested: Mode, provider_name: &str, drive_consent: bool) -> Mode {
    if provider(provider_name).scripted() {
        return if requested == Mode::Guide {
            Mode::Guide
        } else {
            Mode::DryRun
        };
    }
    if requested == Mode::Drive && !drive_consent {
        return Mode::DryRun;
    }
    requested
}

/// The keys handed to the brain the app starts: the selected provider's,
/// the Live model's key, and the OpenAI key, which the brain uses for
/// push-to-talk speech-to-text and the safety checker (it falls back to an
/// offline checker without one). Other saved keys stay in Credential Manager.
pub fn brain_key_accounts(provider_name: &str, live_provider: &str) -> Vec<&'static str> {
    if provider(provider_name).scripted() {
        return Vec::new();
    }
    let live_vendor = live_provider.split(':').next().unwrap_or("").to_ascii_lowercase();
    let live_key = match live_vendor.as_str() {
        "gemini-live" | "gemini" => Some("GEMINI_API_KEY"),
        "openai-realtime" | "realtime" | "openai" => Some("OPENAI_API_KEY"),
        _ => None,
    };
    let mut out = Vec::new();
    for a in [provider(provider_name).key_account, live_key, Some("OPENAI_API_KEY")]
        .into_iter()
        .flatten()
    {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// Environment added for the brain the app starts: the saved keys (that
/// process only; never arguments, files or the WebSocket), the key names
/// (never values) so the brain can say where its key came from, and the
/// exit-with-app switch: the brain quits when the app's end of its stdin
/// closes, so a crashed app never leaves a brain with old keys behind.
pub fn child_environment(keys: &[(String, String)]) -> Vec<(String, String)> {
    let mut given: Vec<&(String, String)> = keys.iter().filter(|(_, v)| !v.is_empty()).collect();
    given.sort();
    let mut env: Vec<(String, String)> = given.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let names: Vec<&str> = given.iter().map(|(k, _)| k.as_str()).collect();
    env.push(("FREEFALL_APP_KEYS".into(), names.join(",")));
    env.push(("FREEFALL_EXIT_WITH_APP".into(), "1".into()));
    env.push(("PYTHONUNBUFFERED".into(), "1".into()));
    env
}

/// What the brain was started with, so a changed model or key restarts it.
/// Kept in memory only.
pub fn fingerprint(spec: &str, keys: &[(String, String)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    spec.hash(&mut h);
    let mut given: Vec<&(String, String)> = keys.iter().filter(|(_, v)| !v.is_empty()).collect();
    given.sort();
    given.hash(&mut h);
    h.finish()
}

/// What a change of provider, model or key does to a running setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsChange {
    /// Nothing runs yet: the next task uses the new settings.
    Nothing,
    /// A brain someone else started: check it again (Demo = dry run applies per task).
    Reconnect,
    /// The brain the app started: stop it and start it again.
    Restart,
}

pub fn settings_change(brain_running: bool, connected: bool) -> SettingsChange {
    if brain_running {
        SettingsChange::Restart
    } else if connected {
        SettingsChange::Reconnect
    } else {
        SettingsChange::Nothing
    }
}

/// Plain words when the app talks to a brain it did not start: keys saved
/// in the app are not pushed to it.
pub fn external_brain_note(brain_url: &str, provider_name: &str, key_saved: bool) -> String {
    let p = provider(provider_name);
    let mut note = format!("Using the brain already running at {brain_url}.");
    if let (Some(account), true) = (p.key_account, key_saved) {
        note += &format!(
            " Your {} key is saved in Freefall, but this brain was started outside the app and uses its own environment ({account}).",
            p.name
        );
    }
    note
}

/// Take key values and common token shapes out of text shown in the UI.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut t = text.to_string();
    for s in secrets.iter().filter(|s| s.chars().count() >= 8) {
        t = t.replace(s.as_str(), "[redacted]");
    }
    // sk-..., AIza... and Bearer tokens, without a regex engine.
    let mut out = String::with_capacity(t.len());
    let mut rest = t.as_str();
    while !rest.is_empty() {
        let token_at = |prefix: &str, min: usize| -> Option<usize> {
            let tail = rest.strip_prefix(prefix)?;
            let n = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .count();
            (n >= min).then_some(prefix.len() + n)
        };
        let boundary = out.chars().last().is_none_or(|c| !c.is_ascii_alphanumeric());
        if boundary && let Some(n) = token_at("sk-", 8).or_else(|| token_at("AIza", 30)) {
            out.push_str("[redacted]");
            rest = &rest[n..];
            continue;
        }
        if boundary && rest.len() >= 7 && rest.is_char_boundary(7) && rest[..7].eq_ignore_ascii_case("bearer ") {
            let tail = &rest[7..];
            let n = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || "._~+/=-".contains(*c))
                .count();
            if n >= 6 {
                out.push_str(&rest[..7]);
                out.push_str("[redacted]");
                rest = &tail[n..];
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// What Settings says about a brain address it does not accept.
pub const BRAIN_URL_RULE: &str =
    "Enter a ws:// address on this PC (127.0.0.1, localhost or [::1]) in Settings > Brain.";

/// A WebSocket address the app may connect to: ws:// on this PC (127.0.0.1,
/// localhost or [::1]) with a valid port, no user info, no fragment. The
/// client has no TLS stack and the transport refuses any other host, so a
/// remote address would send screenshots unencrypted: Settings refuses it.
pub fn valid_brain_url(value: &str) -> bool {
    valid_ws_url(value) && local_endpoint_of(value).is_some()
}

fn valid_ws_url(value: &str) -> bool {
    let v = value.trim();
    if v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = v.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("ws") || v.contains('#') {
        return false;
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let Some((host, port)) = split_host_port(authority) else {
        return false;
    };
    !host.is_empty() && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0))
}

fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if let Some(rest) = authority.strip_prefix('[') {
        // [::1]:8765
        let (h, tail) = rest.split_once(']')?;
        if tail.is_empty() {
            return Some((h, None));
        }
        return tail.strip_prefix(':').map(|p| (h, Some(p)));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => Some((h, Some(p))),
        None => Some((authority, None)),
    }
}

/// Host and port when the brain URL points at this PC (the only case the
/// app starts a brain).
pub fn local_endpoint(url: &str) -> Option<(String, u16)> {
    if !valid_ws_url(url) {
        return None;
    }
    local_endpoint_of(url)
}

fn local_endpoint_of(url: &str) -> Option<(String, u16)> {
    let rest = url.trim().split_once("://")?.1;
    let (host, port) = split_host_port(rest.split(['/', '?']).next()?)?;
    let host = host.to_ascii_lowercase();
    if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return None;
    }
    let host = if host == "localhost" {
        "127.0.0.1".to_string()
    } else {
        host
    };
    Some((host, port.and_then(|p| p.parse().ok()).unwrap_or(8765)))
}

/// The address of the brain the app started, with the literal host it
/// bound (127.0.0.1, not "localhost"), so the name cannot resolve to another
/// listener, such as one on [::1], that would relay the owner proof.
pub fn own_brain_url(url: &str) -> Option<String> {
    let (host, port) = local_endpoint(url)?;
    let rest = url.trim().split_once("://")?.1;
    let tail = &rest[rest.find(['/', '?']).unwrap_or(rest.len())..];
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    Some(format!("ws://{host}:{port}{tail}"))
}

/// What the app says when another program holds the port of the brain it
/// would start. That program gets no session (as on the Mac).
pub fn foreign_listener_note(port: u16) -> String {
    format!(
        "Another program is using port {port}, so Freefall did not connect to it. Quit that program, or to use a brain you started yourself, turn off Start the brain automatically in Settings > Brain."
    )
}

/// What the app says when auto-start is on but the brain it started is not
/// there to prove itself; it opens no session then.
pub const OWN_BRAIN_MISSING: &str = "The brain Freefall started is not running, so Freefall did not connect. Retry, or to use a brain you started yourself, turn off Start the brain automatically in Settings > Brain.";

/// `serve` arguments for the brain the app starts.
pub fn serve_arguments(host: &str, port: u16, provider_spec: &str) -> Vec<String> {
    serve_arguments_with_voice(host, port, provider_spec, None, None)
}

/// `serve` arguments including optional STT spec (`whisper-local` or on-device
/// speech model id) and ISO 639-1 speech language.
pub fn serve_arguments_with_voice(
    host: &str,
    port: u16,
    provider_spec: &str,
    stt: Option<&str>,
    stt_language: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "-m",
        "freefall.cli",
        "serve",
        "--host",
        host,
        "--port",
        &port.to_string(),
        "--provider",
        provider_spec,
        "--only-named-hosted",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(s) = stt.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--stt".into());
        args.push(s.into());
    }
    if let Some(l) = stt_language.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--stt-language".into());
        args.push(l.into());
    }
    args
}

pub const NOT_INSTALLED: &str =
    "Freefall could not find its brain. Put freefall-app.exe in the Freefall folder, next to its .venv.";

/// The tail of the brain's log, in one plain sentence. `bundled`: the
/// brain shipped with the app, so the fix is a fresh download.
pub fn explain(log_tail: &str, port: u16, bundled: bool) -> String {
    let t = log_tail;
    let missing = t.contains("No module named") || t.contains("ModuleNotFoundError");
    if bundled && (missing || t.contains("DLL load failed")) {
        return "Freefall's built-in brain is damaged. Download Freefall again and replace it.".into();
    }
    if missing {
        return "The brain's Python setup is incomplete. In the Freefall folder, run: uv sync".into();
    }
    if t.contains("already in use")
        || t.contains("Errno 10048")
        || t.contains("WinError 10048")
        || t.contains("only one usage of each socket address")
    {
        return format!("Port {port} is taken by another program. Quit it, or change the brain URL in Settings.");
    }
    if t.contains("requires a different Python") || t.contains("SyntaxError") {
        return "The brain needs Python 3.11 or newer. In the Freefall folder, run: uv sync".into();
    }
    if let Some(last) = t.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        let short: String = last.chars().take(160).collect();
        return format!("The brain stopped: {short}");
    }
    "The brain did not start. See brain.log in Freefall's data folder (Settings > Privacy).".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_and_specs_match_the_mac_app() {
        assert_eq!(provider("anthropic").name, "Anthropic");
        assert_eq!(provider("nope").name, "OpenRouter");
        assert_eq!(spec("OpenRouter", ""), "openrouter:google/gemini-3.1-flash-lite");
        assert_eq!(spec("Local", " llava "), "ollama:llava");
        assert_eq!(spec("Demo", "demo"), "fake:demo");
        assert_eq!(key_accounts().len(), 5);
        assert!(PROVIDERS.iter().all(|p| p.vendor != "chatgpt"));
        let args = serve_arguments("127.0.0.1", 8765, "fake:demo");
        assert!(args.iter().any(|s| s == "--only-named-hosted"));
    }

    #[test]
    fn the_demo_model_never_acts() {
        assert_eq!(effective_mode(Mode::Background, "Demo", false), Mode::DryRun);
        assert_eq!(effective_mode(Mode::Guide, "Demo", false), Mode::Guide);
        assert_eq!(effective_mode(Mode::Background, "OpenAI", false), Mode::Background);
        assert_eq!(effective_mode(Mode::Drive, "OpenAI", false), Mode::DryRun);
        assert_eq!(effective_mode(Mode::Drive, "OpenAI", true), Mode::Drive);
    }

    #[test]
    fn keys_for_the_brain() {
        assert_eq!(
            brain_key_accounts("Anthropic", "gemini-live:gemini-4-live"),
            ["ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY"]
        );
        assert_eq!(brain_key_accounts("OpenAI", ""), ["OPENAI_API_KEY"]);
        assert!(brain_key_accounts("Demo", "").is_empty());
        let env = child_environment(&[
            ("OPENAI_API_KEY".into(), "".into()),
            ("ANTHROPIC_API_KEY".into(), "sk-ant".into()),
        ]);
        assert!(env.contains(&("ANTHROPIC_API_KEY".into(), "sk-ant".into())));
        assert!(!env.iter().any(|(k, _)| k == "OPENAI_API_KEY"));
        assert!(env.contains(&("FREEFALL_APP_KEYS".into(), "ANTHROPIC_API_KEY".into())));
        assert!(env.contains(&("FREEFALL_EXIT_WITH_APP".into(), "1".into())));
        let a = fingerprint("openai:x", &[("A".into(), "1".into())]);
        assert_eq!(
            a,
            fingerprint("openai:x", &[("A".into(), "1".into()), ("B".into(), "".into())])
        );
        assert_ne!(a, fingerprint("openai:x", &[("A".into(), "2".into())]));
        assert_ne!(a, fingerprint("openai:y", &[("A".into(), "1".into())]));
    }

    #[test]
    fn settings_changes() {
        assert_eq!(settings_change(true, true), SettingsChange::Restart);
        assert_eq!(settings_change(false, true), SettingsChange::Reconnect);
        assert_eq!(settings_change(false, false), SettingsChange::Nothing);
    }

    #[test]
    fn brain_urls() {
        assert!(valid_brain_url("ws://127.0.0.1:8765/ws"));
        // Only this PC: no TLS here, and the transport refuses other hosts.
        assert!(!valid_brain_url("wss://brain.example.com/ws"));
        assert!(!valid_brain_url("ws://brain.lan:8765/ws"));
        assert!(!valid_brain_url("ws://192.168.1.5:8765/ws"));
        assert!(!valid_brain_url("wss://127.0.0.1:8765/ws"));
        assert!(valid_brain_url("ws://localhost:8765/v1/session"));
        assert!(valid_brain_url("ws://[::1]:8765/v1/session"));
        assert_eq!(
            own_brain_url("ws://localhost:9000/v1/session").as_deref(),
            Some("ws://127.0.0.1:9000/v1/session")
        );
        assert_eq!(
            own_brain_url("ws://[::1]/v1/session").as_deref(),
            Some("ws://[::1]:8765/v1/session")
        );
        assert_eq!(own_brain_url("ws://brain.lan:8765/ws"), None);
        assert!(!valid_brain_url("http://127.0.0.1:8765"));
        assert!(!valid_brain_url("ws://:8765"));
        assert!(!valid_brain_url("ws://u:p@127.0.0.1/ws"));
        assert!(!valid_brain_url("ws://127.0.0.1:99999/ws"));
        assert!(!valid_brain_url("ws://[::1/ws"));
        assert!(!valid_brain_url("ws://[::1]extra/ws"));
        assert!(!valid_brain_url("ws://127.0.0.1:8765/ws bad"));
        assert!(valid_brain_url("ws://127.0.0.1:8765?token=1"));
        assert_eq!(
            local_endpoint("ws://localhost:9000/ws"),
            Some(("127.0.0.1".into(), 9000))
        );
        assert_eq!(local_endpoint("ws://127.0.0.1/ws"), Some(("127.0.0.1".into(), 8765)));
        assert_eq!(local_endpoint("ws://[::1]:8765/ws"), Some(("::1".into(), 8765)));
        assert_eq!(local_endpoint("ws://brain.lan:8765/ws"), None);
        assert_eq!(
            serve_arguments("127.0.0.1", 8765, "fake:demo")[3..],
            [
                "--host",
                "127.0.0.1",
                "--port",
                "8765",
                "--provider",
                "fake:demo",
                "--only-named-hosted"
            ]
        );
    }

    #[test]
    fn notes_and_redaction() {
        assert_eq!(
            external_brain_note("ws://x/ws", "Anthropic", true),
            "Using the brain already running at ws://x/ws. Your Anthropic key is saved in Freefall, but this brain was started outside the app and uses its own environment (ANTHROPIC_API_KEY)."
        );
        assert_eq!(
            external_brain_note("ws://x/ws", "Local", true),
            "Using the brain already running at ws://x/ws."
        );
        let r = redact(
            "bad key sk-abcdefghijkl and Bearer abc.def-123 and bearer xyz987654 and mysecretvalue",
            &["mysecretvalue".into()],
        );
        assert_eq!(
            r,
            "bad key [redacted] and Bearer [redacted] and bearer [redacted] and [redacted]"
        );
        assert_eq!(redact("task-1234567890", &[]), "task-1234567890");
    }

    #[test]
    fn explains_the_log() {
        assert!(explain("ModuleNotFoundError: No module named 'x'", 8765, false).contains("uv sync"));
        assert!(explain("OSError: [WinError 10048] only one usage", 8765, false).starts_with("Port 8765"));
        assert_eq!(
            explain("a\nValueError: boom\n\n", 8765, false),
            "The brain stopped: ValueError: boom"
        );
        assert!(explain("", 8765, false).contains("brain.log"));
    }
}

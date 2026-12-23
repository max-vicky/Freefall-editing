//! May a request start now? One answer for the ask box, the talk button and
//! the global talk key, so a guard in the UI is never the only one.

use crate::models;
use crate::settings::Settings;

/// Why a request in `mode` (inside `app`, if one was picked) cannot start:
/// an error code the UI translates. `model_ready`: the chosen model has what
/// it needs (its key, or it needs none).
pub fn refusal(s: &Settings, model_ready: bool, mode: &str, app: Option<&str>) -> Option<&'static str> {
    // First the model: without it the disclosure would name a company nobody chose yet.
    if !model_ready {
        return Some("no_key");
    }
    // Nothing is sent before the disclosure covers everyone who would receive data.
    if !s.consent_covered() {
        return Some("consent");
    }
    // Background mode works inside one app.
    if models::effective_mode(&s.provider, mode) == "background" && app.is_none_or(|a| a.trim().is_empty()) {
        return Some("pick_app");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(provider: &str, accepted: &[&str]) -> Settings {
        Settings {
            provider: provider.into(),
            consent_given: !accepted.is_empty(),
            consent_recipients: accepted.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn nothing_starts_without_a_key_then_without_the_consent() {
        let s = settings("anthropic", &[]);
        assert_eq!(refusal(&s, false, "dry-run", None), Some("no_key"));
        assert_eq!(refusal(&s, true, "dry-run", None), Some("consent"));
        let ok = settings("anthropic", &["Anthropic"]);
        assert_eq!(refusal(&ok, false, "dry-run", None), Some("no_key"));
        assert_eq!(refusal(&ok, true, "dry-run", None), None);
    }

    #[test]
    fn background_needs_an_app_except_for_the_demo_which_never_acts() {
        let s = settings("anthropic", &["Anthropic"]);
        assert_eq!(refusal(&s, true, "background", None), Some("pick_app"));
        assert_eq!(refusal(&s, true, "background", Some("  ")), Some("pick_app"));
        assert_eq!(refusal(&s, true, "background", Some("notepad")), None);
        assert_eq!(refusal(&s, true, "guide", None), None);
        let mut demo = settings("demo", &[]);
        demo.consent_given = true;
        assert_eq!(refusal(&demo, true, "background", None), None);
    }
}

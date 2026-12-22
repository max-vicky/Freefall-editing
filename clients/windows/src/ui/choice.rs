//! Is the selected model able to do real work, and if not, what to tell
//! the user and what to offer: the macOS app's `ModelChoice`, less the
//! ChatGPT plan (not on Windows).

use super::brain;

/// Shown wherever the Demo model is selected.
pub const DEMO_NOTICE: &str = "This is the Demo model. It is a scripted demo: it shows a plan and where it would act, but it never clicks or types. Pick a real model to get work done.";

/// Under the Demo model on the agent page.
pub const DEMO_LINE: &str =
    "Demo runs on this PC and never acts. It shows a plan and where it would act. Pick a real model to get work done.";

/// What the popover offers when the selected model cannot do real work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The provider to switch to; None: open Settings > Models.
    pub provider: Option<&'static str>,
    pub title: String,
    pub note: String,
}

/// The Demo model, or a provider whose key is not saved.
pub fn needs_real_model(provider: &str, key_saved: &dyn Fn(&str) -> bool) -> bool {
    let p = brain::provider(provider);
    if p.scripted() {
        return true;
    }
    p.key_account.is_some_and(|a| !key_saved(a))
}

/// The offer for the selected provider, None when it can already work: a
/// provider whose key is saved, else Settings.
pub fn offer(provider: &str, key_saved: &dyn Fn(&str) -> bool) -> Option<Offer> {
    if !needs_real_model(provider, key_saved) {
        return None;
    }
    let p = brain::provider(provider);
    let why = if p.scripted() {
        DEMO_NOTICE.to_string()
    } else {
        format!("{} needs a key before it can work.", p.name)
    };
    if let Some(ready) = brain::PROVIDERS.iter().find(|q| q.key_account.is_some_and(key_saved)) {
        return Some(Offer {
            provider: Some(ready.name),
            title: format!("Use {}", ready.name),
            note: format!("{why} Your {} key is already saved.", ready.name),
        });
    }
    Some(Offer {
        provider: None,
        title: "Pick a real model".into(),
        note: if p.scripted() {
            why
        } else {
            format!("{why} Paste it in Settings > Models, or pick another model.")
        },
    })
}

/// Saving a key while the Demo model is selected selects that key's
/// provider: Demo never silently stays on after the user set up a real one.
pub fn provider_after_saving_key(current: &str, account: &str) -> Option<&'static str> {
    if !brain::provider(current).scripted() {
        return None;
    }
    brain::PROVIDERS
        .iter()
        .find(|p| p.key_account == Some(account))
        .map(|p| p.name)
}

/// "OpenAI needs a key. Paste it in Settings > Models." when one is missing.
pub fn missing_key(provider: &str, key_saved: &dyn Fn(&str) -> bool) -> Option<String> {
    let p = brain::provider(provider);
    let a = p.key_account?;
    (!key_saved(a)).then(|| format!("{} needs a key. Paste it in Settings > Models.", p.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers() {
        let none = |_: &str| false;
        let anthropic = |a: &str| a == "ANTHROPIC_API_KEY";
        assert_eq!(offer("Local", &none), None);
        assert_eq!(offer("Anthropic", &anthropic), None);
        let o = offer("Demo", &anthropic).unwrap();
        assert_eq!(o.provider, Some("Anthropic"));
        assert_eq!(o.title, "Use Anthropic");
        assert!(o.note.starts_with("This is the Demo model."));
        assert!(o.note.ends_with("Your Anthropic key is already saved."));
        let o = offer("OpenAI", &none).unwrap();
        assert_eq!(o.provider, None);
        assert_eq!(o.title, "Pick a real model");
        assert_eq!(
            o.note,
            "OpenAI needs a key before it can work. Paste it in Settings > Models, or pick another model."
        );
        assert_eq!(offer("Demo", &none).unwrap().note, DEMO_NOTICE);
    }

    #[test]
    fn saving_a_key_leaves_the_demo() {
        assert_eq!(provider_after_saving_key("Demo", "GEMINI_API_KEY"), Some("Gemini"));
        assert_eq!(provider_after_saving_key("OpenAI", "GEMINI_API_KEY"), None);
        assert_eq!(
            missing_key("DeepSeek", &|_| false).unwrap(),
            "DeepSeek needs a key. Paste it in Settings > Models."
        );
        assert_eq!(missing_key("Local", &|_| false), None);
    }
}

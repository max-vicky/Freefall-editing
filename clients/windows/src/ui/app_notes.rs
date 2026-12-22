//! Per-app notes (`freefall.cli notes --json list|add|remove`),
//! 1:1 port of `app/Sources/FreefallCore/AppNotes.swift`.

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Answer {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub apps: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub enabled: bool,
}

impl Answer {
    pub fn app_names(&self) -> Vec<&str> {
        self.apps.keys().map(String::as_str).collect()
    }
}

/// Parse the last JSON object line from `notes --json` stdout.
pub fn parse(output: &[u8]) -> Option<Answer> {
    let text = String::from_utf8_lossy(output);
    let last = text.lines().rev().find(|l| l.trim_start().starts_with('{'))?;
    serde_json::from_str(last.trim()).ok()
}

pub fn list_args() -> Vec<String> {
    vec![
        "-m".into(),
        "freefall.cli".into(),
        "notes".into(),
        "--json".into(),
        "list".into(),
    ]
}

pub fn add_args(app: &str, note: &str) -> Vec<String> {
    vec![
        "-m".into(),
        "freefall.cli".into(),
        "notes".into(),
        "--json".into(),
        "add".into(),
        "--".into(),
        app.to_string(),
        note.to_string(),
    ]
}

pub fn remove_args(app: &str) -> Vec<String> {
    vec![
        "-m".into(),
        "freefall.cli".into(),
        "notes".into(),
        "--json".into(),
        "remove".into(),
        "--".into(),
        app.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_last_json_line() {
        let raw =
            b"warning: something\n{\"ok\":true,\"apps\":{\"Notepad\":[\"Always save as UTF-8\"]},\"enabled\":true}\n";
        let ans = parse(raw).unwrap();
        assert!(ans.ok);
        assert!(ans.enabled);
        assert_eq!(
            ans.apps.get("Notepad").unwrap(),
            &vec!["Always save as UTF-8".to_string()]
        );
    }
}

//! Local memory of recent user tasks and stated preferences (`~/.freefall/memory.json`),
//! 1:1 port of `app/Sources/FreefallCore/Memory.swift`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_TASKS: usize = 12;
pub const MAX_PREFERENCES: usize = 12;
pub const MAX_ENTRY_CHARS: usize = 200;
pub const MAX_CONTEXT_CHARS: usize = 1_500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub text: String,
    /// Unix timestamp in seconds.
    #[serde(default)]
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryContents {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub tasks: Vec<MemoryEntry>,
    #[serde(default)]
    pub preferences: Vec<MemoryEntry>,
}

fn default_version() -> u32 {
    1
}

impl Default for MemoryContents {
    fn default() -> Self {
        Self {
            version: 1,
            tasks: Vec::new(),
            preferences: Vec::new(),
        }
    }
}

impl MemoryContents {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.preferences.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct MemoryStore {
    pub dir: PathBuf,
    pub contents: MemoryContents,
}

impl MemoryStore {
    pub fn default_dir() -> PathBuf {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".freefall")
    }

    pub fn open(dir: PathBuf) -> Self {
        let mut s = Self {
            dir,
            contents: MemoryContents::default(),
        };
        s.contents = s.load();
        s
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("memory.json")
    }

    pub fn load(&self) -> MemoryContents {
        let Ok(bytes) = fs::read(self.path()) else {
            return MemoryContents::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Record a user task plus any stated preference inside it.
    pub fn record(&mut self, task: &str, unix_now: i64) {
        let Some(t) = clean(task) else { return };
        self.contents.tasks.retain(|e| !e.text.eq_ignore_ascii_case(&t));
        self.contents.tasks.insert(0, MemoryEntry { text: t, at: unix_now });
        self.contents.tasks.truncate(MAX_TASKS);

        if let Some(pref) = stated_preference(task).and_then(|p| clean(&p)) {
            self.contents
                .preferences
                .retain(|e| !e.text.eq_ignore_ascii_case(&pref));
            self.contents.preferences.insert(
                0,
                MemoryEntry {
                    text: pref,
                    at: unix_now,
                },
            );
            self.contents.preferences.truncate(MAX_PREFERENCES);
        }
        let _ = self.save();
    }

    pub fn clear(&mut self) {
        self.contents = MemoryContents::default();
        let _ = fs::remove_file(self.path());
    }

    pub fn save(&self) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(&self.contents).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!(".memory.{}.tmp", std::process::id()));
        if let Err(e) = fs::write(&tmp, data) {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        if let Err(e) = fs::rename(&tmp, self.path()) {
            let _ = fs::remove_file(self.path());
            if fs::rename(&tmp, self.path()).is_err() {
                let _ = fs::remove_file(&tmp);
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    /// Short planner context string (`""` when empty).
    pub fn context(&self) -> String {
        format_context(&self.contents)
    }

    pub fn exists_in(dir: &Path) -> bool {
        dir.join("memory.json").is_file()
    }
}

pub fn format_context(c: &MemoryContents) -> String {
    if c.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    if !c.preferences.is_empty() {
        let prefs: Vec<&str> = c.preferences.iter().map(|e| e.text.as_str()).collect();
        lines.push(format!("Stated preferences: {}", prefs.join(" | ")));
    }
    if !c.tasks.is_empty() {
        let tasks: Vec<&str> = c.tasks.iter().map(|e| e.text.as_str()).collect();
        lines.push(format!("Recent tasks (newest first): {}", tasks.join(" | ")));
    }
    lines.join("\n").chars().take(MAX_CONTEXT_CHARS).collect()
}

/// Extract a stated preference ("Remember that I use Arc", "I prefer dark mode", ...).
pub fn stated_preference(text: &str) -> Option<String> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    for p in ["remember that ", "remember: ", "remember "] {
        if lower.starts_with(p) {
            return Some(t[p.len()..].to_string());
        }
    }
    for p in ["记住：", "记住:", "请记住", "记住"] {
        if let Some(rest) = t.strip_prefix(p) {
            let r = rest.trim();
            if !r.is_empty() {
                return Some(r.to_string());
            }
        }
    }
    for p in [
        "i prefer ",
        "i always ",
        "i never ",
        "i like ",
        "i use ",
        "call me ",
        "always ",
        "never ",
        "my name is ",
    ] {
        if lower.starts_with(p) {
            return Some(t.to_string());
        }
    }
    for p in ["我习惯", "我喜欢", "我常用", "我总是", "我从不", "叫我", "我的名字是"] {
        if t.starts_with(p) {
            return Some(t.to_string());
        }
    }
    None
}

fn looks_secret(word: &str) -> bool {
    let core = word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '/' | '+' | '='));
    if core.len() < 20 {
        return false;
    }
    if !core
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '='))
    {
        return false;
    }
    core.chars().any(|c| c.is_ascii_digit()) && core.chars().any(|c| c.is_ascii_alphabetic())
}

pub fn clean(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if [
        "password",
        "passcode",
        "api key",
        "secret",
        "token",
        "cvv",
        "ssn",
        "credit card",
        "otp",
        "密码",
        "验证码",
        "密钥",
        "私钥",
        "口令",
        "银行卡",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return None;
    }
    let words: Vec<&str> = text.split_whitespace().filter(|w| !looks_secret(w)).collect();
    let joined = words.join(" ");
    if joined.is_empty() {
        return None;
    }
    Some(joined.chars().take(MAX_ENTRY_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_preferences_and_filters_secrets() {
        let dir = std::env::temp_dir().join(format!("freefall-mem-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut store = MemoryStore::open(dir.clone());
        store.record("Remember that I use Chrome", 100);
        store.record("记住：我喜欢深色模式", 101);
        store.record("Enter my password supersecret", 102);
        store.record("请帮我输入验证码 884422", 103);
        store.record("Check email with sk_live_1234567890abcdefghij", 104);
        assert_eq!(store.contents.preferences.len(), 2);
        assert_eq!(store.contents.preferences[0].text, "我喜欢深色模式");
        assert_eq!(store.contents.preferences[1].text, "I use Chrome");
        assert_eq!(store.contents.tasks.len(), 3);
        assert!(!store.context().contains("sk_live_"));
        assert!(!store.context().contains("password"));
        assert!(!store.context().contains("验证码"));
        store.clear();
        assert!(store.contents.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}

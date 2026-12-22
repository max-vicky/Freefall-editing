//! Safe target validation for `open "..."` on Windows, mirror of
//! `app/Sources/FreefallCore/OpenTarget.swift`.
//!
//! Refuses dangerous URI schemes (`file:`, `javascript:`, `cmd:`, `ms-msdt:`,
//! etc.), allows only validated `http:`, `https:`, `mailto:`, existing plain
//! folders, and safe app names (mapped to installed `.lnk` / `.exe`).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    Link(String),
    Folder(PathBuf),
    App(String),
}

/// Validate a URL if `name` starts with a scheme (`scheme:...`).
/// Returns `Ok(None)` if it is not a URI, `Ok(Some(url))` for safe http/https/mailto,
/// or `Err("open_scheme_refused" | "open_invalid_url")`.
pub fn validate_link(name: &str) -> Result<Option<String>, &'static str> {
    let text = name.trim();
    // Do not mistake a Windows drive letter (`C:\...` or `C:/...`) for a URI scheme.
    if text.len() >= 2
        && text.as_bytes()[0].is_ascii_alphabetic()
        && text.as_bytes()[1] == b':'
        && (text.len() == 2 || matches!(text.as_bytes()[2], b'\\' | b'/'))
    {
        return Ok(None);
    }
    let Some((scheme_raw, rest)) = text.split_once(':') else {
        return Ok(None);
    };
    if scheme_raw.is_empty()
        || !scheme_raw.as_bytes()[0].is_ascii_alphabetic()
        || !scheme_raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    {
        return Ok(None);
    }
    let scheme = scheme_raw.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
        return Err("open_scheme_refused");
    }
    if text.len() > 200 || text.contains('\\') || text.chars().any(char::is_control) || text.contains(' ') {
        return Err("open_invalid_url");
    }
    if scheme == "mailto" {
        let addr = rest.split('?').next().unwrap_or("");
        if addr.contains('#') || !addr.contains('@') || addr.starts_with('@') || addr.ends_with('@') {
            return Err("open_invalid_url");
        }
        return Ok(Some(text.to_string()));
    }
    let Some(after) = rest.strip_prefix("//") else {
        return Err("open_invalid_url");
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return Err("open_invalid_url");
    }
    Ok(Some(text.to_string()))
}

/// Start menu shortcuts that remove or repair an app ("Uninstall Zoom",
/// "Zoom 卸载"), never what `open "Zoom"` means. Only an `open` that names
/// one of these words itself may reach such a shortcut.
const UNINSTALL_WORDS: [&str; 9] = [
    "uninstall",
    "uninstaller",
    "deinstall",
    "désinstaller",
    "desinstalar",
    "disinstalla",
    "卸载",
    "解除安裝",
    "アンインストール",
];

/// May `open "{needle}"` launch the Start menu shortcut named `stem`?
/// (Both compared in lower case.) An uninstaller only when asked for by name.
pub fn shortcut_allowed(stem: &str, needle: &str) -> bool {
    let (stem, needle) = (stem.to_lowercase(), needle.to_lowercase());
    !UNINSTALL_WORDS.iter().any(|w| stem.contains(w) && !needle.contains(w))
}

/// Spoken Windows folder names under `%USERPROFILE%`.
pub fn known_folder(name: &str, home: &Path) -> Option<PathBuf> {
    let sub = match name.trim().to_ascii_lowercase().as_str() {
        "home" | "home folder" => "",
        "desktop" => "Desktop",
        "documents" => "Documents",
        "downloads" => "Downloads",
        "pictures" | "photos" => "Pictures",
        "music" => "Music",
        "videos" | "movies" => "Videos",
        _ => return None,
    };
    Some(if sub.is_empty() {
        home.to_path_buf()
    } else {
        home.join(sub)
    })
}

/// Well-known built-in Windows apps (name -> safe executable).
pub fn builtin_windows_app(name: &str) -> Option<&'static str> {
    let clean = name.trim().to_ascii_lowercase();
    let base = clean.strip_suffix(".exe").unwrap_or(&clean);
    Some(match base {
        "notepad" => "notepad.exe",
        "calculator" | "calc" => "calc.exe",
        "paint" | "mspaint" => "mspaint.exe",
        "explorer" | "file explorer" | "files" => "explorer.exe",
        "terminal" | "windows terminal" | "wt" => "wt.exe",
        "settings" | "system settings" => "ms-settings:",
        "edge" | "microsoft edge" | "msedge" => "msedge.exe",
        "chrome" | "google chrome" => "chrome.exe",
        "firefox" | "mozilla firefox" => "firefox.exe",
        "word" | "winword" => "winword.exe",
        "excel" => "excel.exe",
        "powerpoint" | "powerpnt" => "powerpnt.exe",
        "outlook" => "outlook.exe",
        "code" | "vscode" | "visual studio code" => "code.cmd",
        _ => return None,
    })
}

/// Resolve `name` into a safe `OpenTarget` using an injected `is_dir` check.
pub fn resolve(name: &str, home: &Path, is_dir: &dyn Fn(&Path) -> bool) -> Result<OpenTarget, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
        return Err("bad_command: invalid open target".into());
    }
    if let Some(url) = validate_link(trimmed).map_err(str::to_string)? {
        return Ok(OpenTarget::Link(url));
    }
    if let Some(dir) = known_folder(trimmed, home)
        && is_dir(&dir)
    {
        return Ok(OpenTarget::Folder(dir));
    }
    let as_path = if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        let rel = Path::new(rest);
        if rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir))
        {
            return Err("bad_command: invalid folder path".into());
        }
        home.join(rel)
    } else if trimmed == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    };
    if (as_path.is_absolute() || trimmed.starts_with('~')) && is_dir(&as_path) {
        return Ok(OpenTarget::Folder(as_path));
    }
    if trimmed.contains(['/', '\\', ':', ';', '&', '|', '`', '$', '%', '^', '>', '<', '"', '\''])
        || trimmed.contains("..")
    {
        return Err("bad_command: open target is not an existing folder or app name".into());
    }
    Ok(OpenTarget::App(trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls_and_refuses_bad_schemes() {
        assert_eq!(
            validate_link("https://example.com/docs").unwrap(),
            Some("https://example.com/docs".into())
        );
        assert_eq!(
            validate_link("mailto:jev@example.com?subject=Hi").unwrap(),
            Some("mailto:jev@example.com?subject=Hi".into())
        );
        assert_eq!(validate_link("file:///C:/Windows/win.ini"), Err("open_scheme_refused"));
        assert_eq!(validate_link("javascript:alert(1)"), Err("open_scheme_refused"));
        assert_eq!(validate_link("ms-msdt:/id"), Err("open_scheme_refused"));
        assert_eq!(validate_link("https://user:pass@example.com"), Err("open_invalid_url"));
        assert_eq!(validate_link(r"C:\ProgramData\Freefall\Documents").unwrap(), None);
    }

    #[test]
    fn resolves_folders_and_app_names() {
        let home = Path::new("/tmp/home");
        assert_eq!(
            resolve("Downloads", home, &|p| p == Path::new("/tmp/home/Downloads")).unwrap(),
            OpenTarget::Folder(PathBuf::from("/tmp/home/Downloads"))
        );
        assert_eq!(
            resolve("Notepad", home, &|_| false).unwrap(),
            OpenTarget::App("Notepad".into())
        );
        assert!(resolve("cmd.exe /c dir & calc", home, &|_| false).is_err());
        assert!(resolve("~/../Windows", home, &|_| true).is_err());
        assert!(resolve("%COMSPEC%", home, &|_| false).is_err());
        assert!(resolve("foo^bar", home, &|_| false).is_err());
    }

    #[test]
    fn open_never_runs_an_uninstaller_it_was_not_asked_for() {
        assert!(shortcut_allowed("Zoom", "zoom"));
        assert!(shortcut_allowed("Zoom Workplace", "zoom"));
        assert!(!shortcut_allowed("Uninstall Zoom", "zoom"));
        assert!(!shortcut_allowed("Zoom Uninstaller", "zoom"));
        assert!(!shortcut_allowed("卸载 微信", "微信"));
        // Asked for by name: allowed.
        assert!(shortcut_allowed("Uninstall Zoom", "uninstall zoom"));
    }
}

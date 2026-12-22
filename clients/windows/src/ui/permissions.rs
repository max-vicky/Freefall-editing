//! Windows policy decisions, ported from #2669. This only queries
//! existing permissions. Windows Graphics Capture retains its OS indicator.

/// Encode a Windows executable path the way `CapabilityAccessManager` names
/// per-app subkeys under `ConsentStore\<capability>\NonPackaged\`: normalize
/// `\\?\` and `\\?\UNC\` extended prefixes and replace path separators with `#`.
pub fn encode_nonpackaged_exe_key(exe_path: &str) -> Option<String> {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Strip extended-length prefixes before trimming trailing separators so bare
    // `\\?\` and `\\?\UNC\` never fall through as valid keys, and compare bytes
    // so multi-byte UTF-8 paths (e.g. CJK folders) can never panic on slicing.
    let (is_unc, body) = if trimmed
        .as_bytes()
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(br"\\?\UNC\"))
    {
        (true, &trimmed[8..])
    } else if trimmed.eq_ignore_ascii_case(r"\\?\UNC") || trimmed == r"\\?" {
        return None;
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        (false, rest)
    } else if let Some(rest) = trimmed.strip_prefix(r"\\").or_else(|| trimmed.strip_prefix("//")) {
        (true, rest)
    } else {
        (false, trimmed)
    };
    let cleaned = body.trim_matches(['\\', '/']);
    if cleaned.is_empty() {
        return None;
    }
    let encoded = cleaned.replace(['\\', '/'], "#");
    Some(if is_unc { format!("##{encoded}") } else { encoded })
}

/// Group Policy (`HKLM/HKCU\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy`)
/// DWORD value name corresponding to a Windows privacy capability (`2` = Force Deny).
pub fn app_privacy_policy_value_name(capability: &str) -> Option<&'static str> {
    match capability {
        "graphicsCaptureProgrammatic" => Some("LetAppsAccessGraphicsCaptureProgrammatic"),
        "graphicsCaptureWithoutBorder" => Some("LetAppsAccessGraphicsCaptureWithoutBorder"),
        "microphone" => Some("LetAppsAccessMicrophone"),
        _ => None,
    }
}

/// Snapshot of Windows Privacy & Group Policy settings for a capability
/// (e.g. `graphicsCaptureProgrammatic` or `microphone`), evaluated purely in
/// OS-neutral code so every denial path is unit-tested on any OS.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ConsentSnapshot<'a> {
    /// `HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy\<LetAppsAccess*>` (`REG_DWORD`: `2` = Force Deny).
    pub group_policy_hklm: Option<u32>,
    /// `HKCU\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy\<LetAppsAccess*>` (`REG_DWORD`: `2` = Force Deny).
    pub group_policy_hkcu: Option<u32>,
    /// `HKLM\...\ConsentStore\<capability>\Value`.
    pub hklm: Option<&'a str>,
    /// `HKLM\...\ConsentStore\<capability>\NonPackaged\Value`.
    pub hklm_nonpackaged: Option<&'a str>,
    /// `HKLM\...\ConsentStore\<capability>\NonPackaged\<encoded-exe-path>\Value`.
    pub hklm_app: Option<&'a str>,
    /// `HKCU\...\ConsentStore\<capability>\Value`.
    pub hkcu: Option<&'a str>,
    /// `HKCU\...\ConsentStore\<capability>\NonPackaged\Value`.
    pub hkcu_nonpackaged: Option<&'a str>,
    /// `HKCU\...\ConsentStore\<capability>\NonPackaged\<encoded-exe-path>\Value`.
    pub hkcu_app: Option<&'a str>,
}

/// Which Windows Privacy / Group Policy layer explicitly denied a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentDenial {
    GroupPolicy,
    MachineConsent,
    UserConsent,
    AppConsent,
}

impl ConsentDenial {
    pub fn capture_message(self) -> &'static str {
        match self {
            ConsentDenial::GroupPolicy => {
                "capture: Windows screen capture is disabled by Group Policy \
                 (HKLM/HKCU\\SOFTWARE\\Policies\\Microsoft\\Windows\\AppPrivacy\\LetAppsAccessGraphicsCaptureProgrammatic = 2); \
                 contact your administrator or clear the policy before running Freefall"
            }
            ConsentDenial::MachineConsent => {
                "capture: Windows screen capture permission is turned off for this PC \
                 (HKLM CapabilityAccessManager ConsentStore graphicsCaptureProgrammatic is Deny); \
                 enable it in Settings > Privacy & security (ms-settings:privacy-graphicscaptureprogrammatic) \
                 before running Freefall"
            }
            ConsentDenial::UserConsent => {
                "capture: Windows screen capture permission is turned off in Settings > Privacy & security \
                 (graphicsCaptureProgrammatic is denied; open ms-settings:privacy-graphicscaptureprogrammatic \
                 and allow desktop apps) before running Freefall"
            }
            ConsentDenial::AppConsent => {
                "capture: Windows screen capture permission is turned off for this Freefall executable \
                 (NonPackaged graphicsCaptureProgrammatic is Deny); enable it in Settings > Privacy & security \
                 (ms-settings:privacy-graphicscaptureprogrammatic) before running Freefall"
            }
        }
    }
}

/// Evaluate a [`ConsentSnapshot`] fail-closed across Group Policy (`HKLM` and
/// `HKCU`), machine-wide, user-wide, and per-app NonPackaged ConsentStore values.
pub fn evaluate_consent(snapshot: ConsentSnapshot<'_>) -> Result<(), ConsentDenial> {
    let denied = |v: Option<&str>| v.is_some_and(|s| s.trim().eq_ignore_ascii_case("Deny"));
    if snapshot.group_policy_hklm == Some(2) || snapshot.group_policy_hkcu == Some(2) {
        return Err(ConsentDenial::GroupPolicy);
    }
    if denied(snapshot.hklm) || denied(snapshot.hklm_nonpackaged) {
        return Err(ConsentDenial::MachineConsent);
    }
    if denied(snapshot.hkcu) || denied(snapshot.hkcu_nonpackaged) {
        return Err(ConsentDenial::UserConsent);
    }
    if denied(snapshot.hklm_app) || denied(snapshot.hkcu_app) {
        return Err(ConsentDenial::AppConsent);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encode_nonpackaged_exe_key_matches_windows_consent_store_format() {
        assert_eq!(
            encode_nonpackaged_exe_key(r"C:\Program Files\Freefall\bin\freefall-windows.exe").as_deref(),
            Some("C:#Program Files#Freefall#bin#freefall-windows.exe")
        );
        assert_eq!(
            encode_nonpackaged_exe_key(r"\\?\C:\Users\alice\freefall.exe").as_deref(),
            Some("C:#Users#alice#freefall.exe")
        );
        assert_eq!(
            encode_nonpackaged_exe_key(r"\\?\C:\Users\中文用户\freefall.exe").as_deref(),
            Some("C:#Users#中文用户#freefall.exe")
        );
        // Non-ASCII prefix shorter than 8 characters must never panic on UTF-8 boundaries.
        assert_eq!(
            encode_nonpackaged_exe_key(r"中文目录\freefall.exe").as_deref(),
            Some("中文目录#freefall.exe")
        );
        // Extended and standard UNC paths normalize identically (case-insensitive `UNC`).
        assert_eq!(
            encode_nonpackaged_exe_key(r"\\?\UNC\server\share\freefall.exe").as_deref(),
            Some("##server#share#freefall.exe")
        );
        assert_eq!(
            encode_nonpackaged_exe_key(r"\\?\unc\server\share\freefall.exe").as_deref(),
            Some("##server#share#freefall.exe")
        );
        assert_eq!(
            encode_nonpackaged_exe_key(r"\\server\share\freefall.exe").as_deref(),
            Some("##server#share#freefall.exe")
        );
        for empty in ["", "   ", r"\\?\", r"\\?", r"\\?\UNC\", r"\\?\UNC", r"\\", "//"] {
            assert_eq!(encode_nonpackaged_exe_key(empty), None, "input: {empty:?}");
        }
    }

    #[test]
    fn evaluate_consent_blocks_group_policy_machine_user_and_per_app_denials() {
        let allow = ConsentSnapshot {
            group_policy_hklm: Some(0),
            group_policy_hkcu: Some(0),
            hklm: Some("Allow"),
            hklm_nonpackaged: Some("Allow"),
            hklm_app: Some("Allow"),
            hkcu: Some("Allow"),
            hkcu_nonpackaged: Some("Allow"),
            hkcu_app: Some("Allow"),
        };
        assert_eq!(evaluate_consent(allow), Ok(()));
        assert_eq!(evaluate_consent(ConsentSnapshot::default()), Ok(()));

        // AppPrivacy Force Deny (=2) in HKLM or HKCU overrides everything and blocks fallback modes too.
        let gp_hklm = ConsentSnapshot {
            group_policy_hklm: Some(2),
            ..allow
        };
        assert_eq!(evaluate_consent(gp_hklm), Err(ConsentDenial::GroupPolicy));
        // HKLM = 0 ("User is in control") must NOT mask HKCU = 2 (Force Deny).
        let gp_hkcu = ConsentSnapshot {
            group_policy_hklm: Some(0),
            group_policy_hkcu: Some(2),
            ..allow
        };
        assert_eq!(evaluate_consent(gp_hkcu), Err(ConsentDenial::GroupPolicy));
        assert!(
            evaluate_consent(gp_hklm)
                .unwrap_err()
                .capture_message()
                .contains("LetAppsAccessGraphicsCaptureProgrammatic = 2")
        );
        // HKLM NonPackaged Deny blocks capture even when HKCU says Allow.
        assert_eq!(
            evaluate_consent(ConsentSnapshot {
                hklm_nonpackaged: Some("Deny"),
                ..allow
            }),
            Err(ConsentDenial::MachineConsent)
        );

        // Per-app NonPackaged\<exe> Deny (either HKLM or HKCU) fails closed even when global NonPackaged says Allow.
        assert_eq!(
            evaluate_consent(ConsentSnapshot {
                hklm_app: Some(" Deny "),
                ..allow
            }),
            Err(ConsentDenial::AppConsent)
        );
        let per_app = ConsentSnapshot {
            hkcu_app: Some("deny"),
            ..allow
        };
        assert_eq!(evaluate_consent(per_app), Err(ConsentDenial::AppConsent));
        let e = evaluate_consent(per_app).unwrap_err().capture_message();
        assert!(e.contains("NonPackaged") && e.contains("ms-settings:"), "{e}");
    }
}

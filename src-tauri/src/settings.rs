use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
    Grok,
    Openrouter,
    Antigravity,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Providers {
    pub codex: bool,
    pub claude: bool,
    pub grok: bool,
    pub openrouter: bool,
    #[serde(default)]
    pub antigravity: bool,
}

impl Providers {
    pub fn enabled(&self, provider: Provider) -> bool {
        match provider {
            Provider::Codex => self.codex,
            Provider::Claude => self.claude,
            Provider::Grok => self.grok,
            Provider::Openrouter => self.openrouter,
            Provider::Antigravity => self.antigravity,
        }
    }

    pub fn any(&self) -> bool {
        self.codex || self.claude || self.grok || self.openrouter || self.antigravity
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompactWindow {
    CodexFiveHour,
    CodexWeekly,
    ClaudeFiveHour,
    ClaudeWeekly,
    GrokAllowance,
    AntigravityGeminiFiveHour,
    AntigravityGeminiWeekly,
    AntigravityThirdPartyFiveHour,
    AntigravityThirdPartyWeekly,
}

impl CompactWindow {
    pub fn provider(self) -> Provider {
        match self {
            Self::CodexFiveHour | Self::CodexWeekly => Provider::Codex,
            Self::ClaudeFiveHour | Self::ClaudeWeekly => Provider::Claude,
            Self::GrokAllowance => Provider::Grok,
            Self::AntigravityGeminiFiveHour
            | Self::AntigravityGeminiWeekly
            | Self::AntigravityThirdPartyFiveHour
            | Self::AntigravityThirdPartyWeekly => Provider::Antigravity,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub providers: Providers,
    /// None discovers available windows; Some preserves the user's chosen windows.
    pub compact_windows: Option<Vec<CompactWindow>>,
    /// Reads accounting fields from Codex, Claude Code, and Antigravity session logs.
    #[serde(default)]
    pub local_logs: bool,
    #[serde(default = "warning_default")]
    pub warning_remaining_percent: f64,
    #[serde(default = "critical_default")]
    pub critical_remaining_percent: f64,
    #[serde(default = "underuse_default")]
    pub underuse_threshold_percent: f64,
    #[serde(default = "hints_default")]
    pub show_underuse_hints: bool,
}

fn warning_default() -> f64 {
    20.
}
fn critical_default() -> f64 {
    5.
}
fn underuse_default() -> f64 {
    35.
}
fn hints_default() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            providers: Providers::default(),
            compact_windows: None,
            local_logs: false,
            warning_remaining_percent: warning_default(),
            critical_remaining_percent: critical_default(),
            underuse_threshold_percent: underuse_default(),
            show_underuse_hints: hints_default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if !(1.0..=90.0).contains(&self.warning_remaining_percent) {
            return Err("Warning must be between 1% and 90% remaining.".into());
        }
        if !(0.5..=self.warning_remaining_percent).contains(&self.critical_remaining_percent) {
            return Err("Critical must be at least 0.5% and at most the warning threshold.".into());
        }
        if !(5.0..=95.0).contains(&self.underuse_threshold_percent) {
            return Err("Projected unused allowance must be between 5% and 95%.".into());
        }
        if let Some(windows) = &self.compact_windows {
            if windows.len() > 4 {
                return Err("Choose at most four compact allowance windows.".into());
            }
            if windows
                .iter()
                .enumerate()
                .any(|(index, window)| windows[..index].contains(window))
            {
                return Err("Each compact allowance window can appear only once.".into());
            }
        }
        Ok(())
    }

    pub fn migrated(providers: Providers) -> Self {
        Self {
            providers,
            compact_windows: Some(vec![
                CompactWindow::CodexWeekly,
                CompactWindow::ClaudeWeekly,
                CompactWindow::ClaudeFiveHour,
                CompactWindow::GrokAllowance,
            ]),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn older_preferences_preserve_compact_choices_and_keep_local_logs_off() {
        let providers = Providers {
            codex: true,
            ..Default::default()
        };
        for (stored, expected) in [
            (None, None),
            (Some(json!([])), Some(vec![])),
            (
                Some(json!(["codexWeekly"])),
                Some(vec![CompactWindow::CodexWeekly]),
            ),
        ] {
            let mut saved = json!({"providers": {
                "codex": true, "claude": false, "grok": false, "openrouter": false
            }});
            if let Some(windows) = stored {
                saved["compactWindows"] = windows;
            }
            let settings: Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(settings.providers, providers);
            assert_eq!(settings.compact_windows, expected);
            assert!(!settings.local_logs);
            let encoded = serde_json::to_value(settings).unwrap();
            assert_eq!(encoded["warningRemainingPercent"], 20.);
            assert_eq!(encoded["criticalRemainingPercent"], 5.);
            assert_eq!(encoded["underuseThresholdPercent"], 35.);
            assert_eq!(encoded["showUnderuseHints"], true);
        }
    }

    #[test]
    fn alert_thresholds_must_be_finite_and_critical_cannot_exceed_warning() {
        for (warning, critical, unused, valid) in [
            (1., 0.5, 5., true),
            (90., 90., 95., true),
            (20.5, 3.75, 35., true),
            (0., 0.5, 35., false),
            (90.1, 5., 35., false),
            (20., 0.49, 35., false),
            (20., 20.1, 35., false),
            (20., 5., 4.9, false),
            (20., 5., 95.1, false),
            (f64::NAN, 5., 35., false),
            (20., f64::INFINITY, 35., false),
            (20., 5., f64::NAN, false),
        ] {
            let settings = Settings {
                warning_remaining_percent: warning,
                critical_remaining_percent: critical,
                underuse_threshold_percent: unused,
                ..Settings::default()
            };
            assert_eq!(settings.validate().is_ok(), valid);
        }
    }
}

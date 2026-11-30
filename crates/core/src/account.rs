//! Accounts, server configuration, presets, and per-account sync settings.

use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Which kind of mailbox an account is.  Decides the preset and (in the
/// shell's provider factory) which [`crate::provider::MailProvider`] serves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Outlook.com / Microsoft 365, served by Microsoft Graph (the IMAP/SMTP
    /// endpoints in its config are unused).
    Outlook,
    Gmail,
    Zoho,
    /// Any other IMAP/SMTP server, configured manually.
    Imap,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outlook => "outlook",
            Self::Gmail   => "gmail",
            Self::Zoho    => "zoho",
            Self::Imap    => "imap",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "gmail" => Self::Gmail,
            "zoho"  => Self::Zoho,
            "imap"  => Self::Imap,
            _       => Self::Outlook,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    /// Implicit TLS (IMAP 993, SMTP 465).
    Tls,
    /// Plain connection upgraded with STARTTLS (IMAP 143, SMTP 587).
    StartTls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Endpoint {
    pub host:     String,
    pub port:     u16,
    pub security: Security,
}

/// How the account authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    /// Microsoft OAuth 2.0 (browser sign-in).
    Microsoft,
    /// Username + password (or app password), stored in the system keyring.
    Password,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ServerConfig {
    pub imap: Endpoint,
    pub smtp: Endpoint,
    /// Login name; usually the email address.
    pub username: String,
    pub auth: AuthKind,
    /// Where the account's calendars are (CalDAV; one or more URLs, a
    /// server or single calendars).  `None`: found automatically.
    #[serde(default)]
    pub calendar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Account {
    pub id:           String,
    pub email:        String,
    pub display_name: String,
    pub provider:     ProviderKind,
    pub config:       ServerConfig,
    /// A name for the account, shown instead of the address.
    pub label:        Option<String>,
    /// Its mail is synced and shown.
    pub use_mail:     bool,
    /// Its calendars are synced and shown.
    pub use_calendar: bool,
}

/// What an account is used for, and its name (Settings → the account).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AccountOptions {
    pub label:        Option<String>,
    pub use_mail:     bool,
    pub use_calendar: bool,
}

impl Default for AccountOptions {
    fn default() -> Self {
        Self { label: None, use_mail: true, use_calendar: true }
    }
}

/// Starting point for the add-account dialog.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AccountPreset {
    pub provider: ProviderKind,
    pub label:    String,
    /// Default server settings; `username` is filled from the email address.
    pub config:   ServerConfig,
    /// Shown under the password field (e.g. how to create an app password).
    pub help:     Option<String>,
    /// Where to create an app password, linked under the field.
    pub help_url: Option<String>,
}

fn endpoint(host: &str, port: u16, security: Security) -> Endpoint {
    Endpoint { host: host.into(), port, security }
}

/// Default server settings for a provider (`username` left empty).
pub fn preset_config(kind: ProviderKind) -> ServerConfig {
    let (imap, smtp, auth) = match kind {
        ProviderKind::Outlook => (
            endpoint("outlook.office365.com", 993, Security::Tls),
            endpoint("smtp.office365.com", 587, Security::StartTls),
            AuthKind::Microsoft,
        ),
        ProviderKind::Gmail => (
            endpoint("imap.gmail.com", 993, Security::Tls),
            endpoint("smtp.gmail.com", 465, Security::Tls),
            AuthKind::Password,
        ),
        ProviderKind::Zoho => (
            endpoint("imap.zoho.com", 993, Security::Tls),
            endpoint("smtp.zoho.com", 465, Security::Tls),
            AuthKind::Password,
        ),
        ProviderKind::Imap => (
            endpoint("", 993, Security::Tls),
            endpoint("", 465, Security::Tls),
            AuthKind::Password,
        ),
    };
    ServerConfig { imap, smtp, username: String::new(), auth, calendar_url: None }
}

pub fn presets() -> Vec<AccountPreset> {
    let preset = |provider, label: &str, help: Option<&str>, help_url: Option<&str>| AccountPreset {
        provider,
        label: label.into(),
        config: preset_config(provider),
        help: help.map(Into::into),
        help_url: help_url.map(Into::into),
    };
    vec![
        preset(ProviderKind::Outlook, "Outlook / Microsoft 365", None, None),
        preset(
            ProviderKind::Gmail,
            "Gmail",
            Some("Use an app password (needs 2-Step Verification on your Google account)."),
            Some("https://myaccount.google.com/apppasswords"),
        ),
        preset(
            ProviderKind::Zoho,
            "Zoho Mail",
            Some(
                "Use an app-specific password if two-factor authentication is on. \
                 Organisation accounts use imappro/smtppro hosts, and other regions use \
                 zoho.eu, zoho.in, etc. (change these under Advanced).",
            ),
            Some("https://accounts.zoho.com/home#security/app_password"),
        ),
        preset(ProviderKind::Imap, "Other (IMAP)", None, None),
    ]
}

// ── Sync settings ────────────────────────────────────────────────────────────

/// How far back to keep mail locally.  Older mail is not downloaded and is
/// pruned from the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum SyncLookback {
    #[serde(rename = "1_month")]  OneMonth,
    #[serde(rename = "3_months")] ThreeMonths,
    #[serde(rename = "6_months")] SixMonths,
    #[serde(rename = "1_year")]   OneYear,
    #[serde(rename = "all")]      All,
}

impl SyncLookback {
    pub fn parse(s: &str) -> Self {
        match s {
            "1_month"  => Self::OneMonth,
            "6_months" => Self::SixMonths,
            "1_year"   => Self::OneYear,
            "all"      => Self::All,
            _          => Self::ThreeMonths,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OneMonth    => "1_month",
            Self::ThreeMonths => "3_months",
            Self::SixMonths   => "6_months",
            Self::OneYear     => "1_year",
            Self::All         => "all",
        }
    }

    /// First day of the window (UTC), or `None` for "all mail".
    pub fn since(self) -> Option<NaiveDate> {
        let days = match self {
            Self::OneMonth    => 30,
            Self::ThreeMonths => 90,
            Self::SixMonths   => 180,
            Self::OneYear     => 365,
            Self::All         => return None,
        };
        Some((Utc::now() - Duration::days(days)).date_naive())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum SyncMode {
    #[serde(rename = "instant")] Instant,
    #[serde(rename = "10_min")]  TenMin,
    #[serde(rename = "30_min")]  ThirtyMin,
    #[serde(rename = "1_hour")]  OneHour,
    #[serde(rename = "1_day")]   OneDay,
    /// No background sync; folders sync when opened (e.g. a send-only account).
    #[serde(rename = "manual")]  Manual,
}

impl SyncMode {
    pub fn parse(s: &str) -> Self {
        match s {
            "instant" => Self::Instant,
            "10_min"  => Self::TenMin,
            "1_hour"  => Self::OneHour,
            "1_day"   => Self::OneDay,
            "manual"  => Self::Manual,
            _         => Self::ThirtyMin,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Instant   => "instant",
            Self::TenMin    => "10_min",
            Self::ThirtyMin => "30_min",
            Self::OneHour   => "1_hour",
            Self::OneDay    => "1_day",
            Self::Manual    => "manual",
        }
    }

    /// Polling interval ("instant" polls every 30 s until push / IDLE
    /// lands); `None` for manual sync.
    pub fn poll_interval(self) -> Option<std::time::Duration> {
        let secs = match self {
            Self::Instant   => 30,
            Self::TenMin    => 600,
            Self::ThirtyMin => 1800,
            Self::OneHour   => 3600,
            Self::OneDay    => 86400,
            Self::Manual    => return None,
        };
        Some(std::time::Duration::from_secs(secs))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SyncSettings {
    pub account_id:    String,
    pub sync_lookback: SyncLookback,
    pub sync_mode:     SyncMode,
}

impl SyncSettings {
    pub fn defaults(account_id: &str) -> Self {
        Self {
            account_id:    account_id.to_string(),
            sync_lookback: SyncLookback::ThreeMonths,
            sync_mode:     SyncMode::ThirtyMin,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_kind_round_trips() {
        for k in [ProviderKind::Outlook, ProviderKind::Gmail, ProviderKind::Zoho, ProviderKind::Imap] {
            assert_eq!(ProviderKind::parse(k.as_str()), k);
        }
    }

    #[test]
    fn lookback_window() {
        assert!(SyncLookback::All.since().is_none());
        let since = SyncLookback::OneMonth.since().unwrap();
        assert_eq!((Utc::now().date_naive() - since).num_days(), 30);
    }

    #[test]
    fn outlook_preset_uses_microsoft_auth() {
        assert_eq!(preset_config(ProviderKind::Outlook).auth, AuthKind::Microsoft);
        assert_eq!(preset_config(ProviderKind::Gmail).imap.host, "imap.gmail.com");
    }
}

//! Everything the user reads, in each language.
//!
//! A language is a file that fills `Texts`: the code doesn't compile while one of
//! its texts is missing, and the compiler reports those no longer used. Messages
//! that never reach the user stay in the code, in English.

mod en;
mod fr;

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    English,
    French,
}

impl Language {
    /// The user's preferred language among those of NetPick, or else English.
    pub fn of_system() -> Self {
        sys_locale::get_locales().find_map(|tag| Self::from_tag(&tag)).unwrap_or(Self::English)
    }

    /// `tag` looks like `fr` or `fr-CA`.
    fn from_tag(tag: &str) -> Option<Self> {
        match tag.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
            "en" => Some(Self::English),
            "fr" => Some(Self::French),
            _ => None,
        }
    }
}

static CURRENT: RwLock<Language> = RwLock::new(Language::English);

pub fn set(language: Language) {
    *CURRENT.write().unwrap() = language;
}

pub fn current() -> Language {
    *CURRENT.read().unwrap()
}

pub fn texts() -> &'static Texts {
    match current() {
        Language::English => &en::TEXTS,
        Language::French => &fr::TEXTS,
    }
}

pub struct Texts {
    // Numbers
    /// From the byte up, each one a thousand times the previous one.
    pub byte_units: [&'static str; 5],
    pub decimal_mark: &'static str,

    // Pages and menu
    pub overview: &'static str,
    pub apps: &'static str,
    pub interfaces: &'static str,
    pub settings: &'static str,
    pub quit: &'static str,

    // State of the rules
    pub rules_active: &'static str,
    pub rules_inactive: &'static str,
    pub system_picks: &'static str,
    pub turning_on: &'static str,
    pub approval_needed: &'static str,
    pub failed: &'static str,
    pub turn_on: &'static str,
    pub turn_off: &'static str,

    // Interfaces
    pub any_vpn: &'static str,
    pub usb_tethering: &'static str,
    pub cellular: &'static str,
    pub other_kind: &'static str,
    pub system_default: &'static str,
    pub unavailable: &'static str,
    pub received: &'static str,
    pub sent: &'static str,
    pub no_connected_apps: &'static str,
    pub used_by: fn(&str) -> String,

    // Charts
    pub now: &'static str,
    pub seconds_ago: fn(u32) -> String,

    // Overview
    pub total_received: &'static str,
    pub total_sent: &'static str,
    pub active_interfaces: &'static str,
    pub connected_apps: &'static str,
    pub speed_by_interface: &'static str,
    pub who_uses_what: &'static str,
    pub no_connections: &'static str,
    pub speed_needs_rules: &'static str,

    // List of apps
    pub search: &'static str,
    pub add: &'static str,
    pub choose: &'static str,
    pub select_an_app: &'static str,
    pub connected: &'static str,
    pub network_blocked: &'static str,
    /// Interfaces of a rule that has its kill switch on.
    pub with_kill_switch: fn(&str) -> String,
    pub unknown_process: &'static str,

    // Rule of an app
    pub network: &'static str,
    pub choose_interfaces: &'static str,
    pub default: &'static str,
    pub block: &'static str,
    pub sharing: &'static str,
    pub by_server: &'static str,
    pub by_server_help: &'static str,
    pub by_connection: &'static str,
    pub by_connection_help: &'static str,
    pub by_priority: &'static str,
    pub by_priority_help: &'static str,
    pub if_these_unavailable: &'static str,
    pub fallback_interface: &'static str,
    pub none: &'static str,
    pub kill_switch: &'static str,
    pub kill_switch_help: &'static str,
    pub activity: &'static str,
    pub connections: fn(usize) -> String,
    pub blocked_connections: fn(u64) -> String,

    // Settings
    pub default_interface: &'static str,
    pub default_interface_help: &'static str,
    pub chosen_by_system: &'static str,
    pub if_this_unavailable: &'static str,
    pub general_kill_switch: &'static str,
    pub general_kill_switch_help: &'static str,
    pub keep_rules: &'static str,
    pub keep_rules_help: &'static str,
    pub local_network_note: &'static str,
    pub dns_note: &'static str,

    // Errors: some follow another one, after a colon
    pub not_saved: fn(&str) -> String,
    pub no_config_folder: &'static str,
    pub unreadable_config: fn(&str) -> String,
    #[cfg_attr(windows, allow(dead_code))]
    pub password_prompt: &'static str,
    pub permission_denied: &'static str,
    pub engine_silent: &'static str,
    pub engine_already_running: &'static str,
    pub adapter_failed: &'static str,
    pub adapter_lost: &'static str,
    pub routes_failed: &'static str,
    pub stack_stopped: &'static str,
}

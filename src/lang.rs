//! The language of everything outside the web page: tray, installer, message boxes.
//! Logs and the command line help stay English. The page has its own texts in ui.html.

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use crate::config::{self, Config};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    /// The user's choice, else the system's language.
    #[cfg(windows)]
    pub fn current() -> Self {
        Config::load(&config::path())
            .lang
            .unwrap_or_else(Self::system)
    }

    #[cfg(not(windows))]
    pub fn system() -> Self {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find(|v| !v.is_empty());
        if locale.is_some_and(|l| l.starts_with("ru")) {
            Self::Ru
        } else {
            Self::En
        }
    }

    #[cfg(windows)]
    pub fn system() -> Self {
        const LANG_RUSSIAN: u16 = 0x19;
        // SAFETY: plain call. The low 10 bits are the language without the region.
        if unsafe { crate::windows::user_language() } & 0x3FF == LANG_RUSSIAN {
            Self::Ru
        } else {
            Self::En
        }
    }

    pub fn tray_tip(self, enabled: bool) -> &'static str {
        if enabled {
            self.pick("snaptap: snap tap is on", "snaptap: snap tap включён")
        } else {
            self.pick("snaptap: snap tap is off", "snaptap: snap tap выключен")
        }
    }

    pub fn pick<T>(self, en: T, ru: T) -> T {
        match self {
            Self::En => en,
            Self::Ru => ru,
        }
    }
}

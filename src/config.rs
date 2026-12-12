use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use serde::{Deserialize, Serialize};

use crate::keys;
use crate::lang::Lang;

const MAX_PAIRS: usize = 32;
const MAX_LABEL: usize = 80;
const MAX_IGNORE: usize = 32;
const MAX_NAME: usize = 40;

pub fn is_device_id(id: &str) -> bool {
    id.split_once(':').is_some_and(|(v, p)| {
        [v, p]
            .iter()
            .all(|s| s.len() == 4 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pair {
    pub a: String,
    pub b: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Config {
    pub pairs: Vec<Pair>,
    /// Devices not to grab, as "vendor:product" in lowercase hex (e.g. a mouse
    /// whose receiver also exposes a keyboard interface).
    #[serde(default)]
    pub ignore: Vec<String>,
    /// User-given device names by "vendor:product" (the kernel's are often generic).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    /// Snap tap is on; kept so a restart doesn't turn it back on.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub enabled: bool,
    /// Show the tray icon.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub tray: bool,
    /// Open the UI in a window of its own instead of a browser tab.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub app_window: bool,
    /// None: the browser's and the system's language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
}

fn yes() -> bool {
    true
}

pub fn path() -> PathBuf {
    env::var_os("SNAPTAP_CONFIG").map_or_else(default_path, PathBuf::from)
}

#[cfg(not(windows))]
fn default_path() -> PathBuf {
    PathBuf::from("/etc/snaptap/config.json")
}

#[cfg(windows)]
fn default_path() -> PathBuf {
    let base =
        env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    base.join("snaptap").join("config.json")
}

impl Default for Config {
    fn default() -> Self {
        let pair = |a: &str, b: &str, label: &str| Pair {
            a: a.into(),
            b: b.into(),
            label: Some(label.into()),
        };
        Self {
            pairs: vec![
                pair("KEY_A", "KEY_D", "Strafe"),
                pair("KEY_W", "KEY_S", "Move"),
                pair("KEY_LEFT", "KEY_RIGHT", "Arrows H"),
                pair("KEY_UP", "KEY_DOWN", "Arrows V"),
            ],
            ignore: Vec::new(),
            names: BTreeMap::new(),
            enabled: true,
            tray: true,
            app_window: true,
            lang: None,
        }
    }
}

impl Config {
    /// Checks the pairs and normalizes labels (trimmed, empty dropped).
    pub fn validated(mut self) -> Result<Self, String> {
        if self.pairs.len() > MAX_PAIRS {
            return Err(format!("at most {MAX_PAIRS} pairs are allowed"));
        }
        if self.ignore.len() > MAX_IGNORE {
            return Err(format!("at most {MAX_IGNORE} ignored devices are allowed"));
        }
        if let Some(id) = self.ignore.iter().find(|id| !is_device_id(id)) {
            return Err(format!(
                "invalid device id {id:?}, expected vendor:product like 1d57:fa60"
            ));
        }
        self.ignore.sort();
        self.ignore.dedup();

        if self.names.len() > MAX_IGNORE {
            return Err(format!("at most {MAX_IGNORE} device names are allowed"));
        }
        let mut names = BTreeMap::new();
        for (id, name) in std::mem::take(&mut self.names) {
            if !is_device_id(&id) {
                return Err(format!("invalid device id {id:?} in names"));
            }
            let name = name.trim();
            if name.chars().count() > MAX_NAME {
                return Err(format!(
                    "device name {name:?} is longer than {MAX_NAME} characters"
                ));
            }
            if !name.is_empty() {
                names.insert(id, name.to_owned());
            }
        }
        self.names = names;

        let mut used = HashSet::new();
        for (i, p) in self.pairs.iter_mut().enumerate() {
            let n = i + 1;
            for key in [&p.a, &p.b] {
                if keys::code(key).is_none() {
                    return Err(format!("pair {n}: unknown key {key}"));
                }
            }
            if p.a == p.b {
                return Err(format!("pair {n} uses the same key twice"));
            }
            if !used.insert(p.a.clone()) || !used.insert(p.b.clone()) {
                return Err(format!("pair {n} reuses a key from another pair"));
            }
            p.label = p
                .label
                .take()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty());
            if p.label
                .as_ref()
                .is_some_and(|l| l.chars().count() > MAX_LABEL)
            {
                return Err(format!(
                    "pair {n}: label is longer than {MAX_LABEL} characters"
                ));
            }
        }
        Ok(self)
    }

    /// Missing or broken config falls back to defaults so the daemon always starts.
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("Cannot read {}: {e} - using defaults", path.display());
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text)
            .map_err(|e| e.to_string())
            .and_then(Self::validated)
        {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Invalid config {}: {e} - using defaults", path.display());
                Self::default()
            }
        }
    }

    /// Writes atomically so a crash never leaves a half-written config.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)? + "\n";
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        Config {
            pairs: pairs
                .iter()
                .map(|&(a, b)| Pair {
                    a: a.into(),
                    b: b.into(),
                    label: None,
                })
                .collect(),
            ignore: Vec::new(),
            names: BTreeMap::new(),
            enabled: true,
            tray: true,
            app_window: true,
            lang: None,
        }
    }

    #[test]
    fn validates_device_names() {
        let mut c = cfg(&[]);
        c.names.insert("09da:1b9f".into(), "  Bloody B120 ".into());
        c.names.insert("1d57:fa60".into(), "   ".into());
        let c = c.validated().unwrap();
        assert_eq!(c.names.len(), 1);
        assert_eq!(c.names["09da:1b9f"], "Bloody B120");

        let mut bad = cfg(&[]);
        bad.names.insert("nope".into(), "x".into());
        assert!(bad.validated().is_err());
        let mut long = cfg(&[]);
        long.names
            .insert("09da:1b9f".into(), "x".repeat(MAX_NAME + 1));
        assert!(long.validated().is_err());
    }

    #[test]
    fn validates_ignore_ids() {
        let mut c = cfg(&[]);
        c.ignore = vec!["1d57:fa60".into(), "09da:1b9f".into(), "1d57:fa60".into()];
        assert_eq!(c.validated().unwrap().ignore, ["09da:1b9f", "1d57:fa60"]);
        for bad in ["1D57:FA60", "1d57", "1d57:fa6", "xxxx:yyyy", ""] {
            let mut c = cfg(&[]);
            c.ignore = vec![bad.into()];
            assert!(c.validated().is_err(), "{bad}");
        }
    }

    #[test]
    fn old_config_without_ignore_loads() {
        let c: Config = serde_json::from_str(r#"{"pairs":[{"a":"KEY_A","b":"KEY_D"}]}"#).unwrap();
        assert!(c.ignore.is_empty());
        assert!(c.tray);
    }

    #[test]
    fn default_is_valid() {
        assert!(Config::default().validated().is_ok());
    }

    #[test]
    fn empty_is_valid() {
        assert!(cfg(&[]).validated().is_ok());
    }

    #[test]
    fn rejects_bad_pairs() {
        assert!(cfg(&[("KEY_A", "KEY_NOPE")]).validated().is_err());
        assert!(cfg(&[("KEY_A", "KEY_A")]).validated().is_err());
        assert!(
            cfg(&[("KEY_A", "KEY_D"), ("KEY_D", "KEY_W")])
                .validated()
                .is_err()
        );
        let many: Vec<_> = keys::KEYS
            .chunks(2)
            .take(MAX_PAIRS + 1)
            .map(|c| (c[0].0, c[1].0))
            .collect();
        assert!(cfg(&many).validated().is_err());
    }

    #[test]
    fn normalizes_labels() {
        let mut c = cfg(&[("KEY_A", "KEY_D"), ("KEY_W", "KEY_S")]);
        c.pairs[0].label = Some("  Strafe ".into());
        c.pairs[1].label = Some("   ".into());
        let c = c.validated().unwrap();
        assert_eq!(c.pairs[0].label.as_deref(), Some("Strafe"));
        assert_eq!(c.pairs[1].label, None);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = env::temp_dir().join(format!("snaptap-cfg-{}", std::process::id()));
        let path = dir.join("config.json");
        let c = cfg(&[("KEY_Q", "KEY_E")]);
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path), c);
        fs::write(&path, "{ broken").unwrap();
        assert_eq!(Config::load(&path), Config::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_gives_default() {
        assert_eq!(
            Config::load(Path::new("/nonexistent/snaptap.json")),
            Config::default()
        );
    }
}

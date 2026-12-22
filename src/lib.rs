use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub serial: Option<String>,
    pub event: Option<String>,
    pub rotate: Option<String>,
    pub display: Display,
    pub wifi_ssid: Option<String>,
    pub measure: bool,
    pub haptic: bool,
    pub wireless_debugging: bool,
    /// Inclusive Android coordinates before rotation: left, top, right, bottom.
    pub crop: Option<[i32; 4]>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Display {
    #[default]
    Normal,
    BlackPanel,
    ScreenOff,
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .map(|p| p.join("slatepad/config.toml"))
    }

    pub fn load(path: Option<&Path>) -> Result<Self> {
        let default_path = Self::path();
        let Some(file) = path.or(default_path.as_deref()) else {
            return Ok(Self::default());
        };
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if path.is_none() && error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error).with_context(|| format!("Read {}", file.display())),
        };
        toml::from_str(&text).with_context(|| format!("Parse {}", file.display()))
    }
}

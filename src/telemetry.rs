use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Move,
    Click,
    Focus,
    Key,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputEvent {
    pub time_ms: u64,
    #[serde(default = "default_half")]
    pub x: f32,
    #[serde(default = "default_half")]
    pub y: f32,
    pub kind: EventKind,
    #[serde(default)]
    pub zoom: Option<f32>,
    #[serde(default)]
    pub key: Option<String>,
}

fn default_half() -> f32 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub window_title: String,
}

impl Default for SessionMeta {
    fn default() -> Self {
        Self {
            fps: 12,
            width: 960,
            height: 540,
            window_title: "session".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionData {
    #[serde(default)]
    pub meta: SessionMeta,
    #[serde(default)]
    pub events: Vec<InputEvent>,
}

impl SessionData {
    pub fn load_or_default(session_dir: &Path) -> Result<Self> {
        let path = session_dir.join("events.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let data: SessionData = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse {}", path.display()))?;
        Ok(data)
    }

    #[cfg(windows)]
    pub fn save(&self, session_dir: &Path) -> Result<()> {
        let path = session_dir.join("events.json");
        fs::write(&path, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("failed to write {}", path.display()))?;
        Ok(())
    }
}

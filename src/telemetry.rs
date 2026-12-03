use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Maximum accepted `events.json` file size (16 MB) to guard against malformed/huge files.
pub const MAX_EVENTS_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum character length for a keystroke overlay label.
pub const MAX_KEY_LABEL_CHARS: usize = 64;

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
    /// Per-frame capture timestamps in milliseconds from recording start.
    /// When present, keeps video playback and telemetry strictly synchronized even if
    /// frame capture intervals jitter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame_times_ms: Vec<u64>,
    #[serde(default)]
    pub events: Vec<InputEvent>,
}

/// Sanitize a keystroke label: strip control chars, trim, and cap at `MAX_KEY_LABEL_CHARS`.
pub fn sanitize_key_label(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_KEY_LABEL_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl SessionData {
    pub fn load_or_default(session_dir: &Path) -> Result<Self> {
        let path = session_dir.join("events.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let meta =
            fs::metadata(&path).with_context(|| format!("failed to stat {}", path.display()))?;
        if meta.len() > MAX_EVENTS_JSON_BYTES {
            bail!(
                "{} exceeds maximum allowed size ({} bytes > {} bytes)",
                path.display(),
                meta.len(),
                MAX_EVENTS_JSON_BYTES
            );
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let mut data: SessionData = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse {}", path.display()))?;
        data.sanitize();
        Ok(data)
    }

    pub fn sanitize(&mut self) {
        for ev in &mut self.events {
            if !ev.x.is_finite() {
                ev.x = 0.5;
            }
            if !ev.y.is_finite() {
                ev.y = 0.5;
            }
            if let Some(z) = ev.zoom {
                if !z.is_finite() || z <= 0.0 {
                    ev.zoom = None;
                }
            }
            if let Some(ref k) = ev.key {
                ev.key = sanitize_key_label(k);
            }
        }
    }

    #[allow(dead_code)]
    pub fn save(&self, session_dir: &Path) -> Result<()> {
        let path = session_dir.join("events.json");
        fs::write(&path, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("failed to write {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_truncates_long_key_labels_and_strips_controls() {
        let long = format!("Ctrl + {}\n\r\x1b", "A".repeat(100));
        let cleaned = sanitize_key_label(&long).unwrap();
        assert_eq!(cleaned.chars().count(), MAX_KEY_LABEL_CHARS);
        assert!(!cleaned.chars().any(|c| c.is_control()));
    }

    #[test]
    fn load_rejects_oversized_events_json() {
        let dir = std::env::temp_dir().join(format!(
            "readmeclip_telemetry_oversize_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("events.json");
        // Create a sparse/sized file slightly above 16 MB
        let f = fs::File::create(&path).unwrap();
        f.set_len(MAX_EVENTS_JSON_BYTES + 1).unwrap();
        drop(f);

        let err = SessionData::load_or_default(&dir).unwrap_err();
        assert!(err.to_string().contains("exceeds maximum allowed size"));
        let _ = fs::remove_dir_all(&dir);
    }
}

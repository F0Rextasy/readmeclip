use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::presets::{PresetName, ThemeName};

#[derive(Debug, Parser)]
#[command(
    name = "readmeclip",
    version,
    about = "Open-source Rust Screen Studio alternative: spring-physics auto-zoom compositor and adaptive <5 MB GitHub README GIF exporter."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List visible desktop windows available for native capture.
    Windows,

    /// Record a live window and cursor/click telemetry into a non-destructive session folder.
    Record {
        /// Case-insensitive window title substring to capture.
        #[arg(long)]
        window: String,

        /// Recording duration in seconds.
        #[arg(long, default_value_t = 5.0)]
        duration: f32,

        /// Capture frame rate (frames per second).
        #[arg(long, default_value_t = 12)]
        fps: u32,

        /// Output session directory (writes frames/*.png and events.json).
        #[arg(long)]
        out: PathBuf,
    },

    /// Render a recorded PNG + events.json session into a studio-framed auto-zoom GIF within byte budget.
    Render {
        /// Path to session directory containing `frames/*.png` and optional `events.json`.
        session: PathBuf,

        /// Output GIF path (e.g. demo.gif).
        #[arg(long, default_value = "demo.gif")]
        out: PathBuf,

        /// Optional PNG still output path (captures the peak auto-zoom studio frame).
        #[arg(long)]
        still_out: Option<PathBuf>,

        /// Maximum spring auto-zoom factor (1.0 disables zoom, 1.65 recommended).
        #[arg(long, default_value_t = 1.65)]
        auto_zoom: f32,

        /// Studio backdrop theme.
        #[arg(long, value_enum, default_value_t = ThemeName::Cinema)]
        theme: ThemeName,

        /// Export size & resolution budget preset.
        #[arg(long, value_enum, default_value_t = PresetName::Github5mb)]
        preset: PresetName,

        /// Outer backdrop padding in pixels around the rounded window frame.
        #[arg(long, default_value_t = 44)]
        padding: u32,

        /// Render bottom-center keystroke overlay pills when key events are present.
        #[arg(long)]
        keys: bool,

        /// Render subtle Cinema Viewfinder corner brackets and live REC timecode/zoom readout.
        #[arg(long)]
        viewfinder: bool,

        /// Render crisp vector cursor and coral click ripples from telemetry.
        #[arg(long)]
        cursor: bool,

        /// Override playback FPS (defaults to session meta FPS).
        #[arg(long)]
        fps: Option<u32>,
    },

    /// Display built-in export size presets and studio backdrop themes.
    Presets,
}

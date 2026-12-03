use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::export::OutputFormat;
use crate::presets::{PresetName, ThemeName};

#[derive(Debug, Parser)]
#[command(
    name = "readmeclip",
    version,
    about = "Open-source Rust Screen Studio alternative: analytical spring-physics auto-zoom compositor, AA SDF cursor/typography, Playwright trace & video import, and <= 5 MB README GIF/MP4/WebM/WebP exporter."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List visible desktop windows available for native capture.
    Windows,

    /// Record a live window, screen region, or fullscreen display into a non-destructive session folder.
    Record {
        /// Case-insensitive window title substring to capture.
        #[arg(long)]
        window: Option<String>,

        /// Screen rectangle to capture in pixels: `x,y,w,h`.
        #[arg(long)]
        region: Option<String>,

        /// Capture the entire primary display.
        #[arg(long)]
        fullscreen: bool,

        /// Recording duration in seconds.
        #[arg(long, default_value_t = 5.0)]
        duration: f32,

        /// Capture frame rate (frames per second).
        #[arg(long, default_value_t = 12)]
        fps: u32,

        /// Output session directory (writes frames/*.png and events.json).
        #[arg(long)]
        out: PathBuf,

        /// Opt-in to recording raw alphanumeric typing (disabled by default for privacy;
        /// shortcuts like Ctrl+K and navigation keys like Enter/Esc/Tab are always recorded).
        #[arg(long)]
        record_typing: bool,
    },

    /// Render a recorded session or imported GIF/video into a studio-framed auto-zoom clip.
    Render {
        /// Path to session directory containing `frames/*.png` and optional `events.json`.
        /// Omit when passing `--from-video`.
        session: Option<PathBuf>,

        /// Import frames directly from a `.gif` (pure Rust, zero ffmpeg) or `.mp4`/`.webm` video (via ffmpeg).
        #[arg(long)]
        from_video: Option<PathBuf>,

        /// Output file path (e.g. demo.gif, demo.mp4, demo.webm, demo.webp).
        #[arg(long, default_value = "demo.gif")]
        out: PathBuf,

        /// Output container/format (`gif` is pure Rust; `mp4`, `webm`, `webp` invoke `ffmpeg`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Gif)]
        format: OutputFormat,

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

        /// Auto-crop the top `<px>` of each captured frame to hide OS window titlebars.
        #[arg(long, default_value_t = 0)]
        hide_titlebar: u32,

        /// Draw a clean minimal 3-dot studio window chrome header bar above the frame.
        #[arg(long)]
        window_chrome: bool,

        /// Opt-in subtle `recorded with readmeclip` badge in the bottom-right corner.
        #[arg(long)]
        watermark: bool,

        /// Render bottom-center keystroke overlay pills when key events are present.
        #[arg(long)]
        keys: bool,

        /// Render subtle Cinema Viewfinder corner brackets and live REC timecode/zoom readout.
        #[arg(long)]
        viewfinder: bool,

        /// Render anti-aliased SDF vector cursor and coral click ripples from telemetry.
        #[arg(long)]
        cursor: bool,

        /// Override playback FPS (defaults to session meta FPS).
        #[arg(long)]
        fps: Option<u32>,

        /// Trim clip to a time range in seconds, e.g. `1.0..4.5`, `..3.0`, or `1.5..`.
        #[arg(long)]
        trim: Option<String>,

        /// Playback speed multiplier (e.g. `1.5` for 1.5x faster, `0.5` for half speed).
        #[arg(long, default_value_t = 1.0)]
        speed: f32,

        /// Allow writing the smallest achieved output with a warning if it exceeds preset budget.
        #[arg(long)]
        allow_over_budget: bool,
    },

    /// One-shot workflow: record a live window/region/fullscreen and immediately render.
    Shoot {
        /// Case-insensitive window title substring to capture.
        #[arg(long)]
        window: Option<String>,

        /// Screen rectangle to capture in pixels: `x,y,w,h`.
        #[arg(long)]
        region: Option<String>,

        /// Capture the entire primary display.
        #[arg(long)]
        fullscreen: bool,

        /// Recording duration in seconds.
        #[arg(long, default_value_t = 5.0)]
        duration: f32,

        /// Capture frame rate (frames per second).
        #[arg(long, default_value_t = 12)]
        fps: u32,

        /// Opt-in to recording raw alphanumeric typing (disabled by default for privacy).
        #[arg(long)]
        record_typing: bool,

        /// Keep raw session frames + events.json in this directory instead of cleaning up temp files.
        #[arg(long)]
        keep_session: Option<PathBuf>,

        /// Output file path (e.g. demo.gif, demo.mp4, demo.webm, demo.webp).
        #[arg(long, default_value = "demo.gif")]
        out: PathBuf,

        /// Output container/format (`gif` is pure Rust; `mp4`, `webm`, `webp` invoke `ffmpeg`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Gif)]
        format: OutputFormat,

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

        /// Auto-crop the top `<px>` of each captured frame to hide OS window titlebars.
        #[arg(long, default_value_t = 0)]
        hide_titlebar: u32,

        /// Draw a clean minimal 3-dot studio window chrome header bar above the frame.
        #[arg(long)]
        window_chrome: bool,

        /// Opt-in subtle `recorded with readmeclip` badge in the bottom-right corner.
        #[arg(long)]
        watermark: bool,

        /// Render bottom-center keystroke overlay pills when key events are present.
        #[arg(long)]
        keys: bool,

        /// Render subtle Cinema Viewfinder corner brackets and live REC timecode/zoom readout.
        #[arg(long)]
        viewfinder: bool,

        /// Render anti-aliased SDF vector cursor and coral click ripples from telemetry.
        #[arg(long)]
        cursor: bool,

        /// Trim clip to a time range in seconds, e.g. `1.0..4.5`, `..3.0`, or `1.5..`.
        #[arg(long)]
        trim: Option<String>,

        /// Playback speed multiplier (e.g. `1.5` for 1.5x faster).
        #[arg(long, default_value_t = 1.0)]
        speed: f32,

        /// Allow writing the smallest achieved output with a warning if it exceeds preset budget.
        #[arg(long)]
        allow_over_budget: bool,
    },

    /// Import a Playwright trace `.zip` (`.trace` NDJSON + screencast frames) into a `readmeclip` session.
    #[command(name = "import-trace")]
    ImportTrace {
        /// Path to Playwright trace `.zip` archive.
        trace: PathBuf,

        /// Output session directory (writes `frames/*.png` and `events.json`).
        #[arg(long)]
        out: PathBuf,
    },

    /// Display built-in export size presets and studio backdrop themes.
    Presets,
}

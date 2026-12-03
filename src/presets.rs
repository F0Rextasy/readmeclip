use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PresetName {
    #[value(name = "github-5mb")]
    Github5mb,
    #[value(name = "github-10mb")]
    Github10mb,
    #[value(name = "compact-2mb")]
    Compact2mb,
    #[value(name = "docs-hq")]
    DocsHq,
}

#[derive(Debug, Clone, Copy)]
pub struct PresetSpec {
    pub id: &'static str,
    pub max_bytes: usize,
    pub max_width: u32,
    pub speed: i32,
    pub description: &'static str,
}

impl PresetName {
    pub fn spec(self) -> PresetSpec {
        match self {
            PresetName::Github5mb => PresetSpec {
                id: "github-5mb",
                max_bytes: 5_000_000,
                max_width: 960,
                speed: 10,
                description: "Balanced GitHub README hero GIF strictly <= 5.0 MB",
            },
            PresetName::Github10mb => PresetSpec {
                id: "github-10mb",
                max_bytes: 10_000_000,
                max_width: 1120,
                speed: 10,
                description: "Higher-resolution GitHub README GIF strictly <= 10.0 MB",
            },
            PresetName::Compact2mb => PresetSpec {
                id: "compact-2mb",
                max_bytes: 2_000_000,
                max_width: 800,
                speed: 12,
                description: "Ultra-fast loading docs / PR comment GIF strictly <= 2.0 MB",
            },
            PresetName::DocsHq => PresetSpec {
                id: "docs-hq",
                max_bytes: 15_000_000,
                max_width: 1280,
                speed: 8,
                description: "High-detail landing page showcase GIF <= 15.0 MB",
            },
        }
    }

    pub fn all() -> &'static [PresetName] {
        &[
            PresetName::Github5mb,
            PresetName::Github10mb,
            PresetName::Compact2mb,
            PresetName::DocsHq,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThemeName {
    Cinema,
    Carbon,
    Paper,
    Coral,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeSpec {
    pub id: &'static str,
    pub bg_top: [u8; 3],
    pub bg_bottom: [u8; 3],
    pub glow: [u8; 3],
    pub accent: [u8; 3],
    pub bezel: [u8; 3],
    pub hud_text: [u8; 3],
    pub description: &'static str,
}

impl ThemeName {
    pub fn spec(self) -> ThemeSpec {
        match self {
            ThemeName::Cinema => ThemeSpec {
                id: "cinema",
                bg_top: [28, 28, 33],
                bg_bottom: [16, 16, 19],
                glow: [255, 90, 54],
                accent: [255, 90, 54],
                bezel: [63, 63, 70],
                hud_text: [244, 244, 245],
                description: "Neutral cinema graphite with viewfinder coral (#FF5A36) accents",
            },
            ThemeName::Carbon => ThemeSpec {
                id: "carbon",
                bg_top: [20, 24, 32],
                bg_bottom: [10, 12, 16],
                glow: [56, 189, 248],
                accent: [56, 189, 248],
                bezel: [51, 65, 85],
                hud_text: [226, 232, 240],
                description: "Deep slate studio gradient with cool cyan focus ring",
            },
            ThemeName::Paper => ThemeSpec {
                id: "paper",
                bg_top: [248, 246, 241],
                bg_bottom: [232, 227, 217],
                glow: [217, 119, 6],
                accent: [217, 56, 30],
                bezel: [180, 174, 162],
                hud_text: [24, 24, 27],
                description: "Warm light editorial paper backdrop for light-mode docs",
            },
            ThemeName::Coral => ThemeSpec {
                id: "coral",
                bg_top: [234, 88, 60],
                bg_bottom: [120, 34, 48],
                glow: [251, 191, 36],
                accent: [255, 255, 255],
                bezel: [253, 186, 116],
                hud_text: [255, 255, 255],
                description: "Bold launch-day vermilion studio backdrop for X/Product Hunt",
            },
        }
    }

    pub fn all() -> &'static [ThemeName] {
        &[
            ThemeName::Cinema,
            ThemeName::Carbon,
            ThemeName::Paper,
            ThemeName::Coral,
        ]
    }
}

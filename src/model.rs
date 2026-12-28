use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HostConfig {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Base64-encoded Windows DPAPI-protected password bytes. Empty if not saved.
    #[serde(default)]
    pub encrypted_password: Option<String>,
    #[serde(default = "default_true")]
    pub save_password: bool,
    #[serde(default)]
    pub group: String,
}

fn default_true() -> bool {
    true
}

impl HostConfig {
    pub fn new(
        name: String,
        host: String,
        port: u16,
        username: String,
        encrypted_password: Option<String>,
        save_password: bool,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: if name.trim().is_empty() {
                format!("{username}@{host}")
            } else {
                name
            },
            host,
            port,
            username,
            encrypted_password,
            save_password,
            group: String::new(),
        }
    }

    pub fn display_title(&self) -> String {
        if !self.name.trim().is_empty() {
            self.name.clone()
        } else {
            format!("{}@{}:{}", self.username, self.host, self.port)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct QuickCommand {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default = "default_true")]
    pub append_newline: bool,
}

impl QuickCommand {
    pub fn new(name: String, command: String, append_newline: bool) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name,
            command,
            append_newline,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FontWeightChoice {
    Thin,
    ExtraLight,
    Light,
    #[default]
    Regular,
    Medium,
    SemiBold,
    Bold,
    ExtraBold,
    Black,
}

impl FontWeightChoice {
    pub const ALL: [Self; 9] = [
        Self::Thin,
        Self::ExtraLight,
        Self::Light,
        Self::Regular,
        Self::Medium,
        Self::SemiBold,
        Self::Bold,
        Self::ExtraBold,
        Self::Black,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Thin => "Thin (100)",
            Self::ExtraLight => "ExtraLight (200)",
            Self::Light => "Light (300)",
            Self::Regular => "Regular (400)",
            Self::Medium => "Medium (500)",
            Self::SemiBold => "SemiBold (600)",
            Self::Bold => "Bold (700)",
            Self::ExtraBold => "ExtraBold (800)",
            Self::Black => "Black (900)",
        }
    }

    pub fn dwrite_value(self) -> u32 {
        match self {
            Self::Thin => 100,
            Self::ExtraLight => 200,
            Self::Light => 300,
            Self::Regular => 400,
            Self::Medium => 500,
            Self::SemiBold => 600,
            Self::Bold => 700,
            Self::ExtraBold => 800,
            Self::Black => 900,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|w| *w == self).unwrap_or(3)
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum UiThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemeId {
    #[default]
    OneDark,
    TokyoNight,
    CatppuccinMocha,
}

impl ThemeId {
    pub const ALL: [Self; 3] = [Self::OneDark, Self::TokyoNight, Self::CatppuccinMocha];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneDark => "One Dark",
            Self::TokyoNight => "Tokyo Night",
            Self::CatppuccinMocha => "Catppuccin Mocha",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or_default()
    }

    pub fn palette(self) -> TerminalPalette {
        match self {
            Self::OneDark => TerminalPalette {
                bg: 0x282C34,
                fg: 0xABB2BF,
                cursor: 0x528BFF,
                selection: 0x3E4451,
                ansi: [
                    0x282C34, // black
                    0xE06C75, // red
                    0x98C379, // green
                    0xE5C07B, // yellow
                    0x61AFEF, // blue
                    0xC678DD, // magenta
                    0x56B6C2, // cyan
                    0xABB2BF, // white
                    0x5C6370, // bright black
                    0xE06C75, // bright red
                    0x98C379, // bright green
                    0xE5C07B, // bright yellow
                    0x61AFEF, // bright blue
                    0xC678DD, // bright magenta
                    0x56B6C2, // bright cyan
                    0xFFFFFF, // bright white
                ],
            },
            Self::TokyoNight => TerminalPalette {
                bg: 0x1A1B26,
                fg: 0xC0CAF5,
                cursor: 0xC0CAF5,
                selection: 0x33467C,
                ansi: [
                    0x15161E, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xA9B1D6,
                    0x414868, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xC0CAF5,
                ],
            },
            Self::CatppuccinMocha => TerminalPalette {
                bg: 0x1E1E2E,
                fg: 0xCDD6F4,
                cursor: 0xF5E0DC,
                selection: 0x45475A,
                ansi: [
                    0x45475A, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xBAC2DE,
                    0x585B70, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xA6ADC8,
                ],
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TerminalPalette {
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub selection: u32,
    pub ansi: [u32; 16],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AppSettings {
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: f64,
    #[serde(default)]
    pub font_weight: FontWeightChoice,
    #[serde(default)]
    pub bold_text: bool,
    #[serde(default)]
    pub theme: ThemeId,
    #[serde(default = "default_scrollback")]
    pub scrollback_lines: usize,
    #[serde(default)]
    pub ui_theme: UiThemeMode,
}

fn default_font_family() -> String {
    "Cascadia Mono".to_string()
}
fn default_font_size() -> f64 {
    14.0
}
fn default_scrollback() -> usize {
    5000
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            font_family: default_font_family(),
            font_size: default_font_size(),
            font_weight: FontWeightChoice::Regular,
            bold_text: false,
            theme: ThemeId::OneDark,
            scrollback_lines: default_scrollback(),
            ui_theme: UiThemeMode::System,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnownHostEntry {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppData {
    #[serde(default)]
    pub hosts: Vec<HostConfig>,
    #[serde(default = "default_quick_commands")]
    pub quick_commands: Vec<QuickCommand>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub known_hosts: Vec<KnownHostEntry>,
}

fn default_quick_commands() -> Vec<QuickCommand> {
    vec![
        QuickCommand::new("List Files".into(), "ls -la".into(), true),
        QuickCommand::new("Disk Usage".into(), "df -h".into(), true),
        QuickCommand::new("System Info".into(), "uname -a".into(), true),
        QuickCommand::new("Tail Log".into(), "tail -f ".into(), false),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogMode {
    PlainText,
    RawBytes,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SftpFileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
}

impl Default for AppData {
    fn default() -> Self {
        Self {
            hosts: Vec::new(),
            quick_commands: default_quick_commands(),
            settings: AppSettings::default(),
            known_hosts: Vec::new(),
        }
    }
}





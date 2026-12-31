//! Persistent settings: one block per COM port plus global UI preferences.

use crate::encoding::Encoding;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Parity {
    None,
    Odd,
    Even,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Flow {
    None,
    XonXoff,
    RtsCts,
}

impl Flow {
    pub const ALL: [Flow; 3] = [Flow::None, Flow::XonXoff, Flow::RtsCts];
    pub fn label(self) -> &'static str {
        match self {
            Flow::None => "None",
            Flow::XonXoff => "XON/XOFF",
            Flow::RtsCts => "RTS/CTS",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum LineEnding {
    Cr,
    Lf,
    CrLf,
    None,
}

impl LineEnding {
    pub const ALL: [LineEnding; 4] = [LineEnding::Cr, LineEnding::Lf, LineEnding::CrLf, LineEnding::None];
    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Cr => "CR",
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CR+LF",
            LineEnding::None => "None",
        }
    }
    pub fn bytes(self) -> &'static [u8] {
        match self {
            LineEnding::Cr => b"\r",
            LineEnding::Lf => b"\n",
            LineEnding::CrLf => b"\r\n",
            LineEnding::None => b"",
        }
    }
}

/// Everything that is remembered separately for each COM port.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PortSettings {
    pub baud: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    pub flow: Flow,
    pub dtr: bool,
    pub rts: bool,
    pub encoding: Encoding,
    pub enter: LineEnding,
    pub local_echo: bool,
    pub auto_reconnect: bool,
    /// Reopen the port after this many seconds without data (0 = never).
    /// Needed for Bluetooth SPP: Windows often reports no error when the device disappears.
    pub silence_timeout_s: u32,
}

impl Default for PortSettings {
    fn default() -> Self {
        Self {
            baud: 115_200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: Flow::None,
            dtr: true,
            rts: true,
            encoding: Encoding::Utf8,
            enter: LineEnding::Cr,
            local_echo: false,
            auto_reconnect: true,
            silence_timeout_s: 0,
        }
    }
}

impl PortSettings {
    /// Short form such as "115200 8N1".
    pub fn summary(&self) -> String {
        let p = match self.parity {
            Parity::None => 'N',
            Parity::Odd => 'O',
            Parity::Even => 'E',
        };
        let flow = match self.flow {
            Flow::None => String::new(),
            f => format!(" {}", f.label()),
        };
        format!("{} {}{}{}{}", self.baud, self.data_bits, p, self.stop_bits, flow)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TimeFormat {
    Off,
    Time,
    DateTime,
    Elapsed,
}

impl TimeFormat {
    pub const ALL: [TimeFormat; 4] = [TimeFormat::Off, TimeFormat::Time, TimeFormat::DateTime, TimeFormat::Elapsed];
    pub fn label(self) -> &'static str {
        match self {
            TimeFormat::Off => "Off",
            TimeFormat::Time => "Time",
            TimeFormat::DateTime => "Date + time",
            TimeFormat::Elapsed => "Elapsed",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recent {
    pub port: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ports: BTreeMap<String, PortSettings>,
    pub recent: Vec<Recent>,
    pub last_port: String,
    pub font: String,
    pub font_size: f32,
    pub time_format: TimeFormat,
    pub dark: bool,
    pub auto_log: bool,
    pub keep_awake: bool,
    pub send_history: Vec<(bool, String)>,
    pub language: crate::i18n::Language,
    pub sidebar_open: bool,
    pub triggers_enabled: bool,
    pub macros: Vec<crate::macros::MacroDef>,
    pub triggers: Vec<crate::triggers::TriggerRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ports: BTreeMap::new(),
            recent: Vec::new(),
            last_port: String::new(),
            font: "Consolas".into(),
            font_size: 14.0,
            time_format: TimeFormat::Time,
            dark: true,
            auto_log: true,
            keep_awake: true,
            send_history: Vec::new(),
            language: crate::i18n::Language::De,
            sidebar_open: true,
            triggers_enabled: true,
            macros: Vec::new(),
            triggers: vec![crate::triggers::TriggerRule::ping_pong_example(false)],
        }
    }
}

/// `%APPDATA%\TermOLine`, or `TERMOLINE_DATA` when set (used for testing).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TERMOLINE_DATA") {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("TermOLine")
}

/// Where the automatic logs go.
pub fn log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TERMOLINE_DATA") {
        return PathBuf::from(dir).join("logs");
    }
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Documents").join("TermOLine").join("logs")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(data_dir().join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = data_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join("settings.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, dir.join("settings.json"))
    }

    pub fn remember(&mut self, port: &str, name: &str) {
        self.recent.retain(|r| r.port != port);
        self.recent.insert(0, Recent { port: port.into(), name: name.into() });
        self.recent.truncate(10);
        self.last_port = port.into();
    }
}

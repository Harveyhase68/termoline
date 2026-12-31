//! Auto-Trigger engine: watches incoming RX lines or raw hex bytes and
//! automatically transmits configured responses (e.g. "PING" -> "PONG").

use crate::encoding::Encoding;
use crate::hex;
use crate::macros::next_id;
use crate::settings::LineEnding;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TriggerMatchMode {
    #[default]
    Contains,
    ExactLine,
    StartsWith,
    HexBytes,
}

impl TriggerMatchMode {
    pub const ALL: [TriggerMatchMode; 4] = [
        TriggerMatchMode::Contains,
        TriggerMatchMode::ExactLine,
        TriggerMatchMode::StartsWith,
        TriggerMatchMode::HexBytes,
    ];

    pub fn label(self, de: bool) -> &'static str {
        match (self, de) {
            (TriggerMatchMode::Contains, true) => "Enthält Text",
            (TriggerMatchMode::Contains, false) => "Contains text",
            (TriggerMatchMode::ExactLine, true) => "Exakte Zeile",
            (TriggerMatchMode::ExactLine, false) => "Exact line",
            (TriggerMatchMode::StartsWith, true) => "Beginnt mit",
            (TriggerMatchMode::StartsWith, false) => "Starts with",
            (TriggerMatchMode::HexBytes, true) => "HEX-Bytes",
            (TriggerMatchMode::HexBytes, false) => "HEX bytes",
        }
    }
}

/// Persistent auto-response trigger rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Empty string = applies to all ports; otherwise port name(s) such as "COM7" or "COM5, COM7".
    pub port_filter: String,
    pub match_mode: TriggerMatchMode,
    /// Text pattern or hex byte sequence (e.g. "PING" or "50 49 4E 47").
    pub pattern: String,
    pub case_sensitive: bool,
    /// When true, `response` is parsed as hex bytes.
    pub response_as_hex: bool,
    /// Text or hex bytes to transmit when triggered.
    pub response: String,
    /// Line ending appended to text responses.
    pub response_ending: LineEnding,
    /// Optional delay in milliseconds before sending the response (0 = immediate).
    pub delay_ms: u64,
    /// Minimum cooldown in milliseconds between consecutive firings on the same session.
    pub cooldown_ms: u64,
}

impl Default for TriggerRule {
    fn default() -> Self {
        Self {
            id: next_id("trg"),
            name: "Neuer Trigger".into(),
            enabled: true,
            port_filter: String::new(),
            match_mode: TriggerMatchMode::Contains,
            pattern: String::new(),
            case_sensitive: false,
            response_as_hex: false,
            response: String::new(),
            response_ending: LineEnding::CrLf,
            delay_ms: 0,
            cooldown_ms: 150,
        }
    }
}

fn normalize_port_token(raw: &str) -> &str {
    let trimmed = raw.trim().trim_end_matches(':');
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(':')
}

impl TriggerRule {
    /// Creates a ready-to-use `PING -> PONG` rule template.
    pub fn ping_pong_example(enabled: bool) -> Self {
        Self {
            id: next_id("trg"),
            name: "PING → PONG".into(),
            enabled,
            port_filter: String::new(),
            match_mode: TriggerMatchMode::Contains,
            pattern: "PING".into(),
            case_sensitive: false,
            response_as_hex: false,
            response: "PONG".into(),
            response_ending: LineEnding::CrLf,
            delay_ms: 0,
            cooldown_ms: 200,
        }
    }

    /// Checks whether this rule applies to `port`.
    /// Accepts empty (all ports), single port ("COM7", "COM7:", "COM7 Bluetooth..."),
    /// or comma/semicolon-separated port lists ("COM5, COM7").
    pub fn applies_to_port(&self, port: &str) -> bool {
        let filter = self.port_filter.trim();
        if filter.is_empty() {
            return true;
        }
        let target = normalize_port_token(port);
        if target.is_empty() {
            return false;
        }
        filter
            .split([',', ';'])
            .map(normalize_port_token)
            .filter(|t| !t.is_empty())
            .any(|t| t.eq_ignore_ascii_case(target))
    }

    /// Evaluates whether a received text line matches this rule.
    pub fn matches_line(&self, line: &str) -> bool {
        if self.pattern.is_empty() || self.match_mode == TriggerMatchMode::HexBytes {
            return false;
        }
        let trimmed = line.trim();
        if self.case_sensitive {
            match self.match_mode {
                TriggerMatchMode::Contains => line.contains(&self.pattern),
                TriggerMatchMode::ExactLine => trimmed == self.pattern.trim(),
                TriggerMatchMode::StartsWith => trimmed.starts_with(self.pattern.trim()),
                TriggerMatchMode::HexBytes => false,
            }
        } else {
            let hay = line.to_lowercase();
            let hay_trimmed = trimmed.to_lowercase();
            let needle = self.pattern.to_lowercase();
            let needle_trimmed = self.pattern.trim().to_lowercase();
            match self.match_mode {
                TriggerMatchMode::Contains => hay.contains(&needle),
                TriggerMatchMode::ExactLine => hay_trimmed == needle_trimmed,
                TriggerMatchMode::StartsWith => hay_trimmed.starts_with(&needle_trimmed),
                TriggerMatchMode::HexBytes => false,
            }
        }
    }

    /// Encodes the configured response into bytes ready for transmission.
    pub fn response_bytes(&self, encoding: Encoding) -> Result<Vec<u8>, String> {
        if self.response_as_hex {
            hex::parse(&self.response)
        } else {
            let mut out = encoding.encode(&self.response.replace("\r\n", "\n").replace('\n', "\r\n"));
            out.extend_from_slice(self.response_ending.bytes());
            Ok(out)
        }
    }

    /// Compact display string of what will be transmitted when triggered.
    pub fn response_summary(&self) -> String {
        if self.response_as_hex {
            format!("HEX [{}]", self.response.trim())
        } else {
            self.response.clone()
        }
    }
}

/// A trigger response queued to be sent at `send_at`.
#[derive(Clone, Debug)]
pub struct ScheduledSend {
    pub send_at: Instant,
    pub bytes: Vec<u8>,
    pub trigger_name: String,
    pub trigger_id: String,
    pub summary: String,
}

/// Evaluates text triggers against a received line and returns scheduled responses.
pub fn evaluate_text_triggers(
    rules: &[TriggerRule],
    port: &str,
    line_text: &str,
    encoding: Encoding,
    last_fired: &mut HashMap<String, Instant>,
    now: Instant,
) -> Vec<ScheduledSend> {
    let mut fired = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.match_mode == TriggerMatchMode::HexBytes || !rule.applies_to_port(port) {
            continue;
        }
        if !rule.matches_line(line_text) {
            continue;
        }
        if !cooldown_ready(last_fired, &rule.id, rule.cooldown_ms, now) {
            continue;
        }
        if let Ok(bytes) = rule.response_bytes(encoding)
            && !bytes.is_empty()
        {
            last_fired.insert(rule.id.clone(), now);
            fired.push(ScheduledSend {
                send_at: now + Duration::from_millis(rule.delay_ms),
                bytes,
                trigger_name: rule.name.clone(),
                trigger_id: rule.id.clone(),
                summary: rule.response_summary(),
            });
        }
    }
    fired
}

/// Evaluates HEX-byte triggers against newly arrived RX bytes using a sliding tail buffer
/// so patterns split across serial reads still match reliably.
pub fn evaluate_hex_triggers(
    rules: &[TriggerRule],
    port: &str,
    new_bytes: &[u8],
    rx_tail: &mut Vec<u8>,
    encoding: Encoding,
    last_fired: &mut HashMap<String, Instant>,
    now: Instant,
) -> Vec<ScheduledSend> {
    const MAX_TAIL: usize = 256;
    if new_bytes.is_empty() {
        return Vec::new();
    }
    let prev_len = rx_tail.len();
    rx_tail.extend_from_slice(new_bytes);
    let mut fired = Vec::new();

    for rule in rules {
        if !rule.enabled || rule.match_mode != TriggerMatchMode::HexBytes || !rule.applies_to_port(port) {
            continue;
        }
        let Ok(needle) = hex::parse(&rule.pattern) else { continue };
        if needle.is_empty() || rx_tail.len() < needle.len() {
            continue;
        }
        let start = prev_len.saturating_sub(needle.len().saturating_sub(1));
        let matched = rx_tail[start..].windows(needle.len()).any(|w| w == needle.as_slice());
        if !matched {
            continue;
        }
        if !cooldown_ready(last_fired, &rule.id, rule.cooldown_ms, now) {
            continue;
        }
        if let Ok(bytes) = rule.response_bytes(encoding)
            && !bytes.is_empty()
        {
            last_fired.insert(rule.id.clone(), now);
            fired.push(ScheduledSend {
                send_at: now + Duration::from_millis(rule.delay_ms),
                bytes,
                trigger_name: rule.name.clone(),
                trigger_id: rule.id.clone(),
                summary: rule.response_summary(),
            });
        }
    }

    if rx_tail.len() > MAX_TAIL {
        let drop_n = rx_tail.len() - MAX_TAIL;
        rx_tail.drain(..drop_n);
    }
    fired
}

fn cooldown_ready(last_fired: &HashMap<String, Instant>, id: &str, cooldown_ms: u64, now: Instant) -> bool {
    if cooldown_ms == 0 {
        return true;
    }
    last_fired
        .get(id)
        .is_none_or(|&prev| now.saturating_duration_since(prev) >= Duration::from_millis(cooldown_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_triggers_pong_with_cooldown() {
        let rules = vec![TriggerRule::ping_pong_example(true)];
        let mut last = HashMap::new();
        let t0 = Instant::now();

        let fired = evaluate_text_triggers(&rules, "COM7", "host: ping!", Encoding::Utf8, &mut last, t0);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].bytes, b"PONG\r\n");

        let blocked = evaluate_text_triggers(
            &rules,
            "COM7",
            "PING",
            Encoding::Utf8,
            &mut last,
            t0 + Duration::from_millis(50),
        );
        assert!(blocked.is_empty());

        let again = evaluate_text_triggers(
            &rules,
            "COM7",
            "PING",
            Encoding::Utf8,
            &mut last,
            t0 + Duration::from_millis(250),
        );
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn port_filter_normalizes_colons_labels_and_lists() {
        let mut r = TriggerRule::ping_pong_example(true);
        r.pattern = "PONG".into();
        r.response = "PING".into();

        r.port_filter = "COM7:".into();
        assert!(r.applies_to_port("COM7"));
        assert!(!r.applies_to_port("COM5"));

        r.port_filter = "com7 Bluetooth: primaPOS-QR".into();
        assert!(r.applies_to_port("COM7"));

        r.port_filter = "COM5, COM7:".into();
        assert!(r.applies_to_port("COM5"));
        assert!(r.applies_to_port("COM7"));
        assert!(!r.applies_to_port("COM3"));
    }

    #[test]
    fn hex_trigger_matches_across_split_packets() {
        let rules = vec![TriggerRule {
            id: "h1".into(),
            name: "Sync".into(),
            enabled: true,
            port_filter: "COM3:".into(),
            match_mode: TriggerMatchMode::HexBytes,
            pattern: "AA 55 01".into(),
            case_sensitive: false,
            response_as_hex: true,
            response: "AA 55 02".into(),
            response_ending: LineEnding::None,
            delay_ms: 0,
            cooldown_ms: 100,
        }];
        let mut tail = Vec::new();
        let mut last = HashMap::new();
        let t0 = Instant::now();

        assert!(evaluate_hex_triggers(&rules, "COM3", &[0x00, 0xAA, 0x55], &mut tail, Encoding::Utf8, &mut last, t0).is_empty());
        let mut other_tail = tail.clone();
        assert!(evaluate_hex_triggers(&rules, "COM4", &[0x01], &mut other_tail, Encoding::Utf8, &mut last, t0).is_empty());
        let fired = evaluate_hex_triggers(&rules, "COM3", &[0x01, 0x99], &mut tail, Encoding::Utf8, &mut last, t0);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].bytes, vec![0xAA, 0x55, 0x02]);
    }
}

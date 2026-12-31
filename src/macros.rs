//! Macro recording, storage, and non-blocking step-by-step playback.

use crate::encoding::Encoding;
use crate::hex;
use crate::settings::LineEnding;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// A single transmitted step inside a macro.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroStep {
    /// Delay in milliseconds to wait *before* sending this step.
    pub delay_ms: u64,
    /// When true, `data` is parsed as hex bytes (e.g. `50 49 4E 47 0D 0A`).
    pub as_hex: bool,
    /// Text or hex string to send.
    pub data: String,
    /// Line ending appended when `as_hex == false`.
    pub append: LineEnding,
}

impl Default for MacroStep {
    fn default() -> Self {
        Self {
            delay_ms: 0,
            as_hex: false,
            data: String::new(),
            append: LineEnding::CrLf,
        }
    }
}

impl MacroStep {
    /// Encodes this step into raw wire bytes using the session's active encoding.
    pub fn to_bytes(&self, encoding: Encoding) -> Result<Vec<u8>, String> {
        if self.as_hex {
            hex::parse(&self.data)
        } else {
            let mut bytes = encoding.encode(&self.data.replace("\r\n", "\n").replace('\n', "\r\n"));
            bytes.extend_from_slice(self.append.bytes());
            Ok(bytes)
        }
    }
}

/// Persistent macro definition saved in settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroDef {
    pub id: String,
    pub name: String,
    pub description: String,
    /// 1 = run once, N > 1 = repeat N times, 0 = repeat indefinitely until stopped.
    pub repeat_count: u32,
    pub steps: Vec<MacroStep>,
}

impl Default for MacroDef {
    fn default() -> Self {
        Self {
            id: next_id("macro"),
            name: "Neues Makro".into(),
            description: String::new(),
            repeat_count: 1,
            steps: vec![MacroStep::default()],
        }
    }
}

pub fn next_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{ts}_{n}")
}

/// Live macro recorder bound to a specific session.
///
/// Coalesces rapid typed ASCII/UTF-8 characters within a short typing window
/// into clean human-readable text steps, flushing automatically on line endings,
/// long pauses (> 600 ms), or binary/HEX payloads.
#[derive(Debug)]
pub struct MacroRecorder {
    pub session_id: u64,
    pub steps: Vec<MacroStep>,
    last_event: Option<Instant>,
    /// Accumulates printable text typed interactively before Enter or pause.
    pending_text: String,
    pending_delay_ms: u64,
}

impl MacroRecorder {
    pub fn start(session_id: u64) -> Self {
        Self {
            session_id,
            steps: Vec::new(),
            last_event: None,
            pending_text: String::new(),
            pending_delay_ms: 0,
        }
    }

    /// Record raw bytes transmitted on the watched session.
    pub fn record_tx(&mut self, bytes: &[u8], encoding: Encoding) {
        self.record_tx_at(bytes, encoding, Instant::now());
    }

    pub fn record_tx_at(&mut self, bytes: &[u8], encoding: Encoding, now: Instant) {
        if bytes.is_empty() {
            return;
        }
        let elapsed_ms = self
            .last_event
            .map_or(0, |prev| now.saturating_duration_since(prev).as_millis() as u64);
        self.last_event = Some(now);

        // If user sent a line ending directly while typing text, flush as a clean text step!
        if !self.pending_text.is_empty() && matches!(bytes, b"\r" | b"\n" | b"\r\n") {
            let append = match bytes {
                b"\r" => LineEnding::Cr,
                b"\n" => LineEnding::Lf,
                _ => LineEnding::CrLf,
            };
            self.steps.push(MacroStep {
                delay_ms: self.pending_delay_ms,
                as_hex: false,
                data: std::mem::take(&mut self.pending_text),
                append,
            });
            self.pending_delay_ms = 0;
            return;
        }

        // Check if bytes look like clean printable text (possibly ending in CR/LF/CRLF).
        let (body, ending) = split_trailing_ending(bytes);
        let printable_text = !body.is_empty() && is_printable_text(body, encoding);

        if printable_text && ending == LineEnding::None && elapsed_ms <= 600 && !self.pending_text.is_empty() {
            // Coalesce continued typing into the same step.
            self.pending_text.push_str(&encoding.decode(body));
            return;
        }

        // Flush any previously buffered typing before recording a new step.
        self.flush_pending();

        if printable_text {
            let text = encoding.decode(body);
            if ending != LineEnding::None {
                self.steps.push(MacroStep {
                    delay_ms: elapsed_ms,
                    as_hex: false,
                    data: text,
                    append: ending,
                });
            } else {
                // Start buffering interactive keystrokes; will flush on Enter, pause, or stop.
                self.pending_text = text;
                self.pending_delay_ms = elapsed_ms;
            }
        } else if body.is_empty() && ending != LineEnding::None {
            self.steps.push(MacroStep {
                delay_ms: elapsed_ms,
                as_hex: false,
                data: String::new(),
                append: ending,
            });
        } else {
            self.steps.push(MacroStep {
                delay_ms: elapsed_ms,
                as_hex: true,
                data: hex::format(bytes),
                append: LineEnding::None,
            });
        }
    }

    /// Flushes any buffered interactive text into `steps`.
    pub fn flush_pending(&mut self) {
        if !self.pending_text.is_empty() {
            self.steps.push(MacroStep {
                delay_ms: self.pending_delay_ms,
                as_hex: false,
                data: std::mem::take(&mut self.pending_text),
                append: LineEnding::None,
            });
            self.pending_delay_ms = 0;
        }
    }

    /// Number of steps captured so far (including currently buffered text).
    pub fn step_count(&self) -> usize {
        self.steps.len() + usize::from(!self.pending_text.is_empty())
    }

    /// Finalizes recording into a `MacroDef`.
    pub fn finish(mut self, name: String) -> MacroDef {
        self.flush_pending();
        MacroDef {
            id: next_id("macro"),
            name,
            description: String::new(),
            repeat_count: 1,
            steps: self.steps,
        }
    }
}

fn split_trailing_ending(bytes: &[u8]) -> (&[u8], LineEnding) {
    if let Some(rest) = bytes.strip_suffix(b"\r\n") {
        (rest, LineEnding::CrLf)
    } else if let Some(rest) = bytes.strip_suffix(b"\r") {
        (rest, LineEnding::Cr)
    } else if let Some(rest) = bytes.strip_suffix(b"\n") {
        (rest, LineEnding::Lf)
    } else {
        (bytes, LineEnding::None)
    }
}

fn is_printable_text(bytes: &[u8], encoding: Encoding) -> bool {
    if encoding == Encoding::Utf8 && std::str::from_utf8(bytes).is_err() {
        return false;
    }
    let decoded = encoding.decode(bytes);
    decoded.chars().all(|c| !c.is_control() || c == '\t')
}

/// Non-blocking playback state for a single running macro on a session.
#[derive(Debug)]
pub struct MacroRunner {
    pub macro_def: MacroDef,
    pub step_index: usize,
    pub iteration: u32,
    pub next_at: Instant,
}

/// Result produced by ticking a `MacroRunner`.
#[derive(Debug)]
pub enum MacroTick {
    /// Wait before the next step is due.
    Waiting,
    /// Transmit this payload now.
    Send(Vec<u8>),
    /// Step failed to encode (e.g. invalid hex).
    Error(String),
    /// Macro completed all iterations.
    Finished,
}

impl MacroRunner {
    pub fn start(macro_def: MacroDef, now: Instant) -> Option<Self> {
        let first = macro_def.steps.first()?;
        let next_at = now + Duration::from_millis(first.delay_ms);
        Some(Self {
            macro_def,
            step_index: 0,
            iteration: 1,
            next_at,
        })
    }

    /// Advances the macro state machine at `now`.
    pub fn tick(&mut self, now: Instant, encoding: Encoding) -> MacroTick {
        if self.macro_def.steps.is_empty() {
            return MacroTick::Finished;
        }
        if now < self.next_at {
            return MacroTick::Waiting;
        }
        let step = &self.macro_def.steps[self.step_index];
        let payload = step.to_bytes(encoding);

        // Advance cursor for the next tick.
        self.step_index += 1;
        if self.step_index >= self.macro_def.steps.len() {
            let infinite = self.macro_def.repeat_count == 0;
            if infinite || self.iteration < self.macro_def.repeat_count {
                self.iteration = self.iteration.saturating_add(1);
                self.step_index = 0;
                let delay = self.macro_def.steps[0].delay_ms.max(10);
                self.next_at = now + Duration::from_millis(delay);
            } else {
                // Mark as done on next tick if payload succeeds.
                self.step_index = usize::MAX;
            }
        } else {
            let delay = self.macro_def.steps[self.step_index].delay_ms;
            self.next_at = now + Duration::from_millis(delay);
        }

        match payload {
            Ok(bytes) => MacroTick::Send(bytes),
            Err(e) => MacroTick::Error(e),
        }
    }

    pub fn is_done(&self) -> bool {
        self.step_index == usize::MAX
    }

    /// Human-readable progress string, e.g. `"2/4 · #1"`.
    pub fn progress_label(&self) -> String {
        let total = self.macro_def.steps.len().max(1);
        let cur = if self.step_index == usize::MAX {
            total
        } else {
            (self.step_index + 1).min(total)
        };
        if self.macro_def.repeat_count == 0 {
            format!("{cur}/{total} · ∞ #{}", self.iteration)
        } else if self.macro_def.repeat_count > 1 {
            format!("{cur}/{total} · {}/{}", self.iteration, self.macro_def.repeat_count)
        } else {
            format!("{cur}/{total}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_coalesces_typing_and_flushes_on_enter() {
        let mut rec = MacroRecorder::start(1);
        let t0 = Instant::now();
        rec.record_tx_at(b"P", Encoding::Utf8, t0);
        rec.record_tx_at(b"I", Encoding::Utf8, t0 + Duration::from_millis(50));
        rec.record_tx_at(b"N", Encoding::Utf8, t0 + Duration::from_millis(100));
        rec.record_tx_at(b"G", Encoding::Utf8, t0 + Duration::from_millis(150));
        rec.record_tx_at(b"\r", Encoding::Utf8, t0 + Duration::from_millis(200));
        rec.record_tx_at(&[0x01, 0x02, 0xFF], Encoding::Utf8, t0 + Duration::from_millis(500));

        let def = rec.finish("Test".into());
        assert_eq!(def.steps.len(), 2);
        assert_eq!(def.steps[0].data, "PING");
        assert_eq!(def.steps[0].append, LineEnding::Cr);
        assert!(!def.steps[0].as_hex);
        assert!(def.steps[1].as_hex);
        assert_eq!(def.steps[1].data, "01 02 FF");
        assert_eq!(def.steps[1].delay_ms, 300);
    }

    #[test]
    fn runner_executes_steps_and_repeats() {
        let def = MacroDef {
            id: "m1".into(),
            name: "Ping".into(),
            description: String::new(),
            repeat_count: 2,
            steps: vec![
                MacroStep { delay_ms: 0, as_hex: false, data: "AT".into(), append: LineEnding::Cr },
                MacroStep { delay_ms: 100, as_hex: true, data: "0A".into(), append: LineEnding::None },
            ],
        };
        let t0 = Instant::now();
        let mut runner = MacroRunner::start(def, t0).unwrap();

        match runner.tick(t0, Encoding::Utf8) {
            MacroTick::Send(b) => assert_eq!(b, b"AT\r"),
            other => panic!("expected send, got {other:?}"),
        }
        assert!(matches!(runner.tick(t0 + Duration::from_millis(50), Encoding::Utf8), MacroTick::Waiting));
        match runner.tick(t0 + Duration::from_millis(100), Encoding::Utf8) {
            MacroTick::Send(b) => assert_eq!(b, b"\n"),
            other => panic!("expected send, got {other:?}"),
        }
        // Second iteration begins after minimum 10ms delay.
        match runner.tick(t0 + Duration::from_millis(120), Encoding::Utf8) {
            MacroTick::Send(b) => assert_eq!(b, b"AT\r"),
            other => panic!("expected 2nd iteration send, got {other:?}"),
        }
        match runner.tick(t0 + Duration::from_millis(220), Encoding::Utf8) {
            MacroTick::Send(b) => assert_eq!(b, b"\n"),
            other => panic!("expected 2nd iteration step 2, got {other:?}"),
        }
        assert!(runner.is_done());
    }
}

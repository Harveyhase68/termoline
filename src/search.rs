//! Incremental search: only data that arrived since the last call is scanned.

use crate::hex;
use crate::session::{Match, Session, find_in_line};
use crate::settings::TimeFormat;

const MAX_MATCHES: usize = 100_000;

/// What the cached matches were computed for.
#[derive(Clone, PartialEq, Default)]
struct Key {
    query: String,
    as_hex: bool,
    hex_view: bool,
    generation: u64,
    time_format: Option<TimeFormat>,
}

#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub query: String,
    pub as_hex: bool,
    pub goto: String,
    pub error: String,
    /// Text view: `item` is a line. Hex view: `item` is a byte offset.
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    scanned: usize,
    key: Key,
}

impl Search {
    /// Returns true when the query changed, so the view should jump to a hit.
    pub fn update(&mut self, session: &Session, hex_view: bool, time_format: TimeFormat) -> bool {
        let key = Key {
            query: if self.open { self.query.clone() } else { String::new() },
            as_hex: self.as_hex,
            hex_view,
            generation: session.generation,
            time_format: (!hex_view).then_some(time_format),
        };
        let changed = key != self.key;
        if changed {
            self.matches.clear();
            self.current = None;
            self.scanned = 0;
            self.error.clear();
            self.key = key;
        }
        if self.key.query.is_empty() {
            return false;
        }
        if hex_view {
            self.scan_bytes(session);
        } else if !self.as_hex {
            self.scan_lines(session, time_format);
        }
        changed
    }

    fn scan_lines(&mut self, session: &Session, time_format: TimeFormat) {
        let needle: Vec<char> = self.key.query.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
        // The unterminated last line is scanned again next time.
        while self.matches.last().is_some_and(|m| m.item >= self.scanned) {
            self.matches.pop();
        }
        for i in self.scanned..session.lines.len() {
            if self.matches.len() >= MAX_MATCHES {
                break;
            }
            let line = &session.lines[i];
            let stamp = session.format_time(line.time, time_format);
            for (start, len) in find_in_line(&stamp, &line.text, &needle) {
                self.matches.push(Match { item: i, start, len });
            }
        }
        self.scanned = session.complete_lines();
    }

    fn scan_bytes(&mut self, session: &Session) {
        let needle = if self.as_hex {
            match hex::parse(&self.key.query) {
                Ok(n) => n,
                Err(e) => {
                    self.error = e;
                    return;
                }
            }
        } else {
            session.encoding.encode(&self.key.query)
        };
        let data = &session.data;
        if needle.is_empty() || data.len() < needle.len() {
            return;
        }
        let same = |a: u8, b: u8| if self.as_hex { a == b } else { a.eq_ignore_ascii_case(&b) };
        let mut i = self.scanned;
        while i + needle.len() <= data.len() && self.matches.len() < MAX_MATCHES {
            if same(data[i], needle[0]) && data[i..i + needle.len()].iter().zip(&needle).all(|(&a, &b)| same(a, b)) {
                self.matches.push(Match { item: i, start: 0, len: needle.len() });
                i += needle.len();
            } else {
                i += 1;
            }
        }
        self.scanned = i;
    }

    /// Selects the next or previous hit and returns it. Without a current hit,
    /// starts at `from` (a line or byte offset).
    pub fn step(&mut self, forward: bool, from: usize) -> Option<Match> {
        let n = self.matches.len();
        if n == 0 {
            return None;
        }
        let next = match self.current.filter(|&c| c < n) {
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
            None => {
                let at = self.matches.partition_point(|m| m.item < from);
                if forward { at % n } else { (at + n - 1) % n }
            }
        };
        self.current = Some(next);
        Some(self.matches[next])
    }
}

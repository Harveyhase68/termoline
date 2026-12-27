//! Everything that happened on the line: bytes with arrival times, split into
//! text lines (terminal view) and 16-byte rows (hex view). Also export and search.

use crate::encoding::Encoding;
use crate::hex;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};

pub const MAX_LINE_BYTES: usize = 1024;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Rx,
    Tx,
    /// Messages from TermOLine itself (connected, lost, ...).
    Event,
}

pub struct Line {
    pub time: DateTime<Local>,
    pub kind: Kind,
    raw: Vec<u8>,
    pub text: String,
    /// ANSI foreground colour 0..=7 (ESP-IDF colours its log levels this way).
    pub color: Option<u8>,
}

pub struct HexRow {
    pub offset: usize,
    pub len: u8,
    pub kind: Kind,
    pub time: DateTime<Local>,
}

pub struct Session {
    pub data: Vec<u8>,
    pub rows: Vec<HexRow>,
    pub lines: Vec<Line>,
    pub encoding: Encoding,
    pub started: DateTime<Local>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_rx: Option<DateTime<Local>>,
    /// Incremented by `clear`, so that cached search results can be dropped.
    pub generation: u64,
    open_line: bool,
    skip_lf: bool,
}

/// Removes ANSI escape sequences and control characters, applies backspace and
/// returns the last foreground colour that was selected.
fn clean(decoded: &str) -> (String, Option<u8>) {
    let mut out = String::with_capacity(decoded.len());
    let mut color = None;
    let mut chars = decoded.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                if chars.next_if_eq(&'[').is_some() {
                    let mut params = String::new();
                    for p in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&p) {
                            if p == 'm' {
                                for n in params.split(';').filter_map(|s| s.parse::<u8>().ok()) {
                                    match n {
                                        30..=37 => color = Some(n - 30),
                                        90..=97 => color = Some(n - 90),
                                        _ => {}
                                    }
                                }
                            }
                            break;
                        }
                        params.push(p);
                    }
                }
            }
            '\x08' => {
                out.pop();
            }
            '\t' => {
                let n = 8 - out.chars().count() % 8;
                out.extend(std::iter::repeat_n(' ', n));
            }
            c if (c as u32) < 0x20 || c == '\x7f' => {
                // Show control characters as their Unicode "control pictures".
                out.push(if c == '\x7f' { '␡' } else { char::from_u32(0x2400 + c as u32).unwrap_or('·') });
            }
            c => out.push(c),
        }
    }
    (out, color)
}

impl Session {
    pub fn new(encoding: Encoding) -> Self {
        Self {
            data: Vec::new(),
            rows: Vec::new(),
            lines: Vec::new(),
            encoding,
            started: Local::now(),
            rx_bytes: 0,
            tx_bytes: 0,
            last_rx: None,
            generation: 0,
            open_line: false,
            skip_lf: false,
        }
    }

    pub fn clear(&mut self) {
        let (encoding, generation) = (self.encoding, self.generation + 1);
        *self = Self::new(encoding);
        self.generation = generation;
    }

    pub fn set_encoding(&mut self, encoding: Encoding) {
        if self.encoding == encoding {
            return;
        }
        self.encoding = encoding;
        for line in self.lines.iter_mut().filter(|l| l.kind != Kind::Event) {
            (line.text, line.color) = clean(&encoding.decode(&line.raw));
        }
        self.generation += 1;
    }

    pub fn event(&mut self, time: DateTime<Local>, text: impl Into<String>) {
        self.open_line = false;
        self.lines.push(Line { time, kind: Kind::Event, raw: Vec::new(), text: text.into(), color: None });
    }

    /// Records bytes for the hex view; `show` also puts them into the terminal view.
    pub fn push(&mut self, time: DateTime<Local>, kind: Kind, bytes: &[u8], show: bool) {
        if bytes.is_empty() {
            return;
        }
        if kind == Kind::Rx {
            self.rx_bytes += bytes.len() as u64;
            self.last_rx = Some(time);
        } else {
            self.tx_bytes += bytes.len() as u64;
        }
        for &b in bytes {
            match self.rows.last_mut() {
                Some(r) if r.kind == kind && r.len < 16 => r.len += 1,
                _ => self.rows.push(HexRow { offset: self.data.len(), len: 1, kind, time }),
            }
            self.data.push(b);
        }
        if show {
            self.push_text(time, kind, bytes);
        }
    }

    fn push_text(&mut self, time: DateTime<Local>, kind: Kind, bytes: &[u8]) {
        let mut dirty = false;
        for &b in bytes {
            let was_cr = std::mem::replace(&mut self.skip_lf, false);
            if was_cr && b == b'\n' {
                continue;
            }
            let fits = self.open_line
                && self.lines.last().is_some_and(|l| l.kind == kind && l.raw.len() < MAX_LINE_BYTES);
            if !fits {
                if dirty {
                    self.decode_last();
                }
                self.lines.push(Line { time, kind, raw: Vec::new(), text: String::new(), color: None });
                self.open_line = true;
            }
            dirty = true;
            match b {
                b'\n' => self.open_line = false,
                b'\r' => {
                    self.open_line = false;
                    self.skip_lf = true;
                }
                _ => self.lines.last_mut().expect("line was just ensured").raw.push(b),
            }
            if !self.open_line {
                self.decode_last();
                dirty = false;
            }
        }
        if dirty {
            self.decode_last();
        }
    }

    fn decode_last(&mut self) {
        let encoding = self.encoding;
        if let Some(line) = self.lines.last_mut() {
            (line.text, line.color) = clean(&encoding.decode(&line.raw));
        }
    }

    /// Number of lines that can no longer change.
    pub fn complete_lines(&self) -> usize {
        self.lines.len() - usize::from(self.open_line)
    }

    pub fn row_bytes(&self, row: usize) -> &[u8] {
        let r = &self.rows[row];
        &self.data[r.offset..r.offset + r.len as usize]
    }

    /// The hex row that contains the byte at `offset`.
    pub fn row_of(&self, offset: usize) -> usize {
        self.rows.partition_point(|r| r.offset <= offset).saturating_sub(1)
    }

    pub fn format_time(&self, t: DateTime<Local>, format: crate::settings::TimeFormat) -> String {
        use crate::settings::TimeFormat as F;
        match format {
            F::Off => String::new(),
            F::Time => t.format("%H:%M:%S%.3f").to_string(),
            F::DateTime => t.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
            F::Elapsed => {
                let ms = (t - self.started).num_milliseconds().max(0);
                format!("+{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
            }
        }
    }

    /// Terminal content with timestamps, one line per received line.
    pub fn export_text(&self, timestamps: bool) -> String {
        let mut out = String::new();
        for line in &self.lines {
            if timestamps {
                out.push_str(&line.time.format("%Y-%m-%d %H:%M:%S%.3f ").to_string());
            }
            match line.kind {
                Kind::Rx => {}
                Kind::Tx => out.push_str("> "),
                Kind::Event => out.push_str("*** "),
            }
            out.push_str(&line.text);
            out.push_str("\r\n");
        }
        out
    }

    /// Exactly the bytes that were received.
    pub fn export_bin(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rx_bytes as usize);
        for i in (0..self.rows.len()).filter(|&i| self.rows[i].kind == Kind::Rx) {
            out.extend_from_slice(self.row_bytes(i));
        }
        out
    }

    pub fn export_hex(&self) -> String {
        let mut out = String::new();
        for (i, r) in self.rows.iter().enumerate() {
            let bytes = self.row_bytes(i);
            out.push_str(&format!(
                "{}  {}  {:08X}  {:<47}  |{}|\r\n",
                r.time.format("%Y-%m-%d %H:%M:%S%.3f"),
                if r.kind == Kind::Tx { "TX" } else { "RX" },
                r.offset,
                hex::format(bytes),
                hex::ascii(bytes)
            ));
        }
        out
    }

    pub fn export_csv(&self) -> String {
        // A byte order mark makes Excel read the file as UTF-8.
        let mut out = String::from("\u{FEFF}time;type;text\r\n");
        for line in &self.lines {
            out.push_str(&format!(
                "{};{:?};\"{}\"\r\n",
                line.time.format("%Y-%m-%d %H:%M:%S%.3f"),
                line.kind,
                line.text.replace('"', "\"\"")
            ));
        }
        out
    }

    /// First line at or after the given moment. `when` is "21:00", "21:00:30" or
    /// "2026-12-27 21:00" (also "27.12. 21:00"). Without a date, the next such
    /// time of day at or after line `from` is used, wrapping to the first one.
    pub fn find_time(&self, when: &str, from: usize) -> Result<usize, String> {
        let (date, time) = parse_when(when, self.started.date_naive())
            .ok_or_else(|| "Use HH:MM, HH:MM:SS, DD.MM. HH:MM or YYYY-MM-DD HH:MM".to_string())?;
        let at_or_after = |start: NaiveDateTime, first: usize| {
            let i = first + self.lines[first..].partition_point(|l| l.time.naive_local() < start);
            (i < self.lines.len()).then_some(i)
        };
        let not_found = || format!("Nothing at or after {when}");
        if let Some(date) = date {
            return at_or_after(date.and_time(time), 0).ok_or_else(not_found);
        }
        let next_from = |first: usize| {
            let begin = self.lines.get(first)?.time.naive_local();
            let mut wanted = begin.date().and_time(time);
            if wanted < begin {
                wanted += TimeDelta::days(1);
            }
            at_or_after(wanted, first)
        };
        next_from(from).or_else(|| next_from(0)).ok_or_else(not_found)
    }
}

fn parse_when(s: &str, default_year_of: NaiveDate) -> Option<(Option<NaiveDate>, NaiveTime)> {
    use chrono::Datelike;
    let s = s.trim();
    let (date, time) = match s.rsplit_once(' ') {
        Some((d, t)) => (Some(d.trim()), t),
        None => (None, s),
    };
    let time = NaiveTime::parse_from_str(time, "%H:%M:%S").or_else(|_| NaiveTime::parse_from_str(time, "%H:%M")).ok()?;
    let date = match date {
        None => None,
        Some(d) => Some(NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().or_else(|| {
            let mut p = d.trim_end_matches('.').split('.');
            let day = p.next()?.parse().ok()?;
            let month = p.next()?.parse().ok()?;
            let year = match p.next() {
                Some(y) => y.parse().ok()?,
                None => default_year_of.year(),
            };
            NaiveDate::from_ymd_opt(year, month, day)
        })?),
    };
    Some((date, time))
}

/// A search hit: `item` is a line index (text) or a byte offset (hex).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Match {
    pub item: usize,
    pub start: usize,
    pub len: usize,
}

/// Case-insensitive search in one line; positions are in characters.
/// The timestamp can be searched too, by passing it as `prefix`.
pub fn find_in_line(prefix: &str, text: &str, needle_lower: &[char]) -> Vec<(usize, usize)> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let hay: Vec<char> = text.chars().map(lower).collect();
    let mut found = Vec::new();
    if needle_lower.is_empty() {
        return found;
    }
    let mut i = 0;
    while i + needle_lower.len() <= hay.len() {
        if hay[i..i + needle_lower.len()] == *needle_lower {
            found.push((i, needle_lower.len()));
            i += needle_lower.len();
        } else {
            i += 1;
        }
    }
    if found.is_empty() && !prefix.is_empty() {
        let p: Vec<char> = prefix.chars().map(lower).collect();
        if p.windows(needle_lower.len()).any(|w| w == needle_lower) {
            found.push((0, 0));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(d: u32, h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap()
    }

    #[test]
    fn line_endings_and_chunks() {
        let mut s = Session::new(Encoding::Utf8);
        s.push(at(1, 1, 0), Kind::Rx, b"one\r", true);
        s.push(at(1, 1, 1), Kind::Rx, b"\ntwo\n\nthr", true);
        s.push(at(1, 1, 2), Kind::Rx, b"ee\rfour", true);
        let texts: Vec<_> = s.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["one", "two", "", "three", "four"]);
        assert_eq!(s.lines[3].time, at(1, 1, 1), "a line keeps the time of its first byte");
        assert_eq!(s.complete_lines(), 4);
    }

    #[test]
    fn utf8_split_between_reads_and_ansi() {
        let mut s = Session::new(Encoding::Utf8);
        s.push(at(1, 1, 0), Kind::Rx, b"\x1b[0;32mI (1) \xc3", true);
        s.push(at(1, 1, 0), Kind::Rx, b"\xbc\x1b[0m\n", true);
        assert_eq!(s.lines[0].text, "I (1) ü");
        assert_eq!(s.lines[0].color, Some(2));
    }

    #[test]
    fn hex_rows_and_export() {
        let mut s = Session::new(Encoding::Utf8);
        s.push(at(1, 1, 0), Kind::Rx, &[0x41; 20], true);
        s.push(at(1, 1, 0), Kind::Tx, b"x", false);
        s.push(at(1, 1, 0), Kind::Rx, b"B", true);
        assert_eq!(s.rows.iter().map(|r| r.len).collect::<Vec<_>>(), [16, 4, 1, 1]);
        assert_eq!(s.row_of(17), 1);
        assert_eq!(s.export_bin().len(), 21);
        assert!(s.export_hex().contains("TX  00000014  78"));
        assert!(s.export_text(false).starts_with("AAAA"));
    }

    #[test]
    fn jump_to_time_over_midnight() {
        let mut s = Session::new(Encoding::Utf8);
        s.started = at(26, 20, 0);
        for (d, h) in [(26, 20), (26, 21), (26, 23), (27, 2), (27, 14), (27, 21), (27, 22)] {
            s.event(at(d, h, 0), format!("{d} {h}"));
        }
        assert_eq!(s.find_time("21:00", 0), Ok(1));
        assert_eq!(s.find_time("21:00", 2), Ok(5));
        assert_eq!(s.find_time("01:30", 0), Ok(3));
        assert_eq!(s.find_time("27.12. 14:00", 0), Ok(4));
        assert_eq!(s.find_time("2026-12-27 22:00", 0), Ok(6));
        assert!(s.find_time("2026-12-28 00:00", 0).is_err());
        assert!(s.find_time("soon", 0).is_err());
    }

    #[test]
    fn text_search() {
        let needle: Vec<char> = "batt".chars().collect();
        assert_eq!(find_in_line("", "Batt batt", &needle), [(0, 4), (5, 4)]);
        assert_eq!(find_in_line("21:00:05", "x", &['2', '1', ':']), [(0, 0)]);
    }
}

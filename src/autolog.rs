//! Writes everything to disk while it arrives, so an overnight test survives a
//! closed window, a crash or a restart.

use crate::session::{Kind, Session};
use chrono::Local;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

pub struct AutoLog {
    text: File,
    raw: File,
    pub path: PathBuf,
    /// Lines of the session already written.
    written: usize,
}

impl AutoLog {
    pub fn create(port: &str, skip_lines: usize) -> std::io::Result<Self> {
        let dir = crate::settings::log_dir();
        std::fs::create_dir_all(&dir)?;
        let stem = format!("{}_{port}", Local::now().format("%Y-%m-%d_%H-%M-%S%.3f"));
        let path = dir.join(format!("{stem}.txt"));
        Ok(Self {
            text: File::create(&path)?,
            raw: File::create(dir.join(format!("{stem}.bin")))?,
            path,
            written: skip_lines,
        })
    }

    pub fn raw(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.raw.write_all(bytes)
    }

    fn write_line(&mut self, session: &Session, i: usize) -> std::io::Result<()> {
        let line = &session.lines[i];
        let mark = match line.kind {
            Kind::Rx => "",
            Kind::Tx => "> ",
            Kind::Event => "*** ",
        };
        let row = format!("{} {mark}{}\r\n", line.time.format("%Y-%m-%d %H:%M:%S%.3f"), line.text);
        self.text.write_all(row.as_bytes())
    }

    /// Appends the lines that are complete now.
    pub fn sync(&mut self, session: &Session) -> std::io::Result<()> {
        while self.written < session.complete_lines() {
            self.write_line(session, self.written)?;
            self.written += 1;
        }
        Ok(())
    }

    /// Also writes an unterminated last line.
    pub fn finish(&mut self, session: &Session) -> std::io::Result<()> {
        while self.written < session.lines.len() {
            self.write_line(session, self.written)?;
            self.written += 1;
        }
        Ok(())
    }
}

//! Character sets for decoding received bytes and encoding typed text.

use oem_cp::code_table::{DECODING_TABLE_CP437, DECODING_TABLE_CP850};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Encoding {
    Utf8,
    Ascii,
    Latin1,
    Windows1252,
    Latin9,
    Cp437,
    Cp850,
    /// German 7-bit variant of ISO 646, used by older phones, modems and terminals.
    Din66003,
    Koi8R,
    ShiftJis,
    Gbk,
}

const DIN: [(u8, char); 8] =
    [(b'@', '§'), (b'[', 'Ä'), (b'\\', 'Ö'), (b']', 'Ü'), (b'{', 'ä'), (b'|', 'ö'), (b'}', 'ü'), (b'~', 'ß')];

impl Encoding {
    pub const ALL: [Encoding; 11] = [
        Encoding::Utf8,
        Encoding::Ascii,
        Encoding::Latin1,
        Encoding::Windows1252,
        Encoding::Latin9,
        Encoding::Cp437,
        Encoding::Cp850,
        Encoding::Din66003,
        Encoding::Koi8R,
        Encoding::ShiftJis,
        Encoding::Gbk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Ascii => "ASCII",
            Encoding::Latin1 => "ISO-8859-1",
            Encoding::Windows1252 => "Windows-1252",
            Encoding::Latin9 => "ISO-8859-15",
            Encoding::Cp437 => "CP437 (DOS US)",
            Encoding::Cp850 => "CP850 (DOS Latin-1)",
            Encoding::Din66003 => "DIN 66003 (German 7-bit)",
            Encoding::Koi8R => "KOI8-R",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::Gbk => "GBK",
        }
    }

    fn rs(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Encoding::Windows1252 => Some(encoding_rs::WINDOWS_1252),
            Encoding::Latin9 => Some(encoding_rs::ISO_8859_15),
            Encoding::Koi8R => Some(encoding_rs::KOI8_R),
            Encoding::ShiftJis => Some(encoding_rs::SHIFT_JIS),
            Encoding::Gbk => Some(encoding_rs::GBK),
            _ => None,
        }
    }

    pub fn decode(self, bytes: &[u8]) -> String {
        if let Some(e) = self.rs() {
            return e.decode_without_bom_handling(bytes).0.into_owned();
        }
        let table = |t: &[char; 128]| {
            bytes.iter().map(|&b| if b < 128 { b as char } else { t[(b - 128) as usize] }).collect()
        };
        match self {
            Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Encoding::Ascii => bytes.iter().map(|&b| if b < 128 { b as char } else { '\u{FFFD}' }).collect(),
            Encoding::Latin1 => bytes.iter().map(|&b| b as char).collect(),
            Encoding::Cp437 => table(&DECODING_TABLE_CP437),
            Encoding::Cp850 => table(&DECODING_TABLE_CP850),
            Encoding::Din66003 => bytes
                .iter()
                .map(|&b| {
                    let b = b & 0x7F;
                    DIN.iter().find(|d| d.0 == b).map_or(b as char, |d| d.1)
                })
                .collect(),
            _ => unreachable!("handled by encoding_rs"),
        }
    }

    /// Characters that the character set cannot express are sent as '?'.
    pub fn encode(self, text: &str) -> Vec<u8> {
        if self == Encoding::Utf8 {
            return text.as_bytes().to_vec();
        }
        let mut out = Vec::with_capacity(text.len());
        for c in text.chars() {
            let byte = match self {
                Encoding::Ascii => c.is_ascii().then_some(c as u8),
                Encoding::Latin1 => u8::try_from(c as u32).ok(),
                Encoding::Cp437 | Encoding::Cp850 => {
                    let t = if self == Encoding::Cp437 { &DECODING_TABLE_CP437 } else { &DECODING_TABLE_CP850 };
                    if c.is_ascii() {
                        Some(c as u8)
                    } else {
                        t.iter().position(|&x| x == c).map(|i| i as u8 + 128)
                    }
                }
                Encoding::Din66003 => DIN
                    .iter()
                    .find(|d| d.1 == c)
                    .map(|d| d.0)
                    .or_else(|| c.is_ascii().then_some(c as u8)),
                _ => {
                    let e = self.rs().expect("encoding_rs set");
                    let mut buf = [0u8; 4];
                    let (bytes, _, unmappable) = e.encode(c.encode_utf8(&mut buf));
                    if !unmappable {
                        out.extend_from_slice(&bytes);
                        continue;
                    }
                    None
                }
            };
            out.push(byte.unwrap_or(b'?'));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn umlauts_round_trip() {
        for e in [Encoding::Utf8, Encoding::Latin1, Encoding::Windows1252, Encoding::Cp437, Encoding::Cp850, Encoding::Din66003] {
            assert_eq!(e.decode(&e.encode("Grüße ÄÖ")), "Grüße ÄÖ", "{e:?}");
        }
        assert_eq!(Encoding::Ascii.encode("aü"), b"a?");
    }
}

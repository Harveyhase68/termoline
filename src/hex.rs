//! Parsing of hand-typed hex, used by the send editor and the hex search.

/// Accepts "50 49 4e 47", "50494E47", "0x50,0x49", "50-49", "50:49", several lines,
/// and comments starting with `#` or `//`.
pub fn parse(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").split("//").next().unwrap_or("");
        for token in line.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-')) {
            if token.is_empty() {
                continue;
            }
            let t = token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")).unwrap_or(token);
            if t.is_empty() || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("line {}: '{token}' is not hex", line_no + 1));
            }
            if t.len() == 1 {
                out.push(u8::from_str_radix(t, 16).map_err(|e| e.to_string())?);
            } else if t.len() % 2 == 0 {
                for i in (0..t.len()).step_by(2) {
                    out.push(u8::from_str_radix(&t[i..i + 2], 16).map_err(|e| e.to_string())?);
                }
            } else {
                return Err(format!("line {}: '{token}' has an odd number of digits", line_no + 1));
            }
        }
    }
    Ok(out)
}

pub fn format(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn ascii(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_forms() {
        let ping = b"PING\r\n".to_vec();
        assert_eq!(parse("50 49 4e 47 0d 0a").unwrap(), ping);
        assert_eq!(parse("50494E470D0A").unwrap(), ping);
        assert_eq!(parse("0x50,0x49,0x4E,0x47 # PING\n0D 0A // end").unwrap(), ping);
        assert_eq!(parse("d a").unwrap(), vec![13, 10]);
    }

    #[test]
    fn rejected_forms() {
        assert!(parse("50 4G").is_err());
        assert!(parse("504").is_err());
        assert!(parse("0x").is_err());
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Simple(String),
    Error(String),
    Integer(i64),
    Bulk(String),
    NullBulk,
    Array(Vec<Frame>),
    NullArray,
}

impl Frame {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Frame::Simple(s) => {
                out.extend_from_slice(b"+");
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\r\n");
            }
            Frame::Error(msg) => {
                out.extend_from_slice(b"-");
                out.extend_from_slice(msg.as_bytes());
                out.extend_from_slice(b"\r\n");
            }
            Frame::Integer(n) => {
                out.extend_from_slice(format!(":{n}\r\n").as_bytes());
            }
            Frame::Bulk(s) => {
                out.extend_from_slice(format!("${}\r\n", s.len()).as_bytes());
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\r\n");
            }
            Frame::NullBulk => out.extend_from_slice(b"$-1\r\n"),
            Frame::Array(arr) => {
                out.extend_from_slice(format!("*{}\r\n", arr.len()).as_bytes());
                for item in arr {
                    item.encode(out);
                }
            }
            Frame::NullArray => out.extend_from_slice(b"*-1\r\n"),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

#[derive(Debug, PartialEq)]
pub struct ParseError(pub String);

const MAX_BULK_LEN: i64 = 512 * 1024 * 1024;
const MAX_ARRAY_LEN: i64 = 1024 * 1024;

pub fn parse(buf: &[u8]) -> Result<Option<(Frame, usize)>, ParseError> {
    parse_at(buf, 0)
}

fn parse_at(buf: &[u8], pos: usize) -> Result<Option<(Frame, usize)>, ParseError> {
    let Some(&tag) = buf.get(pos) else {
        return Ok(None);
    };

    let Some((line, after)) = read_line(buf, pos + 1) else {
        return Ok(None);
    };

    match tag {
        b'+' => Ok(Some((Frame::Simple(to_string(line)?), after))),
        b'-' => Ok(Some((Frame::Error(to_string(line)?), after))),
        b':' => Ok(Some((Frame::Integer(parse_int(line)?), after))),

        b'$' => {
            let len = parse_int(line)?;
            if len == -1 {
                return Ok(Some((Frame::NullBulk, after)));
            }
            if !(0..=MAX_BULK_LEN).contains(&len) {
                return Err(ParseError(format!("invalid bulk length {len}")));
            }

            let end = after + len as usize;

            if buf.len() < end + 2 {
                return Ok(None);
            }
            if &buf[end..end + 2] != b"\r\n" {
                return Err(ParseError("bulk string not terminated by CRLF".into()));
            }
            let s = to_string(&buf[after..end])?;
            Ok(Some((Frame::Bulk(s), end + 2)))
        }

        b'*' => {
            let n = parse_int(line)?;
            if n == -1 {
                return Ok(Some((Frame::NullArray, after)));
            }
            if !(0..=MAX_ARRAY_LEN).contains(&n) {
                return Err(ParseError(format!("invalid array length {n}")));
            }

            let mut items = Vec::with_capacity((n as usize).min(64));
            let mut p = after;
            for _ in 0..n {
                match parse_at(buf, p)? {
                    Some((item, next)) => {
                        items.push(item);
                        p = next;
                    }
                    None => return Ok(None),
                }
            }
            Ok(Some((Frame::Array(items), p)))
        }

        other => Err(ParseError(format!(
            "unexpected type byte '{}'",
            other.escape_ascii()
        ))),
    }
}

fn read_line(buf: &[u8], start: usize) -> Option<(&[u8], usize)> {
    let rest = buf.get(start..)?;
    let i = rest.windows(2).position(|w| w == b"\r\n")?;
    Some((&rest[..i], start + i + 2))
}

fn parse_int(line: &[u8]) -> Result<i64, ParseError> {
    std::str::from_utf8(line)
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or_else(|| ParseError("invalid integer".into()))
}

fn to_string(bytes: &[u8]) -> Result<String, ParseError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| ParseError("invalid UTF-8".into()))
}
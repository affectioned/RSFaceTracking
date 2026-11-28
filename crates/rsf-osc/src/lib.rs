//! OSC 1.0 encode / decode: messages and bundles, with the argument types
//! VRChat and the trackers use (int, float, string, blob, true, false).
//! Decoding never panics: every length and offset is checked.

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Int(i32),
    Float(f32),
    Str(String),
    Blob(Vec<u8>),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub addr: String,
    pub args: Vec<Arg>,
}

impl Message {
    pub fn new(addr: impl Into<String>, args: Vec<Arg>) -> Message {
        Message {
            addr: addr.into(),
            args,
        }
    }

    /// The first argument as a float (ints and bools convert).
    pub fn float(&self) -> Option<f32> {
        match self.args.first()? {
            Arg::Float(v) => Some(*v),
            Arg::Int(v) => Some(*v as f32),
            Arg::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self.args.first()? {
            Arg::Bool(b) => Some(*b),
            Arg::Int(v) => Some(*v != 0),
            Arg::Float(v) => Some(*v != 0.0),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self.args.first()? {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    let total = pad4(s.len() + 1);
    out.resize(out.len() + total - s.len(), 0);
}

pub fn encode_message(m: &Message) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    put_str(&mut out, &m.addr);
    let mut tags = String::from(",");
    for a in &m.args {
        tags.push(match a {
            Arg::Int(_) => 'i',
            Arg::Float(_) => 'f',
            Arg::Str(_) => 's',
            Arg::Blob(_) => 'b',
            Arg::Bool(true) => 'T',
            Arg::Bool(false) => 'F',
        });
    }
    put_str(&mut out, &tags);
    for a in &m.args {
        match a {
            Arg::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Str(s) => put_str(&mut out, s),
            Arg::Blob(b) => {
                out.extend_from_slice(&(b.len() as u32).to_be_bytes());
                out.extend_from_slice(b);
                out.resize(out.len() + pad4(b.len()) - b.len(), 0);
            }
            Arg::Bool(_) => {}
        }
    }
    out
}

/// A bundle of messages with the "immediately" time tag.
pub fn encode_bundle(msgs: &[Message]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + msgs.len() * 48);
    put_str(&mut out, "#bundle");
    out.extend_from_slice(&1u64.to_be_bytes());
    for m in msgs {
        let e = encode_message(m);
        out.extend_from_slice(&(e.len() as u32).to_be_bytes());
        out.extend_from_slice(&e);
    }
    out
}

/// Split `msgs` into bundles no bigger than `max` bytes (UDP-safe).
pub fn encode_bundles(msgs: &[Message], max: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur: Vec<Message> = Vec::new();
    let mut size = 16;
    for m in msgs {
        let n = encode_message(m).len() + 4;
        if !cur.is_empty() && size + n > max {
            out.push(encode_bundle(&cur));
            cur.clear();
            size = 16;
        }
        size += n;
        cur.push(m.clone());
    }
    if !cur.is_empty() {
        out.push(encode_bundle(&cur));
    }
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }

    fn str(&mut self) -> Option<String> {
        let rest = self.b.get(self.at..)?;
        let len = rest.iter().position(|&c| c == 0)?;
        let s = std::str::from_utf8(&rest[..len]).ok()?.to_string();
        self.take(pad4(len + 1))?;
        Some(s)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
}

fn decode_message(b: &[u8]) -> Option<Message> {
    let mut r = Reader { b, at: 0 };
    let addr = r.str()?;
    if !addr.starts_with('/') {
        return None;
    }
    if r.at >= b.len() {
        return Some(Message {
            addr,
            args: Vec::new(),
        });
    }
    let tags = r.str()?;
    let tags = tags.strip_prefix(',')?;
    let mut args = Vec::with_capacity(tags.len());
    for t in tags.chars() {
        args.push(match t {
            'i' => Arg::Int(r.u32()? as i32),
            'f' => Arg::Float(f32::from_bits(r.u32()?)),
            's' => Arg::Str(r.str()?),
            'b' => {
                let n = r.u32()? as usize;
                let data = r.take(n)?.to_vec();
                r.take(pad4(n) - n)?;
                Arg::Blob(data)
            }
            'T' => Arg::Bool(true),
            'F' => Arg::Bool(false),
            // Types we don't use: skip their payload when we know its size.
            'h' | 'd' | 't' => {
                r.take(8)?;
                continue;
            }
            'N' | 'I' => continue,
            _ => return None,
        });
    }
    Some(Message { addr, args })
}

/// Every message in a packet (a message, or a bundle nested up to 4 deep).
pub fn decode(b: &[u8]) -> Vec<Message> {
    let mut out = Vec::new();
    decode_into(b, 0, &mut out);
    out
}

fn decode_into(b: &[u8], depth: u32, out: &mut Vec<Message>) {
    if b.starts_with(b"#bundle\0") {
        if depth >= 4 {
            return;
        }
        let mut r = Reader { b, at: 16 };
        while r.at < b.len() {
            let Some(n) = r.u32() else { return };
            let Some(el) = r.take(n as usize) else { return };
            decode_into(el, depth + 1, out);
        }
    } else if let Some(m) = decode_message(b) {
        out.push(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let m = Message::new(
            "/avatar/parameters/FT/v2/EyeLeftX",
            vec![
                Arg::Float(-0.25),
                Arg::Int(7),
                Arg::Str("hi".into()),
                Arg::Blob(vec![1, 2, 3]),
                Arg::Bool(true),
                Arg::Bool(false),
            ],
        );
        let e = encode_message(&m);
        assert_eq!(e.len() % 4, 0);
        assert_eq!(decode(&e), vec![m]);
    }

    #[test]
    fn known_bytes() {
        // "/a" ",f" 1.0
        let e = encode_message(&Message::new("/a", vec![Arg::Float(1.0)]));
        assert_eq!(e, [b'/', b'a', 0, 0, b',', b'f', 0, 0, 0x3f, 0x80, 0, 0]);
    }

    #[test]
    fn bundles_and_nesting() {
        let a = Message::new("/x", vec![Arg::Float(1.0)]);
        let b = Message::new("/y", vec![Arg::Bool(true)]);
        let inner = encode_bundle(std::slice::from_ref(&b));
        let mut outer = encode_bundle(std::slice::from_ref(&a));
        outer.extend_from_slice(&(inner.len() as u32).to_be_bytes());
        outer.extend_from_slice(&inner);
        assert_eq!(decode(&outer), vec![a, b]);
    }

    #[test]
    fn bundles_split_under_the_size_limit() {
        let msgs: Vec<Message> = (0..200)
            .map(|i| {
                Message::new(
                    format!("/avatar/parameters/P{i}"),
                    vec![Arg::Float(i as f32)],
                )
            })
            .collect();
        let packets = encode_bundles(&msgs, 1400);
        assert!(packets.len() > 1);
        assert!(packets.iter().all(|p| p.len() <= 1400));
        let back: Vec<Message> = packets.iter().flat_map(|p| decode(p)).collect();
        assert_eq!(back, msgs);
    }

    #[test]
    fn garbage_never_panics() {
        let good = encode_bundle(&[Message::new(
            "/abc",
            vec![Arg::Str("x".into()), Arg::Blob(vec![9; 5])],
        )]);
        for n in 0..good.len() {
            let _ = decode(&good[..n]);
        }
        let mut evil = good.clone();
        evil[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        let _ = decode(&evil);
        assert!(decode(b"not osc").is_empty());
    }
}

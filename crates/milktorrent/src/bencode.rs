//! Bencode encoder and decoder (BEP 3).

use crate::{err, Result, TorrentError};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}

impl Value {
    pub fn bytes(s: &str) -> Value { Value::Bytes(s.as_bytes().to_vec()) }
    pub fn as_int(&self) -> Option<i64> { if let Value::Int(n) = self { Some(*n) } else { None } }
    pub fn as_bytes(&self) -> Option<&[u8]> { if let Value::Bytes(b) = self { Some(b) } else { None } }
    pub fn as_list(&self) -> Option<&[Value]> { if let Value::List(l) = self { Some(l) } else { None } }
    pub fn as_str(&self) -> Option<String> { self.as_bytes().map(|b| String::from_utf8_lossy(b).to_string()) }
    pub fn get(&self, key: &str) -> Option<&Value> {
        if let Value::Dict(d) = self { d.get(key.as_bytes()) } else { None }
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out);
        out
    }
    fn encode_into(&self, out: &mut Vec<u8>) {
        match self {
            Value::Int(n) => {
                out.push(b'i');
                out.extend_from_slice(n.to_string().as_bytes());
                out.push(b'e');
            }
            Value::Bytes(b) => {
                out.extend_from_slice(b.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(b);
            }
            Value::List(l) => {
                out.push(b'l');
                for v in l { v.encode_into(out); }
                out.push(b'e');
            }
            Value::Dict(d) => {
                out.push(b'd');
                for (k, v) in d {
                    out.extend_from_slice(k.len().to_string().as_bytes());
                    out.push(b':');
                    out.extend_from_slice(k);
                    v.encode_into(out);
                }
                out.push(b'e');
            }
        }
    }
}

pub fn decode(data: &[u8]) -> Result<Value> {
    let mut p = Parser { data, pos: 0 };
    let v = p.value(0)?;
    if p.pos != data.len() { return err("trailing bytes after bencoded value"); }
    Ok(v)
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> { self.data.get(self.pos).copied() }
    fn expect(&mut self, b: u8) -> Result<()> {
        if self.peek() == Some(b) { self.pos += 1; Ok(()) } else { err("unexpected bencode byte") }
    }
    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > 64 { return err("bencode nesting is too deep"); }
        match self.peek().ok_or_else(|| TorrentError("unexpected end of bencode data".into()))? {
            b'i' => {
                self.pos += 1;
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if c == b'e' { break; }
                    self.pos += 1;
                }
                let s = std::str::from_utf8(&self.data[start..self.pos]).map_err(|_| TorrentError("invalid bencode integer".into()))?;
                self.expect(b'e')?;
                if s.is_empty() || s == "-0" || (s.starts_with('0') && s.len() > 1) {
                    return err("invalid bencode integer");
                }
                let n: i64 = s.parse().map_err(|_| TorrentError("invalid bencode integer".into()))?;
                Ok(Value::Int(n))
            }
            b'l' => {
                self.pos += 1;
                let mut items = Vec::new();
                while self.peek() != Some(b'e') { items.push(self.value(depth + 1)?); }
                self.expect(b'e')?;
                Ok(Value::List(items))
            }
            b'd' => {
                self.pos += 1;
                let mut map = BTreeMap::new();
                while self.peek() != Some(b'e') {
                    let k = match self.value(depth + 1)? {
                        Value::Bytes(b) => b,
                        _ => return err("bencode dictionary key must be bytes"),
                    };
                    let v = self.value(depth + 1)?;
                    map.insert(k, v);
                }
                self.expect(b'e')?;
                Ok(Value::Dict(map))
            }
            b'0'..=b'9' => {
                let start = self.pos;
                while matches!(self.peek(), Some(b'0'..=b'9')) { self.pos += 1; }
                let s = std::str::from_utf8(&self.data[start..self.pos]).unwrap_or("");
                if s.len() > 1 && s.starts_with('0') { return err("leading zero in bencode length"); }
                self.expect(b':')?;
                let len: usize = s.parse().map_err(|_| TorrentError("bad bencode string length".into()))?;
                let end = self.pos.checked_add(len).ok_or_else(|| TorrentError("bencode length overflow".into()))?;
                if end > self.data.len() { return err("truncated bencode byte string"); }
                let out = self.data[self.pos..end].to_vec();
                self.pos = end;
                Ok(Value::Bytes(out))
            }
            _ => err("invalid bencode token"),
        }
    }
}

//! JSON as Python's `json` module reads and writes it (P9.3c), for the
//! documents whose bytes Python wrote and that must stay byte for byte the
//! same when Rust writes them again: the model registry (`docs/models.json`),
//! the site's extract (`web/src/lib/champions.json`) and the commands' output.
//!
//! `serde_json`'s map keeps keys sorted, which `history::dumps` relies on, so
//! it cannot keep a Python dict's insertion order. `Py` keeps it: an object is
//! a list of pairs in the order they were read or set, as a Python dict is.
//! Integers and floats stay apart, as in Python (`1` is not `1.0` on the
//! page), floats print as Python's `repr`, and strings are escaped as
//! `json.dumps` does by default (`ensure_ascii`). Equality is Python's:
//! dicts compare as maps, whatever their order, and `1 == 1.0`.

use std::fmt::Write as _;

use crate::export::python_float;

/// A JSON value with Python's dict order and number types.
#[derive(Clone, Debug)]
pub enum Py {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Py>),
    Dict(Vec<(String, Py)>),
}

static NULL: Py = Py::Null;

impl PartialEq for Py {
    fn eq(&self, other: &Py) -> bool {
        match (self, other) {
            (Py::Null, Py::Null) => true,
            (Py::Bool(a), Py::Bool(b)) => a == b,
            (Py::Int(a), Py::Int(b)) => a == b,
            (Py::Int(_) | Py::Float(_), Py::Int(_) | Py::Float(_)) => self.as_f64() == other.as_f64(),
            (Py::Str(a), Py::Str(b)) => a == b,
            (Py::List(a), Py::List(b)) => a == b,
            (Py::Dict(a), Py::Dict(b)) => a.len() == b.len() && a.iter().all(|(k, v)| other.get(k) == Some(v)),
            _ => false,
        }
    }
}

impl std::ops::Index<&str> for Py {
    type Output = Py;
    /// `value[key]`, or null when it is not a dict holding `key` (as `serde_json`'s indexing).
    fn index(&self, key: &str) -> &Py {
        self.get(key).unwrap_or(&NULL)
    }
}

impl std::ops::Index<usize> for Py {
    type Output = Py;
    fn index(&self, i: usize) -> &Py {
        match self {
            Py::List(items) => items.get(i).unwrap_or(&NULL),
            _ => &NULL,
        }
    }
}

impl From<&str> for Py {
    fn from(s: &str) -> Py {
        Py::Str(s.to_string())
    }
}

impl From<String> for Py {
    fn from(s: String) -> Py {
        Py::Str(s)
    }
}

impl From<i64> for Py {
    fn from(i: i64) -> Py {
        Py::Int(i)
    }
}

impl From<bool> for Py {
    fn from(b: bool) -> Py {
        Py::Bool(b)
    }
}

impl<T: Into<Py>> From<Option<T>> for Py {
    fn from(v: Option<T>) -> Py {
        v.map_or(Py::Null, Into::into)
    }
}

/// A dict from pairs, in their order: `dict![("a", 1), ("b", "x")]`.
#[macro_export]
macro_rules! dict {
    ($(($k:expr, $v:expr)),* $(,)?) => {
        $crate::pyjson::Py::Dict(vec![$(($k.to_string(), $crate::pyjson::Py::from($v))),*])
    };
}

impl Py {
    pub fn get(&self, key: &str) -> Option<&Py> {
        match self {
            Py::Dict(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// `d[key] = value`: replaced where it is, or added at the end (a Python dict's assignment).
    pub fn set(&mut self, key: &str, value: impl Into<Py>) {
        let value = value.into();
        if let Py::Dict(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| k == key) {
                Some(pair) => pair.1 = value,
                None => pairs.push((key.to_string(), value)),
            }
        } else {
            panic!("set {key} on a value that is not a dict");
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Py::Null)
    }

    /// Python's truth of a value.
    pub fn truthy(&self) -> bool {
        match self {
            Py::Null => false,
            Py::Bool(b) => *b,
            Py::Int(i) => *i != 0,
            Py::Float(x) => *x != 0.0,
            Py::Str(s) => !s.is_empty(),
            Py::List(items) => !items.is_empty(),
            Py::Dict(pairs) => !pairs.is_empty(),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Py::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The string, or "" (for messages and keys that must be there).
    pub fn str(&self) -> &str {
        self.as_str().unwrap_or("")
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Py::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Py::Int(i) => Some(*i as f64),
            Py::Float(x) => Some(*x),
            _ => None,
        }
    }

    /// A number as a float, or NaN (which no comparison passes).
    pub fn f(&self) -> f64 {
        self.as_f64().unwrap_or(f64::NAN)
    }

    pub fn list(&self) -> &[Py] {
        match self {
            Py::List(items) => items,
            _ => &[],
        }
    }

    pub fn list_mut(&mut self) -> Option<&mut Vec<Py>> {
        match self {
            Py::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn pairs(&self) -> &[(String, Py)] {
        match self {
            Py::Dict(pairs) => pairs,
            _ => &[],
        }
    }

    /// A dict with its keys sorted (Python's `dict(sorted(d.items()))`).
    pub fn sorted(&self) -> Py {
        let mut pairs = self.pairs().to_vec();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        Py::Dict(pairs)
    }

    /// Read a JSON document as Python's `json.loads` does.
    pub fn parse(text: &str) -> Result<Py, String> {
        let mut p = Parser { s: text.as_bytes(), i: 0 };
        p.ws();
        let v = p.value()?;
        p.ws();
        if p.i != p.s.len() {
            return Err(format!("extra data at byte {}", p.i));
        }
        Ok(v)
    }

    /// `json.dumps(value, indent=2)`.
    pub fn dumps_indented(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    /// `json.dumps(value)`: one line, with Python's `", "` and `": "` separators.
    pub fn dumps(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, level: usize) {
        match self {
            Py::Null => out.push_str("null"),
            Py::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Py::Int(i) => write!(out, "{i}").unwrap(),
            Py::Float(x) => out.push_str(&python_float(*x)),
            Py::Str(s) => quote(out, s),
            Py::List(items) if items.is_empty() => out.push_str("[]"),
            Py::Dict(pairs) if pairs.is_empty() => out.push_str("{}"),
            Py::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    separate(out, indent, level + 1, i > 0);
                    item.write(out, indent, level + 1);
                }
                close(out, indent, level);
                out.push(']');
            }
            Py::Dict(pairs) => {
                out.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    separate(out, indent, level + 1, i > 0);
                    quote(out, k);
                    out.push_str(": ");
                    v.write(out, indent, level + 1);
                }
                close(out, indent, level);
                out.push('}');
            }
        }
    }
}

fn separate(out: &mut String, indent: Option<usize>, level: usize, after_first: bool) {
    match indent {
        Some(n) => {
            if after_first {
                out.push(',');
            }
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', n * level));
        }
        None if after_first => out.push_str(", "),
        None => {}
    }
}

fn close(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(n) = indent {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', n * level));
    }
}

/// A string as `json.dumps` writes it with `ensure_ascii`: everything outside
/// space to `~` escaped, by name where JSON has one, else as UTF-16 `\uXXXX`.
fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    write!(out, "\\u{u:04x}").unwrap();
                }
            }
        }
    }
    out.push('"');
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    fn eat(&mut self, word: &str) -> bool {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Result<Py, String> {
        match self.s.get(self.i) {
            None => self.err("expected a value"),
            Some(b'{') => {
                self.i += 1;
                let mut pairs: Vec<(String, Py)> = Vec::new();
                self.ws();
                if self.eat("}") {
                    return Ok(Py::Dict(pairs));
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.err("expected a key");
                    }
                    let key = self.string()?;
                    self.ws();
                    if !self.eat(":") {
                        return self.err("expected ':'");
                    }
                    self.ws();
                    let value = self.value()?;
                    // A repeated key keeps its first place and its last value, as in a Python dict.
                    match pairs.iter_mut().find(|(k, _)| *k == key) {
                        Some(pair) => pair.1 = value,
                        None => pairs.push((key, value)),
                    }
                    self.ws();
                    if self.eat("}") {
                        return Ok(Py::Dict(pairs));
                    }
                    if !self.eat(",") {
                        return self.err("expected ',' or '}'");
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.eat("]") {
                    return Ok(Py::List(items));
                }
                loop {
                    self.ws();
                    items.push(self.value()?);
                    self.ws();
                    if self.eat("]") {
                        return Ok(Py::List(items));
                    }
                    if !self.eat(",") {
                        return self.err("expected ',' or ']'");
                    }
                }
            }
            Some(b'"') => Ok(Py::Str(self.string()?)),
            Some(_) if self.eat("null") => Ok(Py::Null),
            Some(_) if self.eat("true") => Ok(Py::Bool(true)),
            Some(_) if self.eat("false") => Ok(Py::Bool(false)),
            Some(_) if self.eat("NaN") => Ok(Py::Float(f64::NAN)),
            Some(_) if self.eat("Infinity") => Ok(Py::Float(f64::INFINITY)),
            Some(_) if self.eat("-Infinity") => Ok(Py::Float(f64::NEG_INFINITY)),
            Some(_) => self.number(),
        }
    }

    fn number(&mut self) -> Result<Py, String> {
        let start = self.i;
        let mut float = false;
        while let Some(&b) = self.s.get(self.i) {
            match b {
                b'0'..=b'9' | b'-' | b'+' => {}
                b'.' | b'e' | b'E' => float = true,
                _ => break,
            }
            self.i += 1;
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        if text.is_empty() {
            return self.err("expected a value");
        }
        if float {
            text.parse::<f64>().map(Py::Float).or_else(|_| self.err("bad number"))
        } else {
            // Python's integers are unbounded; the registry's fit in 64 bits.
            text.parse::<i64>().map(Py::Int).or_else(|_| self.err("integer out of range"))
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self.s.get(self.i..self.i + 4).and_then(|d| std::str::from_utf8(d).ok());
        let value = digits.and_then(|d| u32::from_str_radix(d, 16).ok());
        match value {
            Some(v) => {
                self.i += 4;
                Ok(v)
            }
            None => self.err("bad \\u escape"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&b) = self.s.get(self.i) else { return self.err("unterminated string") };
            self.i += 1;
            match b {
                b'"' => return String::from_utf8(out).or_else(|_| self.err("bad UTF-8")),
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return self.err("unterminated string") };
                    self.i += 1;
                    let c = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&hi) && self.eat("\\u") {
                                let lo = self.hex4()?;
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                hi
                            };
                            char::from_u32(code).unwrap_or('\u{fffd}')
                        }
                        _ => return self.err("bad escape"),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(b),
            }
        }
    }
}

/// `f"{n:,}"`: an integer with commas between its thousands.
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// `str(value)` for a scalar as Python prints it.
pub fn py_str(value: &Py) -> String {
    match value {
        Py::Null => "None".into(),
        Py::Bool(true) => "True".into(),
        Py::Bool(false) => "False".into(),
        Py::Int(i) => i.to_string(),
        Py::Float(x) => python_float(*x),
        Py::Str(s) => s.clone(),
        other => other.dumps(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_as_python_does() {
        let text = "{\n  \"b\": [\n    1,\n    2.5,\n    1e-05,\n    100.0\n  ],\n  \"a\": {},\n  \"c\": [],\n  \"d\": \"Lis\\u00fd \\u2212 \\ud83c\\udca1 \\\"q\\\" \\\\ \\n\",\n  \"e\": null,\n  \"f\": true\n}";
        let v = Py::parse(text).unwrap();
        assert_eq!(v.dumps_indented(), text);
        assert_eq!(v["d"].str(), "Lisý − 🂡 \"q\" \\ \n");
        assert_eq!(v["b"][0], Py::Int(1));
        assert!(matches!(v["b"][3], Py::Float(_)));
        assert_eq!(
            v.dumps(),
            "{\"b\": [1, 2.5, 1e-05, 100.0], \"a\": {}, \"c\": [], \"d\": \"Lis\\u00fd \\u2212 \\ud83c\\udca1 \\\"q\\\" \\\\ \\n\", \"e\": null, \"f\": true}"
        );
    }

    #[test]
    fn compares_as_python_does() {
        let a = Py::parse(r#"{"x": 1, "y": [1.0, "s"]}"#).unwrap();
        let b = Py::parse(r#"{"y": [1, "s"], "x": 1.0}"#).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, Py::parse(r#"{"x": 1}"#).unwrap());
        let mut c = a.clone();
        c.set("x", 2);
        c.set("z", "new");
        assert_eq!(c.dumps(), r#"{"x": 2, "y": [1.0, "s"], "z": "new"}"#);
    }

    #[test]
    fn formats_numbers_as_python_does() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1_024_000_000), "1,024,000,000");
        assert_eq!(thousands(-1234567), "-1,234,567");
        assert_eq!(py_str(&Py::Bool(true)), "True");
        assert_eq!(py_str(&Py::Float(0.5)), "0.5");
    }

    #[test]
    fn reads_every_recorded_document_back_to_its_bytes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in ["docs/models.json", "web/src/lib/champions.json"] {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            assert_eq!(Py::parse(&text).unwrap().dumps_indented() + "\n", text, "{file}");
        }
    }
}

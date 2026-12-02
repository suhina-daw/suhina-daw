// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A small XML writer for Live Sets: one element per line, indented, values in `Value`
//! attributes as the format keeps them (`docs/spec/als-format.md` › Container).

use std::fmt::Write as _;

/// The first automation target id the writer hands out.
const FIRST_POINTEE: u64 = 1;

/// The XML being written, and the ids it hands out.
pub(crate) struct Xml {
    out: String,
    depth: usize,
    /// The next id for an `AutomationTarget` (a "pointee"); `LiveSet/NextPointeeId` is the one
    /// after the last.
    next_pointee: u64,
}

impl Xml {
    pub(crate) fn new() -> Self {
        Self::at_depth(0)
    }

    /// A writer whose first element is `depth` levels in, for a part written before what holds it.
    pub(crate) fn at_depth(depth: usize) -> Self {
        Self { out: String::new(), depth, next_pointee: FIRST_POINTEE }
    }

    pub(crate) fn into_string(self) -> String {
        self.out
    }

    pub(crate) fn next_pointee(&self) -> u64 {
        self.next_pointee
    }

    /// A new id for an automation target.
    pub(crate) fn pointee(&mut self) -> u64 {
        let id = self.next_pointee;
        self.next_pointee += 1;
        id
    }

    /// The text written so far, leaving the writer empty at the same depth with the same next id.
    pub(crate) fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    /// Appends text written by another writer at this depth.
    pub(crate) fn raw(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn indent(&mut self) {
        for _ in 0..self.depth {
            self.out.push('\t');
        }
    }

    fn tag(&mut self, name: &str, attrs: &[(&str, &str)], end: &str) {
        self.indent();
        self.out.push('<');
        self.out.push_str(name);
        for (key, value) in attrs {
            let _ = write!(self.out, " {key}=\"");
            escape(&mut self.out, value);
            self.out.push('"');
        }
        self.out.push_str(end);
        self.out.push('\n');
    }

    /// `<name attrs…>`; the elements after it are its children until [`Xml::close`].
    pub(crate) fn open(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs, ">");
        self.depth += 1;
    }

    pub(crate) fn close(&mut self, name: &str) {
        self.depth = self.depth.saturating_sub(1);
        self.indent();
        let _ = writeln!(self.out, "</{name}>");
    }

    /// `<name attrs…/>`.
    pub(crate) fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs, " />");
    }

    /// `<name Value="…"/>`.
    pub(crate) fn value(&mut self, name: &str, value: impl Text) {
        let text = value.text();
        self.empty(name, &[("Value", &text)]);
    }

    /// `<name Id="id"/>` with other attributes after it.
    pub(crate) fn with_id(&mut self, name: &str, id: usize, attrs: &[(&str, &str)]) {
        let id = id.to_string();
        let mut all = vec![("Id", id.as_str())];
        all.extend_from_slice(attrs);
        self.empty(name, &all);
    }

    /// `<name>text</name>`, for text that needs no escaping (hex digits).
    pub(crate) fn text_content(&mut self, name: &str, text: &str) {
        self.indent();
        let _ = writeln!(self.out, "<{name}>{text}");
        self.indent();
        let _ = writeln!(self.out, "</{name}>");
    }

    /// An automatable parameter: `<name><Manual Value="…"/><AutomationTarget Id="…"/></name>`,
    /// and a `ModulationTarget` for a continuous value (a number that is not a choice from a
    /// list), as Live keeps them: Live 12.4.16 crashed on a set whose pre-hear track's volume had
    /// none. Returns the automation target's id.
    pub(crate) fn manual(&mut self, name: &str, value: impl Text) -> u64 {
        let continuous = value.continuous();
        self.parameter(name, value, continuous)
    }

    /// An automatable choice from a list (a mode, a type): like [`Xml::manual`] without a
    /// modulation target.
    pub(crate) fn manual_step(&mut self, name: &str, value: impl Text) -> u64 {
        self.parameter(name, value, false)
    }

    fn parameter(&mut self, name: &str, value: impl Text, modulation: bool) -> u64 {
        self.open(name, &[]);
        self.value("Manual", value);
        let id = self.pointee();
        self.empty("AutomationTarget", &[("Id", &id.to_string())]);
        if modulation {
            let modulation = self.pointee();
            self.empty("ModulationTarget", &[("Id", &modulation.to_string())]);
        }
        self.close(name);
        id
    }
}

/// A value as the format writes it: numbers in their shortest exact decimal form, flags as
/// `true` and `false`.
pub(crate) trait Text {
    fn text(&self) -> String;

    /// Whether Live can modulate a parameter holding this value: numbers, not switches.
    fn continuous(&self) -> bool {
        true
    }
}

impl Text for f64 {
    fn text(&self) -> String {
        if self.is_finite() { format!("{self}") } else { "0".into() }
    }
}

impl Text for f32 {
    fn text(&self) -> String {
        f64::from(*self).text()
    }
}

impl Text for bool {
    fn text(&self) -> String {
        if *self { "true".into() } else { "false".into() }
    }

    fn continuous(&self) -> bool {
        false
    }
}

macro_rules! integer_text {
    ($($t:ty),*) => {$(
        impl Text for $t {
            fn text(&self) -> String {
                self.to_string()
            }
        }
    )*};
}
integer_text!(i32, i64, u8, u32, u64, usize);

impl Text for &str {
    fn text(&self) -> String {
        (*self).to_string()
    }
}

impl Text for String {
    fn text(&self) -> String {
        self.clone()
    }
}

impl Text for &String {
    fn text(&self) -> String {
        (*self).clone()
    }
}

/// Escapes `text` for an attribute value. Characters XML 1.0 cannot hold are left out.
fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

/// Bytes as upper-case hex text, as Live keeps plug-in state, in lines of 80 digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + bytes.len() / 40 + 2);
    for (i, b) in bytes.iter().enumerate() {
        if i % 40 == 0 {
            out.push('\n');
        }
        let _ = write!(out, "{b:02X}");
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_attribute_values() {
        let mut out = String::new();
        escape(&mut out, "a&b<c>\"d\"\te\u{1}");
        assert_eq!(out, "a&amp;b&lt;c&gt;&quot;d&quot;&#9;e");
    }

    #[test]
    fn numbers_keep_every_digit() {
        assert_eq!(0.1f64.text(), "0.1");
        assert_eq!(63.5f64.text(), "63.5");
        assert_eq!(f64::NAN.text(), "0");
        assert_eq!((1.0f64 / 3.0).text().parse::<f64>().unwrap(), 1.0 / 3.0);
    }

    #[test]
    fn hex_round_trips() {
        let text = hex(&[0, 1, 0xAB, 0xFF]);
        assert_eq!(text.split_whitespace().collect::<String>(), "0001ABFF");
    }
}

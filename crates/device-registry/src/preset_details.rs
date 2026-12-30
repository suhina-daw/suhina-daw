// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a preset says about itself: who made it, what it is for and the words it is found by
//! ([ADR 0014] › Amendment: preset version 4). Device presets and drum kit presets hold the same
//! fields.
//!
//! [ADR 0014]: ../../../docs/decisions/0014-stock-presets.md

use serde_json::{Map, Value};

/// The longest preset name, author and artist name, in characters.
pub const MAX_PRESET_NAME: usize = 64;
/// The longest description, in characters.
pub const MAX_PRESET_DESCRIPTION: usize = 500;
/// The longest tag, in characters.
pub const MAX_PRESET_TAG: usize = 32;
/// The most tags a preset has.
pub const MAX_PRESET_TAGS: usize = 8;

/// A preset's details. An empty text is one the preset does not have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresetDetails {
    pub author: String,
    /// A name shown in the author's place.
    pub artist: String,
    pub description: String,
    pub tags: Vec<String>,
}

impl PresetDetails {
    /// The name shown for who made it: the artist name when there is one, else the author.
    pub fn maker(&self) -> &str {
        if self.artist.is_empty() { &self.author } else { &self.artist }
    }

    /// Everything a search looks through.
    pub fn search_text(&self) -> String {
        format!("{} {} {} {}", self.author, self.artist, self.tags.join(" "), self.description)
    }

    /// The details to write: hidden characters, spaces at the ends, empty tags and repeated ones
    /// taken out. A text over its limit is refused by name rather than cut, since the person who
    /// wrote it is there to shorten it.
    pub fn checked(&self) -> Result<Self, String> {
        let clean = self.cleaned();
        for (field, text, limit) in [
            ("author", &clean.author, MAX_PRESET_NAME),
            ("artist name", &clean.artist, MAX_PRESET_NAME),
            ("description", &clean.description, MAX_PRESET_DESCRIPTION),
        ] {
            let count = text.chars().count();
            if count > limit {
                return Err(format!("the preset's {field} is {count} characters; it can be at most {limit}"));
            }
        }
        if clean.tags.len() > MAX_PRESET_TAGS {
            return Err(format!("a preset has at most {MAX_PRESET_TAGS} tags, not {}", clean.tags.len()));
        }
        if let Some(tag) = clean.tags.iter().find(|tag| tag.chars().count() > MAX_PRESET_TAG) {
            return Err(format!("the tag {tag:?} is over {MAX_PRESET_TAG} characters"));
        }
        Ok(clean)
    }

    fn cleaned(&self) -> Self {
        let mut tags: Vec<String> = Vec::new();
        for tag in self.tags.iter().map(|tag| plain_text(tag)).filter(|tag| !tag.is_empty()) {
            if !tags.iter().any(|kept| kept.to_lowercase() == tag.to_lowercase()) {
                tags.push(tag);
            }
        }
        Self {
            author: plain_text(&self.author),
            artist: plain_text(&self.artist),
            description: plain_text(&self.description),
            tags,
        }
    }

    /// The details a preset file's JSON holds. A field that is missing or not a text is empty, and
    /// one over its limit is cut: a preset is never refused for its words.
    pub fn read(file: &Value) -> Self {
        // Cut before anything else is done with it, so a file's size does not decide the work.
        // Twice the limit leaves room for the characters `plain_text` takes out.
        let text = |value: &Value, limit: usize| -> String {
            let given: String = value.as_str().unwrap_or_default().chars().take(limit * 2).collect();
            let kept: String = plain_text(&given).chars().take(limit).collect();
            kept.trim_end().to_owned()
        };
        let listed = file["tags"].as_array().into_iter().flatten().take(MAX_PRESET_TAGS * 2);
        let mut details = Self {
            author: text(&file["author"], MAX_PRESET_NAME),
            artist: text(&file["artist"], MAX_PRESET_NAME),
            description: text(&file["description"], MAX_PRESET_DESCRIPTION),
            tags: listed.map(|tag| text(tag, MAX_PRESET_TAG)).collect(),
        }
        .cleaned();
        details.tags.truncate(MAX_PRESET_TAGS);
        details
    }

    /// Puts the details into a preset file's JSON, leaving out the empty ones.
    pub fn write(&self, file: &mut Map<String, Value>) {
        for (key, text) in [("author", &self.author), ("artist", &self.artist), ("description", &self.description)] {
            if text.is_empty() {
                file.remove(key);
            } else {
                file.insert(key.into(), Value::from(text.as_str()));
            }
        }
        if self.tags.is_empty() {
            file.remove("tags");
        } else {
            file.insert("tags".into(), Value::from(self.tags.clone()));
        }
    }
}

/// `text` on one line, without the characters that show nothing or turn its direction, so what a
/// preset says is what is seen.
fn plain_text(text: &str) -> String {
    let shown: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| !c.is_control() && !is_hidden(c))
        .collect();
    shown.trim().to_owned()
}

/// Characters that have no shape of their own: zero-width ones, direction marks, variation
/// selectors and tag characters.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
#[path = "preset_details_tests.rs"]
mod tests;

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Menu artwork. Reuse the edit tools and draw the remaining symbols on a 16-unit grid.

macro_rules! path {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

pub const CUT: &str = include_str!("../../../../../assets/icons/piano-roll/cut.svg");
pub const COPY: &str = include_str!("../../../../../assets/icons/piano-roll/copy.svg");
pub const PASTE: &str = include_str!("../../../../../assets/icons/piano-roll/paste.svg");
pub const DUPLICATE: &str = include_str!("../../../../../assets/icons/piano-roll/duplicate.svg");
pub const MUTE: &str = include_str!("../../../../../assets/icons/piano-roll/mute.svg");
pub const ERASE: &str = include_str!("../../../../../assets/icons/piano-roll/erase.svg");
pub const QUANTIZE: &str = path!("M2 8H11 M7 4L11 8 7 12 M14 2V14");
pub const SETTINGS: &str = path!("M2 5H5 M9 5H14 M2 11H8 M12 11H14 M5 3V7H9V3Z M8 9V13H12V9Z");
pub const CHOP: &str = path!("M1 5H15V11H1Z M5.5 5V11 M10.5 5V11");
pub const SPLIT: &str = path!("M5 5H1V11H5 M11 5H15V11H11 M8 2V14");
pub const JOIN: &str = path!("M5 5H1V11H5 M11 5H15V11H11 M4 8H12");
pub const DELETE: &str = path!("M2 4H14 M6 4V2H10V4 M4 4L5 14H11L12 4 M8 7V11");
pub const INVERT: &str = path!("M2 6V2H6 M10 2H14V6 M14 10V14H10 M6 14H2V10 M5 5H11V11H5Z M5 11L11 5");
pub const REVERSE: &str = path!("M1 5H14 M5 2L1 5 5 8 M15 11H2 M11 8L15 11 11 14");
pub const LOOP: &str = path!("M11 1L14 4 11 7 M14 4H5Q2 4 2 7V9 M5 15L2 12 5 9 M2 12H11Q14 12 14 9V7");
pub const START: &str = path!("M3 14V2L13 5 3 8");
pub const LOOP_START: &str = path!("M3 14V2 M6 5H11Q14 5 14 8T11 11H6 M8 9L6 11 8 13");
pub const FIT: &str = path!("M1 3V13 M15 3V13 M4 8H12 M6 6L4 8 6 10 M10 6L12 8 10 10");
pub const CROP: &str = path!("M4 1V12H15 M1 4H12V15");
pub const ORIGIN: &str = path!("M2 2V14 M6 10V5L14 3V8 M6 10H4V12H6Z M14 8H12V10H14Z");
pub const EXPRESSION: &str = path!("M1 12C6 12 5 3 9 3S11 9 15 9");
pub const NARROW: &str = path!("M1 8H6L3 5 M6 8L3 11 M15 8H10L13 5 M10 8L13 11");
pub const WIDEN: &str = path!("M6 8H1L4 5 M1 8L4 11 M10 8H15L12 5 M15 8L12 11");
pub const ADD: &str = path!("M2 8H14 M8 2V14");
pub const MIDI: &str = path!("M1 3H15V13H1Z M5 3V8 M8 3V8 M11 3V8");
pub const LANES: &str = path!("M1 3H15 M1 8H11 M1 13H13");
pub const UNCHECKED: &str = path!("M2 2H14V14H2Z");
pub const CHECKED: &str = path!("M2 2H14V14H2Z M5 8L7 10 11 6");
pub const LINK: &str = path!("M7 5L9 3Q13 0 15 5L14 8 11 10 M5 6L2 9Q0 14 5 14L9 11 M6 10L10 6");
pub const UNLINK: &str = path!("M8 4L10 2Q15 0 14 6L12 8 M4 8L2 10Q0 15 6 14L8 12 M2 2L14 14");
pub const LINKED_COPY: &str = path!("M2 9V2H9 M5 11V5H12 M8 13L10 11 M12 9L14 7 M10 11L12 9");
pub const TARGETS: &str = path!("M1 4H4 M6 4H9 M11 4H15 M1 12H5L11 4");
pub const BENDS: &str = path!("M1 11H5L11 5H15 M1 14H6L12 8H15");
pub const UNMUTE: &str = path!("M2 6H5L9 3V13L5 10H2Z M11 6Q13 8 11 10 M13 4Q17 8 13 12");

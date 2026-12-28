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
pub const RENAME: &str = path!("M3 13L4 9.5L11 2.5L13.5 5L6.5 12Z M9.2 4.3L11.7 6.8");
pub const COLOR: &str = path!("M8 1.5C11 5.5 13 7.5 13 10A5 5 0 0 1 3 10C3 7.5 5 5.5 8 1.5Z");
pub const GROUP: &str = path!("M5 2H2V14H5 M7 4.5H14 M7 8H14 M7 11.5H14");
pub const UNGROUP: &str = path!("M5 2H2V4.5 M2 11.5V14H5 M7 4.5H14 M7 8H14 M7 11.5H14");
pub const INDENT: &str = path!("M1 2.5H15 M8 8H15 M1 13.5H15 M1.5 5.5L4.5 8 1.5 10.5Z");
pub const OUTDENT: &str = path!("M1 2.5H15 M8 8H15 M1 13.5H15 M4.5 5.5L1.5 8 4.5 10.5Z");
pub const FOLDER: &str = path!("M1 13V3H6L8 5H15V13Z");
pub const FOLDER_ADD: &str = path!("M1 13V3H6L8 5H15V13Z M5.5 9H10.5 M8 6.8V11.2");
pub const FOLDER_OPEN: &str = path!("M1 13V3H6L8 5H13V7 M1 13L4 7H15L12 13Z");
pub const FREEZE: &str = path!("M8 1V15 M2 4.5L14 11.5 M14 4.5L2 11.5");
pub const UNFREEZE: &str = path!(
    "M11 8A3 3 0 1 1 5 8A3 3 0 1 1 11 8Z M8 1V2 M8 14V15 M1 8H2 M14 8H15 M3 3L3.7 3.7 M12.3 12.3L13 13 M13 3L12.3 3.7 M3.7 12.3L3 13"
);
pub const INPUT: &str = path!("M8 2H14V14H8 M1 8H10 M7 5L10 8 7 11");
pub const OUTPUT: &str = path!("M8 2H2V14H8 M6 8H15 M12 5L15 8 12 11");
pub const SEND: &str = path!("M1 13H4Q8 13 8 8.5T12 4H15 M12 1L15 4 12 7");
pub const BUS: &str = path!("M1 3H3Q7 3 7 8 M1 13H3Q7 13 7 8 M1 8H15 M12 5L15 8 12 11");
pub const KEY: &str = path!("M6.5 8A2.7 2.7 0 1 1 1.1 8A2.7 2.7 0 1 1 6.5 8Z M6.5 8H15V11 M11.5 8V10.5");
pub const AUDIO: &str = path!("M1.5 7V9 M4.75 4V12 M8 2V14 M11.25 5V11 M14.5 7V9");
pub const FX: &str = path!("M8 1L9.8 6.2 15 8 9.8 9.8 8 15 6.2 9.8 1 8 6.2 6.2Z");
pub const DEVICES: &str = path!("M1 3H7V13H1Z M9 3H15V13H9Z M3 10H5 M11 10H13");
pub const SAVE: &str = path!("M2 2H11L14 5V14H2Z M5 2V6H10V2 M5 14V9.5H11V14");
pub const CODE: &str = path!("M5 4L1 8 5 12 M11 4L15 8 11 12");
pub const BRANCH: &str = path!("M4 2V14 M4 10H8Q12 10 12 6V2");
pub const PIN: &str = path!("M5 2H11 M6 2V7L3.5 10H12.5L10 7V2 M8 10V15");
pub const UNPIN: &str = path!("M5 2H11 M6 2V7L3.5 10H12.5L10 7V2 M8 10V15 M1.5 3L14.5 13");
pub const TAG: &str = path!("M2 2H8L14.5 8.5 8.5 14.5 2 8Z M5 5H5.01");
pub const REFRESH: &str = path!("M13.5 8A5.5 5.5 0 1 1 11.5 3.8 M11.8 1V4.2H8.6");
pub const UP: &str = path!("M8 14V3 M3.5 7.5L8 3 12.5 7.5");
pub const DOWN: &str = path!("M8 2V13 M3.5 8.5L8 13 12.5 8.5");
pub const LEFT: &str = path!("M14 8H3 M7.5 3.5L3 8 7.5 12.5");
pub const RIGHT: &str = path!("M2 8H13 M8.5 3.5L13 8 8.5 12.5");
pub const EXPAND: &str = path!("M3 6L8 11 13 6");
pub const COLLAPSE: &str = path!("M3 10L8 5 13 10");
pub const ACCEPT: &str = path!("M2 8.5L6 12.5 14 4");
pub const CLOSE: &str = path!("M3 3L13 13 M13 3L3 13");
pub const FIND: &str = path!("M11 6.5A4.5 4.5 0 1 1 2 6.5A4.5 4.5 0 1 1 11 6.5Z M9.8 9.8L14.5 14.5");
pub const ZOOM_IN: &str =
    path!("M11 6.5A4.5 4.5 0 1 1 2 6.5A4.5 4.5 0 1 1 11 6.5Z M9.8 9.8L14.5 14.5 M4.7 6.5H8.3 M6.5 4.7V8.3");
pub const ZOOM_OUT: &str = path!("M11 6.5A4.5 4.5 0 1 1 2 6.5A4.5 4.5 0 1 1 11 6.5Z M9.8 9.8L14.5 14.5 M4.7 6.5H8.3");
pub const LOOP_END: &str = path!("M13 14V2 M10 5H5Q2 5 2 8T5 11H10 M8 9L10 11 8 13");
pub const METER: &str = path!("M1 3V13 M15 3V13 M1 8H15 M5.7 6V10 M10.3 6V10");
pub const INSERT_TIME: &str = path!("M1 2V14 M15 2V14 M8 5V11 M5 8H11");
pub const METRONOME: &str = path!("M5.5 2H10.5L13 14H3Z M8 11L13.5 3");
pub const PANEL_LEFT: &str = path!("M1 2H15V14H1Z M5.5 2V14");
pub const PANEL_RIGHT: &str = path!("M1 2H15V14H1Z M10.5 2V14");
pub const PANEL_BOTTOM: &str = path!("M1 2H15V14H1Z M1 9.5H15");
pub const WINDOW: &str = path!("M1 2H15V14H1Z M1 5.5H15");
pub const RESET: &str = path!("M2.5 1.5V5.5H6.5 M2.9 5.5A5.5 5.5 0 1 1 2.5 9.5");
pub const UNDO: &str = path!("M5 2L2 5 5 8 M2 5H10A4 4 0 0 1 10 13H6");
pub const REDO: &str = path!("M11 2L14 5 11 8 M14 5H6A4 4 0 0 0 6 13H10");
pub const POINT: &str = path!("M1 14L5.6 8.9 M8.9 5.6L14 2 M9.2 7.2A2 2 0 1 1 5.2 7.2A2 2 0 1 1 9.2 7.2Z");
pub const LINE: &str = path!("M2 13L14 3");
pub const GRID: &str = path!("M2 2H14V14H2Z M6 2V14 M10 2V14 M2 6H14 M2 10H14");
pub const PLAY: &str = path!("M4 2L13 8 4 14Z");
pub const POWER: &str = path!("M8 1.5V7.5 M4.5 3.8A5.5 5.5 0 1 0 11.5 3.8");
pub const POWER_OFF: &str = path!("M8 1.5V7.5 M4.5 3.8A5.5 5.5 0 1 0 11.5 3.8 M1.5 1.5L14.5 14.5");
pub const STAR: &str = path!("M8 1.5L10 6 14.8 6.5 11.2 9.7 12.2 14.4 8 12 3.8 14.4 4.8 9.7 1.2 6.5 6 6Z");
pub const PROCESS: &str = path!(
    "M4 4H12V12H4Z M6.5 1.5V4 M9.5 1.5V4 M6.5 12V14.5 M9.5 12V14.5 M1.5 6.5H4 M1.5 9.5H4 M12 6.5H14.5 M12 9.5H14.5"
);
pub const EXPORT: &str = path!("M8 10V1.5 M4.5 5L8 1.5 11.5 5 M2 10V14H14V10");
pub const IMPORT: &str = path!("M8 1.5V10 M4.5 6.5L8 10 11.5 6.5 M2 10V14H14V10");
pub const INFO: &str = path!("M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8Z M8 7.5V11 M8 5H8.01");
pub const WARNING: &str = path!("M8 2L15 14H1Z M8 6.5V10 M8 12H8.01");
pub const IMAGE: &str = path!("M1 3H15V13H1Z M1 11L5 7 9 11 11 9 15 13 M11.5 6H11.51");
pub const VELOCITY: &str = path!("M2 14V10 M6 14V7 M10 14V4 M14 14V2");
pub const CHOKE: &str = path!("M2 3H9 M2 8H9 M2 13H9 M9 3L13 8 9 13 M12 8H15");
pub const OVERLAP: &str = path!("M1 4H10V8H1Z M6 8V12H15V8H10");
pub const WARP: &str = path!("M8 6V14 M4.5 2H11.5L8 6Z M1 10H5 M11 10H15");
pub const SPLIT_BAND: &str = path!("M1 8H5L9 3H15 M5 8L9 13H15");
pub const NEW_FILE: &str = path!("M3 1.5H10L13 4.5V14.5H3Z M10 1.5V4.5H13");
pub const CLOCK: &str = path!("M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8Z M8 4.5V8L10.5 9.5");
pub const MIXER: &str = path!("M3 2V14 M8 2V14 M13 2V14 M1 10H5 M6 5H10 M11 9H15");
pub const MAP: &str = path!("M2 4H4 M9 2H11 M6 7H8 M12 7H14 M2 11H4 M9 12H11 M5 14H6");

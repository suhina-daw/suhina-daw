// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Key centers and phase-matched loop returns in the embedded mono WAV files.
//! See `../../recordings/README.md` for provenance and preparation.

use super::{Region, Take};

macro_rules! take {
    ($file:literal, $start:literal) => {{
        const WAV: &[u8; super::HEADER + 76_800 * 2] = include_bytes!(concat!("../../recordings/", $file));
        const _: () = assert!($start < 76_800);
        Take { wav: WAV, loop_start: Some($start) }
    }};
    ($file:literal) => {{
        const WAV: &[u8; super::HEADER + 19_200 * 2] = include_bytes!(concat!("../../recordings/", $file));
        Take { wav: WAV, loop_start: None }
    }};
}

pub(super) static VIOLIN: &[Region] = &[
    Region { key: 55, takes: [take!("LLVln_ArcoVib_G3_p.wav", 27075), take!("LLVln_ArcoVib_G3_f.wav", 22713)] },
    Region { key: 57, takes: [take!("LLVln_ArcoVib_A3_p.wav", 27280), take!("LLVln_ArcoVib_A3_f.wav", 27181)] },
    Region { key: 60, takes: [take!("LLVln_ArcoVib_C4_p.wav", 28489), take!("LLVln_ArcoVib_C4_f.wav", 27888)] },
    Region { key: 64, takes: [take!("LLVln_ArcoVib_E4_p.wav", 25103), take!("LLVln_ArcoVib_E4_f.wav", 23032)] },
    Region { key: 67, takes: [take!("LLVln_ArcoVib_G4_p.wav", 27491), take!("LLVln_ArcoVib_G4_f.wav", 24440)] },
    Region { key: 69, takes: [take!("LLVln_ArcoVib_A4_p.wav", 24815), take!("LLVln_ArcoVib_A4_f.wav", 27870)] },
    Region { key: 72, takes: [take!("LLVln_ArcoVib_C5_p.wav", 28562), take!("LLVln_ArcoVib_C5_f.wav", 28270)] },
    Region { key: 76, takes: [take!("LLVln_ArcoVib_E5_p.wav", 28587), take!("LLVln_ArcoVib_E5_f.wav", 27074)] },
    Region { key: 79, takes: [take!("LLVln_ArcoVib_G5_p.wav", 27164), take!("LLVln_ArcoVib_G5_f.wav", 27685)] },
    Region { key: 81, takes: [take!("LLVln_ArcoVib_A5_p.wav", 28457), take!("LLVln_ArcoVib_A5_f.wav", 23339)] },
    Region { key: 84, takes: [take!("LLVln_ArcoVib_C6_p.wav", 28435), take!("LLVln_ArcoVib_C6_f.wav", 27457)] },
    Region { key: 88, takes: [take!("LLVln_ArcoVib_E6_p.wav", 24408), take!("LLVln_ArcoVib_E6_f.wav", 23844)] },
    Region { key: 91, takes: [take!("LLVln_ArcoVib_G6_p.wav", 26247), take!("LLVln_ArcoVib_G6_f.wav", 25836)] },
    Region { key: 93, takes: [take!("LLVln_ArcoVib_A6_p.wav", 28445), take!("LLVln_ArcoVib_A6_f.wav", 28598)] },
    Region { key: 96, takes: [take!("LLVln_ArcoVib_C7_p.wav", 27998), take!("LLVln_ArcoVib_C7_f.wav", 24663)] },
];

pub(super) static VIOLA: &[Region] = &[
    Region {
        key: 48,
        takes: [take!("ViolaEns_susvib_C2_v1_1.wav", 28546), take!("ViolaEns_susvib_C2_v2_1.wav", 23372)],
    },
    Region {
        key: 50,
        takes: [take!("ViolaEns_susvib_D2_v1_1.wav", 28552), take!("ViolaEns_susvib_D2_v2_1.wav", 25327)],
    },
    Region {
        key: 52,
        takes: [take!("ViolaEns_susvib_E2_v1_1.wav", 22790), take!("ViolaEns_susvib_E2_v2_1.wav", 26728)],
    },
    Region {
        key: 55,
        takes: [take!("ViolaEns_susvib_G2_v1_1.wav", 22724), take!("ViolaEns_susvib_G2_v2_1.wav", 22627)],
    },
    Region {
        key: 59,
        takes: [take!("ViolaEns_susvib_B2_v1_1.wav", 28543), take!("ViolaEns_susvib_B2_v2_1.wav", 28399)],
    },
    Region {
        key: 62,
        takes: [take!("ViolaEns_susvib_D3_v1_1.wav", 25766), take!("ViolaEns_susvib_D3_v2_1.wav", 24561)],
    },
    Region {
        key: 65,
        takes: [take!("ViolaEns_susvib_F3_v1_1.wav", 28594), take!("ViolaEns_susvib_F3_v2_1.wav", 28512)],
    },
    Region {
        key: 69,
        takes: [take!("ViolaEns_susvib_A3_v1_1.wav", 28565), take!("ViolaEns_susvib_A3_v2_1.wav", 28554)],
    },
    Region {
        key: 72,
        takes: [take!("ViolaEns_susvib_C4_v1_1.wav", 22655), take!("ViolaEns_susvib_C4_v2_1.wav", 27528)],
    },
    Region {
        key: 76,
        takes: [take!("ViolaEns_susvib_E4_v1_1.wav", 26531), take!("ViolaEns_susvib_E4_v2_1.wav", 25811)],
    },
    Region {
        key: 79,
        takes: [take!("ViolaEns_susvib_G4_v1_1.wav", 24797), take!("ViolaEns_susvib_G4_v2_1.wav", 26786)],
    },
    Region {
        key: 83,
        takes: [take!("ViolaEns_susvib_B4_v1_1.wav", 22623), take!("ViolaEns_susvib_B4_v2_1.wav", 27639)],
    },
    Region {
        key: 86,
        takes: [take!("ViolaEns_susvib_D5_v1_1.wav", 23009), take!("ViolaEns_susvib_D5_v2_1.wav", 22604)],
    },
];

pub(super) static CELLO: &[Region] = &[
    Region { key: 36, takes: [take!("susvib_C1_v1_1.wav", 22806), take!("susvib_C1_v3_1.wav", 28488)] },
    Region { key: 40, takes: [take!("susvib_E1_v1_1.wav", 23452), take!("susvib_E1_v3_1.wav", 26132)] },
    Region { key: 43, takes: [take!("susvib_G1_v1_1.wav", 22823), take!("susvib_G1_v3_1.wav", 25192)] },
    Region { key: 47, takes: [take!("susvib_B1_v1_1.wav", 24747), take!("susvib_B1_v3_1.wav", 28286)] },
    Region { key: 50, takes: [take!("susvib_D2_v1_1.wav", 22648), take!("susvib_D2_v3_1.wav", 27704)] },
    Region { key: 53, takes: [take!("susvib_F2_v1_1.wav", 28118), take!("susvib_F2_v3_1.wav", 24045)] },
    Region { key: 57, takes: [take!("susvib_A2_v1_1.wav", 25610), take!("susvib_A2_v3_1.wav", 28296)] },
    Region { key: 60, takes: [take!("susvib_C3_v1_1.wav", 26874), take!("susvib_C3_v3_1.wav", 22606)] },
    Region { key: 64, takes: [take!("susvib_E3_v1_1.wav", 22677), take!("susvib_E3_v3_1.wav", 24442)] },
    Region { key: 67, takes: [take!("susvib_G3_v1_1.wav", 28183), take!("susvib_G3_v3_1.wav", 26174)] },
    Region { key: 71, takes: [take!("susvib_B3_v1_1.wav", 24838), take!("susvib_B3_v3_1.wav", 23902)] },
    Region { key: 74, takes: [take!("susvib_D4_v1_1.wav", 26538), take!("susvib_D4_v3_1.wav", 22895)] },
    Region { key: 77, takes: [take!("susvib_F4_v1_1.wav", 22615), take!("susvib_F4_v3_1.wav", 27396)] },
];

pub(super) static BASS: &[Region] = &[
    Region {
        key: 30,
        takes: [take!("BKCtbss_SusVib_F#0_v1_rr1.wav", 24220), take!("BKCtbss_SusVib_F#0_v3_rr1.wav", 24225)],
    },
    Region {
        key: 31,
        takes: [take!("BKCtbss_SusVib_G0_v1_rr1.wav", 28437), take!("BKCtbss_SusVib_G0_v3_rr1.wav", 26365)],
    },
    Region {
        key: 34,
        takes: [take!("BKCtbss_SusVib_A#0_v1_rr1.wav", 28478), take!("BKCtbss_SusVib_A#0_v3_rr1.wav", 22974)],
    },
    Region {
        key: 36,
        takes: [take!("BKCtbss_SusVib_C1_v1_rr1.wav", 25907), take!("BKCtbss_SusVib_C1_v3_rr1.wav", 28374)],
    },
    Region {
        key: 38,
        takes: [take!("BKCtbss_SusVib_D1_v1_rr1.wav", 27102), take!("BKCtbss_SusVib_D1_v3_rr1.wav", 25367)],
    },
    Region {
        key: 40,
        takes: [take!("BKCtbss_SusVib_E1_v1_rr1.wav", 24380), take!("BKCtbss_SusVib_E1_v3_rr1.wav", 25169)],
    },
    Region {
        key: 42,
        takes: [take!("BKCtbss_SusVib_F#1_v1_rr1.wav", 26954), take!("BKCtbss_SusVib_F#1_v3_rr1.wav", 26996)],
    },
    Region {
        key: 44,
        takes: [take!("BKCtbss_SusVib_G#1_v1_rr1.wav", 28105), take!("BKCtbss_SusVib_G#1_v3_rr1.wav", 28486)],
    },
    Region {
        key: 45,
        takes: [take!("BKCtbss_SusVib_A1_v1_rr1.wav", 22688), take!("BKCtbss_SusVib_A1_v3_rr1.wav", 28523)],
    },
    Region {
        key: 49,
        takes: [take!("BKCtbss_SusVib_C#2_v1_rr1.wav", 22998), take!("BKCtbss_SusVib_C#2_v3_rr1.wav", 26463)],
    },
    Region {
        key: 52,
        takes: [take!("BKCtbss_SusVib_E2_v1_rr1.wav", 24378), take!("BKCtbss_SusVib_E2_v3_rr1.wav", 23012)],
    },
    Region {
        key: 56,
        takes: [take!("BKCtbss_SusVib_G#2_v1_rr1.wav", 27332), take!("BKCtbss_SusVib_G#2_v3_rr1.wav", 27330)],
    },
    Region {
        key: 59,
        takes: [take!("BKCtbss_SusVib_B2_v1_rr1.wav", 26917), take!("BKCtbss_SusVib_B2_v3_rr1.wav", 26853)],
    },
];

pub(super) static VIOLIN_SHORT: &[Region] = &[
    Region { key: 55, takes: [take!("VlnEns_Spic_G2_v2_rr1.wav"), take!("VlnEns_Spic_G2_v2_rr2.wav")] },
    Region { key: 57, takes: [take!("VlnEns_Spic_A2_v2_rr1.wav"), take!("VlnEns_Spic_A2_v2_rr2.wav")] },
    Region { key: 59, takes: [take!("VlnEns_Spic_B2_v2_rr1.wav"), take!("VlnEns_Spic_B2_v2_rr2.wav")] },
    Region { key: 62, takes: [take!("VlnEns_Spic_D3_v2_rr1.wav"), take!("VlnEns_Spic_D3_v2_rr2.wav")] },
    Region { key: 66, takes: [take!("VlnEns_Spic_F#3_v2_rr1.wav"), take!("VlnEns_Spic_F#3_v2_rr2.wav")] },
    Region { key: 69, takes: [take!("VlnEns_Spic_A3_v2_rr1.wav"), take!("VlnEns_Spic_A3_v2_rr2.wav")] },
    Region { key: 72, takes: [take!("VlnEns_Spic_C4_v2_rr1.wav"), take!("VlnEns_Spic_C4_v2_rr2.wav")] },
    Region { key: 76, takes: [take!("VlnEns_Spic_E4_v2_rr1.wav"), take!("VlnEns_Spic_E4_v2_rr2.wav")] },
    Region { key: 79, takes: [take!("VlnEns_Spic_G4_v2_rr1.wav"), take!("VlnEns_Spic_G4_v2_rr2.wav")] },
    Region { key: 83, takes: [take!("VlnEns_Spic_B4_v2_rr1.wav"), take!("VlnEns_Spic_B4_v2_rr2.wav")] },
    Region { key: 86, takes: [take!("VlnEns_Spic_D5_v2_rr1.wav"), take!("VlnEns_Spic_D5_v2_rr2.wav")] },
    Region { key: 88, takes: [take!("LLVln_spic_E5_v2_rr1.wav"), take!("LLVln_spic_E5_v2_rr2.wav")] },
    Region { key: 91, takes: [take!("LLVln_spic_G5_v2_rr1.wav"), take!("LLVln_spic_G5_v2_rr2.wav")] },
    Region { key: 93, takes: [take!("LLVln_spic_A5_v2_rr1.wav"), take!("LLVln_spic_A5_v2_rr2.wav")] },
    Region { key: 96, takes: [take!("LLVln_spic_C6_v2_rr1.wav"), take!("LLVln_spic_C6_v2_rr2.wav")] },
];

pub(super) static VIOLA_SHORT: &[Region] = &[
    Region { key: 48, takes: [take!("Violas_spic_C2_v2_rr1.wav"), take!("Violas_spic_C2_v2_rr2.wav")] },
    Region { key: 52, takes: [take!("Violas_spic_E2_v2_rr1.wav"), take!("Violas_spic_E2_v2_rr2.wav")] },
    Region { key: 55, takes: [take!("Violas_spic_G2_v2_rr1.wav"), take!("Violas_spic_G2_v2_rr2.wav")] },
    Region { key: 59, takes: [take!("Violas_spic_B2_v2_rr1.wav"), take!("Violas_spic_B2_v2_rr2.wav")] },
    Region { key: 62, takes: [take!("Violas_spic_D3_v2_rr1.wav"), take!("Violas_spic_D3_v2_rr2.wav")] },
    Region { key: 65, takes: [take!("Violas_spic_F3_v2_rr1.wav"), take!("Violas_spic_F3_v2_rr2.wav")] },
    Region { key: 69, takes: [take!("Violas_spic_A3_v2_rr1.wav"), take!("Violas_spic_A3_v2_rr2.wav")] },
    Region { key: 72, takes: [take!("Violas_spic_C4_v2_rr1.wav"), take!("Violas_spic_C4_v2_rr2.wav")] },
    Region { key: 76, takes: [take!("Violas_spic_E4_v2_rr1.wav"), take!("Violas_spic_E4_v2_rr2.wav")] },
    Region { key: 79, takes: [take!("Violas_spic_G4_v2_rr1.wav"), take!("Violas_spic_G4_v2_rr2.wav")] },
    Region { key: 83, takes: [take!("Violas_spic_B4_v2_rr1.wav"), take!("Violas_spic_B4_v2_rr2.wav")] },
    Region { key: 86, takes: [take!("Violas_spic_D5_v2_rr1.wav"), take!("Violas_spic_D5_v2_rr2.wav")] },
];

pub(super) static CELLO_SHORT: &[Region] = &[
    Region { key: 36, takes: [take!("spic_C1_v2_RR1.wav"), take!("spic_C1_v2_RR2.wav")] },
    Region { key: 40, takes: [take!("spic_E1_v2_RR1.wav"), take!("spic_E1_v2_RR2.wav")] },
    Region { key: 43, takes: [take!("spic_G1_v2_RR1.wav"), take!("spic_G1_v2_RR2.wav")] },
    Region { key: 47, takes: [take!("spic_B1_v2_RR1.wav"), take!("spic_B1_v2_RR2.wav")] },
    Region { key: 50, takes: [take!("spic_D2_v2_RR1.wav"), take!("spic_D2_v2_RR2.wav")] },
    Region { key: 53, takes: [take!("spic_F2_v2_RR1.wav"), take!("spic_F2_v2_RR2.wav")] },
    Region { key: 57, takes: [take!("spic_A2_v2_RR1.wav"), take!("spic_A2_v2_RR2.wav")] },
    Region { key: 60, takes: [take!("spic_C3_v2_RR1.wav"), take!("spic_C3_v2_RR2.wav")] },
    Region { key: 64, takes: [take!("spic_E3_v2_RR1.wav"), take!("spic_E3_v2_RR2.wav")] },
    Region { key: 67, takes: [take!("spic_G3_v2_RR1.wav"), take!("spic_G3_v2_RR2.wav")] },
    Region { key: 71, takes: [take!("spic_B3_v2_RR1.wav"), take!("spic_B3_v2_RR2.wav")] },
    Region { key: 74, takes: [take!("spic_D4_v2_RR1.wav"), take!("spic_D4_v2_RR2.wav")] },
    Region { key: 77, takes: [take!("spic_F4_v2_RR1.wav"), take!("spic_F4_v2_RR2.wav")] },
];

pub(super) static BASS_SHORT: &[Region] = &[
    Region { key: 28, takes: [take!("BKCtbss_Spic_E0_v1_rr1.wav"), take!("BKCtbss_Spic_E0_v1_rr2.wav")] },
    Region { key: 30, takes: [take!("BKCtbss_Spic_F#0_v1_rr1.wav"), take!("BKCtbss_Spic_F#0_v1_rr2.wav")] },
    Region { key: 31, takes: [take!("BKCtbss_Spic_G0_v1_rr1.wav"), take!("BKCtbss_Spic_G0_v1_rr2.wav")] },
    Region { key: 34, takes: [take!("BKCtbss_Spic_A#0_v1_rr1.wav"), take!("BKCtbss_Spic_A#0_v1_rr2.wav")] },
    Region { key: 36, takes: [take!("BKCtbss_Spic_C1_v1_rr1.wav"), take!("BKCtbss_Spic_C1_v1_rr2.wav")] },
    Region { key: 38, takes: [take!("BKCtbss_Spic_D1_v1_rr1.wav"), take!("BKCtbss_Spic_D1_v1_rr2.wav")] },
    Region { key: 40, takes: [take!("BKCtbss_Spic_E1_v1_rr1.wav"), take!("BKCtbss_Spic_E1_v1_rr2.wav")] },
    Region { key: 42, takes: [take!("BKCtbss_Spic_F#1_v1_rr1.wav"), take!("BKCtbss_Spic_F#1_v1_rr2.wav")] },
    Region { key: 44, takes: [take!("BKCtbss_Spic_G#1_v1_rr1.wav"), take!("BKCtbss_Spic_G#1_v1_rr2.wav")] },
    Region { key: 45, takes: [take!("BKCtbss_Spic_A1_v1_rr1.wav"), take!("BKCtbss_Spic_A1_v1_rr2.wav")] },
    Region { key: 49, takes: [take!("BKCtbss_Spic_C#2_v1_rr1.wav"), take!("BKCtbss_Spic_C#2_v1_rr2.wav")] },
    Region { key: 52, takes: [take!("BKCtbss_Spic_E2_v1_rr1.wav"), take!("BKCtbss_Spic_E2_v1_rr2.wav")] },
    Region { key: 56, takes: [take!("BKCtbss_Spic_G#2_v1_rr1.wav"), take!("BKCtbss_Spic_G#2_v1_rr2.wav")] },
    Region { key: 59, takes: [take!("BKCtbss_Spic_B2_v1_rr1.wav"), take!("BKCtbss_Spic_B2_v1_rr2.wav")] },
];

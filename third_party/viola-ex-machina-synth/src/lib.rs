// Copyright 2026 by Peter Eastman
//
// This file is part of Viola Ex Machina.
//
// Viola Ex Machina is free software: you can redistribute it and/or modify it under the terms
// of the GNU Lesser General Public License as published by the Free Software Foundation, either
// version 2.1 of the License, or (at your option) any later version.
//
// Viola Ex Machina is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
// without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See
// the GNU Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public License along with Viola Ex Machina.
// If not, see <https://www.gnu.org/licenses/>.
// Modified by Suhina contributors on 2026-12-25; see ../VENDORED.md for the change list.

pub mod director;
pub mod filter;
pub mod instrument;
pub mod random;
pub mod resampler;
pub mod reverb;

pub const SAMPLE_RATE: i32 = 48000;

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum InstrumentType {
    Violin,
    Viola,
    Cello,
    Bass,
}

impl InstrumentType {
    pub fn lowest_note(&self) -> i32 {
        match self {
            InstrumentType::Violin => 55,
            InstrumentType::Viola => 48,
            InstrumentType::Cello => 36,
            InstrumentType::Bass => 24,
        }
    }

    pub fn highest_note(&self) -> i32 {
        match self {
            InstrumentType::Violin => 96,
            InstrumentType::Viola => 88,
            InstrumentType::Cello => 79,
            InstrumentType::Bass => 67,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Articulation {
    Arco,
    Marcato,
    Glissando,
    Spiccato,
    Pizzicato,
    ColLegno,
    Tremolo,
}

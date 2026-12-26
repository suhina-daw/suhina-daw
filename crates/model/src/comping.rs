// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which take a clip on a track was comped from (#989). A part comped onto the track plays its
//! take's content from the same place, so it is found by its content and by where in it each
//! beat lands: the passes of an audio take are clips of one file at different offsets, and each
//! MIDI pass has a content of its own. No id is stored; a clip that is trimmed keeps its take, as
//! its offset moves with its start.

use crate::{Clip, FadeCurve, FadeShape, Project, TakeLane, TrackId};

/// How far apart, in beats, two clips' alignments with their content may be and still be one.
const ALIGNED: f64 = 1e-6;

impl TakeLane {
    /// The number in its name, "Take 3" giving 3.
    pub fn name_number(&self) -> Option<usize> {
        self.name.strip_prefix("Take ")?.trim().parse().ok().filter(|n| *n >= 1)
    }
}

impl Project {
    /// How long the crossfade at a cut between parts of two takes is, in milliseconds, while
    /// neither part has a fade of its own there.
    pub const COMP_CROSSFADE_MS: f64 = 10.0;

    /// How long the crossfade at the cut between parts `left` and `right` is, in beats at `bpm`:
    /// the longer of the fades they have there, or the default.
    pub fn comp_crossfade_beats(left: &Clip, right: &Clip, bpm: f64) -> f64 {
        let own = left.fade_out.max(right.fade_in);
        if own > 0.0 { own } else { Self::COMP_CROSSFADE_MS * bpm / 60_000.0 }
    }

    /// How both fades of the crossfade after part `left` rise: equal power, bent as the part's
    /// equal-power fade at the cut is, which is where `take.setCrossfade` keeps the bend.
    pub fn comp_crossfade_curve(left: &Clip) -> FadeCurve {
        let own = left.fade_out_curve;
        FadeCurve {
            shape: FadeShape::EqualPower,
            curve: if own.shape == FadeShape::EqualPower { own.curve } else { 0.0 },
        }
    }

    /// The number take `index` of `arrangement.takes` goes by on its track, as its lane shows and
    /// the take commands name it: the one in its name, which stays its own after others are
    /// deleted; a take named otherwise goes by its place among its track's takes named otherwise.
    pub fn take_number(&self, index: usize) -> Option<usize> {
        let take = self.arrangement.takes.get(index)?;
        take.name_number().or_else(|| {
            let same = |t: &&TakeLane| t.track == take.track && t.name_number().is_none();
            Some(self.arrangement.takes.iter().take(index + 1).filter(same).count())
        })
    }

    /// Whether a take of `track` has a piece in `[from, to)`. Clips placed there replace what they
    /// cover even where stacking is allowed, so the comp stays one line of clips (#989).
    pub fn takes_cover(&self, track: TrackId, from: f64, to: f64) -> bool {
        self.arrangement
            .takes
            .iter()
            .filter(|t| t.track == track)
            .flat_map(|t| &t.clips)
            .any(|c| c.start < to && from < c.start + c.length)
    }

    /// [`Project::takes_cover`] for the track of arrangement lane `lane`.
    pub fn lane_takes_cover(&self, lane: usize, from: f64, to: f64) -> bool {
        self.arrangement.lanes.get(lane).and_then(|l| l.track).is_some_and(|t| self.takes_cover(t, from, to))
    }
    /// The index in `arrangement.takes` of the take of `track` that `clip` was comped from.
    pub fn comp_source(&self, track: TrackId, clip: &Clip) -> Option<usize> {
        self.comp_piece(track, clip).map(|(take, _)| take)
    }

    /// The take of `track` that `clip` was comped from and the piece of it (its index among the
    /// take's clips: a split take has several) the clip starts in.
    pub fn comp_piece(&self, track: TrackId, clip: &Clip) -> Option<(usize, usize)> {
        let end = clip.start + clip.length;
        let rate = content_rate(self, clip);
        let aligned = clip.offset - clip.start * rate;
        self.arrangement.takes.iter().enumerate().filter(|(_, take)| take.track == track).find_map(|(index, take)| {
            let matches = |t: &Clip| {
                let piece_rate = content_rate(self, t);
                t.content == clip.content
                    && (piece_rate - rate).abs() <= ALIGNED
                    && (t.offset - t.start * piece_rate - aligned).abs() < ALIGNED
                    && t.start < end
                    && clip.start < t.start + t.length
            };
            // The piece the clip starts in, else the first it overlaps.
            let piece = take
                .clips
                .iter()
                .position(|t| matches(t) && t.start <= clip.start + ALIGNED && clip.start < t.start + t.length)
                .or_else(|| take.clips.iter().position(matches))?;
            Some((index, piece))
        })
    }

    /// The spans (start, end in beats) of take `index` that are on its track's lane: the parts of
    /// it the comp plays.
    pub fn comp_used(&self, index: usize) -> Vec<(f64, f64)> {
        let Some(take) = self.arrangement.takes.get(index) else { return Vec::new() };
        let Some(lane) = self.arrangement.lanes.iter().find(|l| l.track == Some(take.track)) else {
            return Vec::new();
        };
        lane.clips
            .iter()
            .filter(|c| self.comp_source(take.track, c) == Some(index))
            .map(|c| (c.start, c.start + c.length))
            .collect()
    }
}

/// Content beats a clip moves through per song beat: a transposed, unwarped audio clip reads its
/// file faster or slower; every other content plays at the song's rate.
fn content_rate(p: &Project, clip: &Clip) -> f64 {
    let audio =
        p.content(clip.content).is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, crate::LaneData::Audio(_))));
    if !audio || clip.audio.warped {
        return 1.0;
    }
    let rate = 2f64.powf(clip.audio.transpose / 12.0);
    if rate.is_finite() && rate > 0.0 { rate } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use crate::{ArrangementLane, Clip, ClipAudio, ContentId, LaneId, Project, TakeLane, TrackId};

    #[test]
    fn a_comped_part_is_found_by_its_content_and_alignment() {
        let track = TrackId(1);
        let mut p = Project::default();
        let pass = |offset: f64| Clip { offset, ..Clip::new(ContentId(5), 0.0, 8.0) };
        p.arrangement.takes = vec![
            TakeLane { track, name: "Take 1".into(), clips: vec![pass(0.0)], color: None },
            TakeLane { track, name: "Take 2".into(), clips: vec![pass(8.0)], color: None },
        ];
        // Beats 2 to 4 of the second pass: the file from 10.
        let part = Clip { offset: 10.0, ..Clip::new(ContentId(5), 2.0, 2.0) };
        let other = Clip::new(ContentId(9), 4.0, 2.0);
        p.arrangement.lanes = vec![ArrangementLane {
            id: LaneId(1),
            name: String::new(),
            track: Some(track),
            clips: vec![part.clone(), other.clone()],
        }];
        assert_eq!(p.comp_source(track, &part), Some(1));
        assert_eq!(p.comp_source(track, &other), None);
        assert_eq!(p.comp_used(1), [(2.0, 4.0)]);
        assert!(p.comp_used(0).is_empty());
    }

    #[test]
    fn a_transposed_comp_is_found_by_its_rate_aware_alignment() {
        let track = TrackId(1);
        let audio = ClipAudio { warped: false, transpose: 12.0, ..Default::default() };
        let mut p = Project::default();
        p.contents.push(crate::ClipContent {
            id: ContentId(5),
            name: "Take".into(),
            length: 16.0,
            lanes: vec![crate::ContentLane {
                target: None,
                data: crate::LaneData::Audio(crate::AudioRegion::new("take.wav")),
            }]
            .into(),
            extensions: Default::default(),
            scale: None,
            linked: false,
        });
        p.arrangement.takes = vec![TakeLane {
            track,
            name: "Take 1".into(),
            clips: vec![Clip { audio: audio.clone(), ..Clip::new(ContentId(5), 0.0, 4.0) }],
            color: None,
        }];
        // At +12 the take reads two content beats per song beat: beat 2 starts at content 4.
        let part = Clip { offset: 4.0, audio, ..Clip::new(ContentId(5), 2.0, 2.0) };
        p.arrangement.lanes =
            vec![ArrangementLane { id: LaneId(1), name: String::new(), track: Some(track), clips: vec![part.clone()] }];
        assert_eq!(p.comp_source(track, &part), Some(0));
        assert_eq!(p.comp_used(0), [(2.0, 4.0)]);
    }
}

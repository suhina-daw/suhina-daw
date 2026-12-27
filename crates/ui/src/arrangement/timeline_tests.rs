// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::demo::demo_project;

#[test]
fn a_presentation_folder_is_foldable_without_audio_controls() {
    use suhina_engine::model::Track;
    let mut p = demo_project();
    let mut folder = Track::new(TrackId(900), "Folder");
    folder.folder = true;
    p.tracks[0].parent = Some(folder.id);
    p.tracks.insert(0, folder);
    let view = Timeline::build(&p, None);
    assert!(view.lanes[0].folder);
    assert_eq!(view.lanes[0].kind, ColumnKind::Group);
    assert_eq!(view.lanes[1].parent, Some(TrackId(900)));
    assert!(!view.lanes[1].folder);
}

#[test]
fn the_ruler_marks_tempo_and_time_signature_changes() {
    use suhina_engine::model::{TempoPoint, TimeSignature, TimeSignatureChange};
    let mut project = demo_project();
    project.transport.tempo_changes =
        vec![TempoPoint { beat: 16.0, bpm: 140.0, ramp: false }, TempoPoint { beat: 32.0, bpm: 97.5, ramp: true }]
            .into();
    project.transport.time_signature_changes =
        vec![TimeSignatureChange { bar: 4, time_signature: TimeSignature { numerator: 7, denominator: 8 } }];
    let timeline = Timeline::build(&project, None);
    let marks: Vec<(f64, &str)> = timeline.marks.iter().map(|m| (m.beat, m.text.as_str())).collect();
    // Bar 5 (counted from 1) starts on beat 16, where the tempo changes too.
    assert_eq!(marks, [(16.0, "140 bpm  7/8"), (32.0, "→ 97.5 bpm")]);
    assert_eq!(timeline.meter.bar_start(5), 19.5);
    // The shared mark is the signature change's, so a drag of it moves the change.
    let bars: Vec<Option<u32>> = timeline.marks.iter().map(|m| m.signature_bar).collect();
    assert_eq!(bars, [Some(4), None]);
    assert!(Timeline::build(&demo_project(), None).marks.is_empty());
}

/// The ruler's menu and a dragged signature change go to the nearest bar line (#1259, #1264).
#[test]
fn the_nearest_bar_line_counts_through_the_signature_changes() {
    use suhina_engine::model::{TimeSignature, TimeSignatureChange};
    let three = TimeSignature { numerator: 3, denominator: 4 };
    let four = TimeSignature { numerator: 4, denominator: 4 };
    // Two bars of 4/4, then 3/4 from bar 2 (counted from 0), beat 8.
    let meter = Meter::new(four, &[TimeSignatureChange { bar: 2, time_signature: three }]);
    assert_eq!(bar_line_near(&meter, 0.0), (0, four, false));
    assert_eq!(bar_line_near(&meter, 1.9), (0, four, false));
    assert_eq!(bar_line_near(&meter, 2.1), (1, four, false));
    assert_eq!(bar_line_near(&meter, 7.0), (2, three, true));
    // A 3/4 bar is 3 beats: beat 9.4 is nearer bar 2's line (beat 8), 9.6 nearer bar 3's (11).
    assert_eq!(bar_line_near(&meter, 9.4), (2, three, true));
    assert_eq!(bar_line_near(&meter, 9.6), (3, three, false));
    assert_eq!(bar_line_near(&meter, -5.0), (0, four, false));
    assert_eq!(bar_line_near(&meter, f64::NAN), (0, four, false));
}

#[test]
fn lanes_follow_the_tracks_with_returns_last() {
    let timeline = Timeline::build(&demo_project(), None);
    let names: Vec<&str> = timeline.lanes.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Drums", "Bass", "Keys", "Vox", "A Reverb", "B Delay"]);
    assert_eq!(timeline.end, 192.0);
    assert_eq!(timeline.main_volume_db, Some(0.0));
    assert_eq!(timeline.lanes[0].clips[1].index, 1);
    assert_eq!(timeline.lanes[0].clips[1].name, "Beat B");
}

#[test]
fn audio_clips_map_beats_to_file_seconds_like_the_engine() {
    let linear = AudioView {
        file: "a.wav".into(),
        offset: 1.0,
        loop_range: Some((0.0, 4.0)),
        warped: false,
        markers: Default::default(),
        seconds_per_beat: 0.5,
        rate: 1.0,
        gain_db: 0.0,
        envelope: Vec::new(),
    };
    assert_eq!(linear.seconds(0.0), 0.5);
    assert_eq!(linear.seconds(2.0), 1.5);
    // Past the loop end it starts the loop again.
    assert_eq!(linear.seconds(3.5), 0.25);
    // Before the start, the earlier passes a drag of the left edge reaches: the loop backwards
    // from inside it (beat -1 is beat 3 of the loop).
    assert_eq!(linear.seconds(-2.0), 1.5);
    // From an intro before the loop: straight back to the file's start, then the loop.
    let intro = AudioView { offset: 1.0, loop_range: Some((2.0, 4.0)), ..linear.clone() };
    assert_eq!(intro.seconds(-0.5), 0.25);
    assert_eq!(intro.seconds(-2.0), 1.5);
    let warped =
        AudioView { warped: true, markers: vec![(0.0, 0.0), (4.0, 1.0)], loop_range: None, offset: 0.0, ..linear };
    assert_eq!(warped.seconds(2.0), 0.5);
    // Beyond the last marker the last segment carries on.
    assert_eq!(warped.seconds(8.0), 2.0);
}

#[test]
fn overlapping_clips_get_sub_rows() {
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    lane.clips[1].start = 32.0; // over the first clip (0..64)
    let timeline = Timeline::build(&project, None);
    let rows: Vec<(usize, usize)> = timeline.lanes[0].clips.iter().map(|c| (c.row, c.rows)).collect();
    assert_eq!(rows[0], (0, 2));
    assert_eq!(rows[1], (1, 2));
    assert!(Timeline::build(&demo_project(), None).lanes.iter().flat_map(|l| &l.clips).all(|c| c.rows == 1));
}

#[test]
fn a_split_clip_in_a_stack_keeps_both_parts_on_its_row() {
    // Three clips stacked: the first from 0, the third from a quarter of its length, the
    // middle one from half of it, in row 2. Its end part, split off, still overlaps the third
    // one but lies where row 0 is free again: it stays in row 2 all the same (#703).
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    let first = lane.clips[0].clone();
    let length = first.length;
    lane.clips = vec![first.clone(), first.clone(), first.clone()];
    for (clip, at) in lane.clips.iter_mut().zip([0.0, 0.5, 0.25]) {
        clip.start = first.start + at * length;
    }
    let before = Timeline::build(&project, None);
    let row_at =
        |t: &Timeline, start: f64| t.lanes[0].clips.iter().find(|c| (c.start - start).abs() < 1e-9).map(|c| c.row);
    let middle = project.arrangement.lanes[0].clips[1].clone();
    assert_eq!(row_at(&before, middle.start), Some(2));
    let cut = 0.6 * length;
    let mut tail = middle.clone();
    tail.start = middle.start + cut;
    tail.length = middle.length - cut;
    tail.content = suhina_engine::model::ContentId(9_000);
    let content = project.content(middle.content).cloned().unwrap();
    project.contents.push(ClipContent { id: suhina_engine::model::ContentId(9_000), ..content });
    let lane = &mut project.arrangement.lanes[0];
    lane.clips[1].length = cut;
    lane.clips.push(tail);
    let after = Timeline::build_after(&project, None, &before.stack_rows);
    assert_eq!(row_at(&after, middle.start), Some(2));
    assert_eq!(row_at(&after, middle.start + cut), Some(2), "the end part stays on the row");
}

#[test]
fn headers_show_what_automation_plays_at_the_playhead_running_or_stopped() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = demo_project();
    let track = project.tracks[0].id;
    let channel = project.tracks[0].channel.unwrap();
    let c = project.channel_mut(channel).unwrap();
    c.volume = 1.0;
    c.automation.push(AutomationLane {
        param: "volume".into(),
        points: vec![AutomationPoint::new(0.0, 1.0), AutomationPoint::new(8.0, 0.5)].into(),
        enabled: true,
    });
    let mut timeline = Timeline::build(&project, None);
    let volume = |t: &Timeline| t.lanes.iter().find(|l| l.track == track).unwrap().volume_db;
    timeline.running = true;
    timeline.beat = 8.0;
    timeline.follow_automation(&project);
    assert!((volume(&timeline) + 6.02).abs() < 0.05, "{}", volume(&timeline));
    // Stopped, the playhead moved back to the start: the automation's value there (#811).
    timeline.running = false;
    timeline.beat = 0.0;
    timeline.follow_automation(&project);
    assert!(volume(&timeline).abs() < 1e-9, "stopped at beat 0: {}", volume(&timeline));
    timeline.beat = 8.0;
    timeline.follow_automation(&project);
    assert!((volume(&timeline) + 6.02).abs() < 0.05, "stopped at beat 8: {}", volume(&timeline));
    // A lane turned off by a change by hand leaves the project's own value.
    project.channel_mut(channel).unwrap().automation[0].enabled = false;
    timeline.follow_automation(&project);
    assert!(volume(&timeline).abs() < 1e-9, "off: the project's own value");
}

/// While a volume or pan lane is dragged, the header shows what the line as it is dragged plays
/// at the playhead, not the dragged point's value; Main's volume too, and a device's lane leaves
/// the mixer alone (#811).
#[test]
fn headers_show_the_dragged_line_at_the_playhead() {
    use crate::arrangement::automation_lanes::{Dragged, LaneKey};
    use suhina_engine::model::AutomationPoint;
    let project = demo_project();
    let track = project.tracks[0].id;
    let mut timeline = Timeline::build(&project, None);
    let lane = |t: &Timeline| t.lanes.iter().find(|l| l.track == track).map(|l| (l.volume_db, l.pan)).unwrap();
    let before = lane(&timeline);
    timeline.follow_drag(None);
    assert_eq!(lane(&timeline), before);
    // A point at beat 0 dragged to half the gain, one at beat 8 at full gain: at beat 4, the
    // playhead, the line is half way between them, not at the dragged point's value.
    let points = vec![AutomationPoint::new(0.0, 0.5), AutomationPoint::new(8.0, 1.0)];
    let at = |key: &str, points: &[AutomationPoint]| Dragged {
        track,
        key: LaneKey::mixer(key),
        points: points.to_vec(),
        at: None,
    };
    timeline.beat = 4.0;
    timeline.follow_drag(Some(&at("volume", &points)));
    let halfway = lane(&timeline).0;
    assert!(halfway > -6.03 && halfway < -0.01, "between the points: {halfway}");
    timeline.beat = 0.0;
    timeline.follow_drag(Some(&at("volume", &points)));
    assert!((lane(&timeline).0 + 6.02).abs() < 0.01, "on the dragged point: {}", lane(&timeline).0);
    timeline.follow_drag(Some(&at("volume", &[AutomationPoint::new(0.0, 0.0)])));
    assert_eq!(lane(&timeline).0, f64::NEG_INFINITY, "the bottom is silent");
    timeline.follow_drag(Some(&at("pan", &[AutomationPoint::new(2.0, -1.0)])));
    assert_eq!(lane(&timeline).1, -1.0);
    let device = Dragged {
        track,
        key: LaneKey { device: Some(0), param: "pan".into() },
        points: vec![AutomationPoint::new(0.0, 1.0)],
        at: None,
    };
    timeline.follow_drag(Some(&device));
    assert_eq!(lane(&timeline).1, -1.0, "a device's lane is not the mixer's");
    assert!(timeline.main_volume_db.is_some());
    let main = Dragged {
        track: TrackId::MAIN,
        key: LaneKey::mixer("volume"),
        points: vec![AutomationPoint::new(0.0, 2.0)],
        at: None,
    };
    timeline.follow_drag(Some(&main));
    assert!((timeline.main_volume_db.unwrap() - 6.02).abs() < 0.01);
    // A range being painted: the line at its moving edge, beat 8, not at the playhead (beat 0).
    let painting = Dragged { at: Some(8.0), ..at("volume", &points) };
    timeline.follow_drag(Some(&painting));
    assert!(lane(&timeline).0.abs() < 1e-9, "at the range's edge: {}", lane(&timeline).0);
}

#[test]
fn stacked_clips_take_rows_only_where_they_overlap() {
    // Two clips over each other at the start, a third on its own later (#697).
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    let first = lane.clips[0].clone();
    let length = first.length;
    lane.clips = vec![first.clone(), first.clone(), first.clone()];
    for (clip, at) in lane.clips.iter_mut().zip([0.0, 0.5, 3.0]) {
        clip.start = first.start + at * length;
    }
    let timeline = Timeline::build(&project, None);
    let rows: Vec<(usize, usize)> = timeline.lanes[0].clips.iter().map(|c| (c.row, c.rows)).collect();
    assert_eq!(rows, [(0, 2), (1, 2), (0, 1)], "the lone clip fills the lane");
}

#[test]
fn a_stacked_clip_deleted_leaves_the_others_in_their_rows() {
    // Three clips of the first lane stacked over the first one's span.
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    let first = lane.clips[0].clone();
    lane.clips = vec![first.clone(), first.clone(), first.clone()];
    for (i, clip) in lane.clips.iter_mut().enumerate() {
        clip.start = first.start + i as f64 * 1e-3;
    }
    let before = Timeline::build(&project, None);
    let rows = |t: &Timeline| t.lanes[0].clips.iter().map(|c| (c.row, c.rows)).collect::<Vec<_>>();
    assert_eq!(rows(&before), [(0, 3), (1, 3), (2, 3)]);
    // The middle one goes: the top keeps row 0, the bottom stays in row 2, the gap stays.
    project.arrangement.lanes[0].clips.remove(1);
    let after = Timeline::build_after(&project, None, &before.stack_rows);
    assert_eq!(rows(&after), [(0, 3), (2, 3)]);
    // The bottom one goes too: the empty rows under the top one go with it.
    project.arrangement.lanes[0].clips.remove(1);
    let last = Timeline::build_after(&project, None, &after.stack_rows);
    assert_eq!(rows(&last), [(0, 1)]);
}

#[test]
fn a_looping_clip_repeats_its_notes() {
    let project = demo_project();
    let clip = &project.arrangement.lanes[0].clips[0];
    let content = project.content(clip.content).unwrap();
    let marks = note_marks(content, clip);
    // Four notes a bar, sixteen bars in the clip; past its end the marks go on, for the passes
    // a drag of its right edge shows.
    assert_eq!(marks.iter().filter(|m| m.start >= 0.0 && m.start < clip.length).count(), 64);
    assert_eq!(marks[4].start, 4.0);
    assert!(marks.iter().any(|m| m.start >= clip.length));
}

#[test]
fn a_looping_clip_marks_where_each_pass_starts() {
    let project = demo_project();
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    clip.loop_range = Some(suhina_engine::model::LoopRange { start: 1.0, end: 3.0 });
    clip.length = 7.0;
    // From the offset to the loop's end, then every two beats, none at the clip's end.
    clip.offset = 0.0;
    assert_eq!(loop_seams(&clip), [3.0, 5.0]);
    clip.length = 5.0;
    assert_eq!(loop_seams(&clip), [3.0]);
    // An offset past the loop starts at the loop's start, a whole pass first.
    clip.offset = 4.0;
    assert_eq!(loop_seams(&clip), [2.0, 4.0]);
    clip.loop_range = None;
    assert!(loop_seams(&clip).is_empty());
}

#[test]
fn a_clip_without_a_loop_keeps_source_notes_for_a_live_right_edge_preview() {
    let project = demo_project();
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    clip.loop_range = None;
    clip.offset = 1.0;
    clip.length = 2.0;
    let content = project.content(clip.content).unwrap();
    let marks = note_marks(content, &clip);
    let visible: Vec<f64> = marks.iter().filter(|m| m.start < clip.length).map(|m| m.start).collect();
    assert_eq!(visible, [0.0, 1.0]);
    let starts: Vec<f64> = marks.iter().map(|m| m.start).collect();
    assert_eq!(starts, [0.0, 1.0, 2.0], "the next source note is ready before the trim commits");
}

/// A looping clip's marks go back before its start too, for a drag of its left edge into earlier
/// passes: the loop backwards from inside it, an intro straight back to the content's start and
/// the loop before that, never before the song's start.
#[test]
fn a_looping_clip_marks_the_passes_before_its_start() {
    let project = demo_project();
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    let content = project.content(clip.content).unwrap();
    let before = |clip: &suhina_engine::model::Clip| {
        let mut starts: Vec<f64> =
            note_marks(content, clip).iter().filter(|m| m.start < 0.0).map(|m| m.start).collect();
        starts.sort_by(f64::total_cmp);
        starts
    };
    // Notes on every beat; the loop is beats 1 to 3, the clip starting at its start, at beat 10.
    clip.loop_range = Some(suhina_engine::model::LoopRange { start: 1.0, end: 3.0 });
    clip.offset = 1.0;
    clip.start = 10.0;
    assert_eq!(before(&clip), [-10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0, -1.0]);
    // An intro: the offset before the loop. Its note at beat 0 plays just before the start, the
    // loop's passes before that.
    clip.loop_range = Some(suhina_engine::model::LoopRange { start: 2.0, end: 4.0 });
    assert_eq!(before(&clip), [-10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0, -1.0]);
    // At the song's start there is nothing before it.
    clip.start = 0.0;
    assert!(before(&clip).is_empty());
}

/// Where the passes before a looping clip's start begin, as the drag of its left edge shows them.
#[test]
fn a_looping_clip_marks_where_the_passes_before_its_start_begin() {
    let range = |start, end| Some(suhina_engine::model::LoopRange { start, end });
    // From the loop's start: the start itself, then every pass back.
    assert_eq!(loop_seams_before(range(1.0, 3.0), 1.0, 7.0), [0.0, -2.0, -4.0, -6.0]);
    // From inside the loop: where its start played before.
    assert_eq!(loop_seams_before(range(1.0, 3.0), 2.0, 7.0), [-1.0, -3.0, -5.0]);
    // An intro: where the content starts, and the loop's passes before it.
    assert_eq!(loop_seams_before(range(2.0, 4.0), 1.0, 7.0), [-1.0, -3.0, -5.0]);
    // An offset past the loop plays from the loop's start.
    assert_eq!(loop_seams_before(range(1.0, 3.0), 5.0, 3.0), [0.0, -2.0]);
    assert!(loop_seams_before(None, 1.0, 7.0).is_empty());
    assert!(loop_seams_before(range(1.0, 3.0), 1.0, 0.0).is_empty());
}

/// The demo project with Drums and Bass inside a group, "Group", in front of them, as
/// `track.group` leaves them.
fn grouped_project() -> Project {
    crate::demo::grouped_project()
}

#[test]
fn a_folded_group_shows_its_first_track_and_follows_the_one_being_worked_on() {
    let project = grouped_project();
    let group = TrackId(50);
    let (drums, bass) = (TrackId(1), TrackId(2));
    let mut folds = Folds::default();
    assert!(!folds.is_folded(group));
    assert_eq!(folds.shown(group), None);

    folds.toggle(group);
    folds.reconcile(&project, None);
    assert!(folds.is_folded(group));
    assert_eq!(folds.shown(group), Some(drums), "the first track inside the group");

    // Working on a track of the group's own: the row follows it.
    folds.reconcile(&project, Some(bass));
    assert_eq!(folds.shown(group), Some(bass));
    // A track outside it leaves the row on the first one, and a click opens the group again.
    folds.reconcile(&project, Some(TrackId(3)));
    assert_eq!(folds.shown(group), Some(drums));
    folds.toggle(group);
    folds.reconcile(&project, None);
    assert!(!folds.is_folded(group));
    assert_eq!(folds.shown(group), None);
}

#[test]
fn a_fold_forgets_groups_the_project_no_longer_has() {
    let mut project = grouped_project();
    let group = TrackId(50);
    let mut folds = Folds::default();
    folds.fold(group);
    folds.reconcile(&project, None);
    assert!(folds.is_folded(group));
    // The group's tracks are gone: the fold goes with them.
    project.tracks.retain(|t| t.parent != Some(group));
    folds.reconcile(&project, None);
    assert!(!folds.is_folded(group));
    assert_eq!(folds.shown(group), None);
}

#[test]
fn inside_lanes_counts_the_tracks_a_group_holds() {
    let timeline = Timeline::build(&grouped_project(), None);
    let lanes: Vec<&Lane> = timeline.lanes.iter().collect();
    let group = lanes.iter().position(|l| l.track == TrackId(50)).unwrap();
    assert_eq!(inside_lanes(&lanes, group), 2);
    // A track holds nothing, and the last lane has nothing after it.
    assert_eq!(inside_lanes(&lanes, group + 1), 0);
    assert_eq!(inside_lanes(&lanes, lanes.len() + 5), 0);
}

/// A warped clip's tempo, from its first and last warp markers: what a tempo drag in the clip
/// panel scales the clip from while it draws it ahead of the project.
#[test]
fn a_warped_clips_tempo_comes_from_its_markers() {
    let view = |markers: Vec<(f64, f64)>| AudioView {
        warped: true,
        file: String::new(),
        offset: 0.0,
        loop_range: None,
        markers,
        seconds_per_beat: 0.5,
        rate: 1.0,
        gain_db: 0.0,
        envelope: Vec::new(),
    };
    // 16 beats over 11.566 s: 83 BPM.
    let bpm = view(vec![(0.0, 0.0), (16.0, 16.0 * 60.0 / 83.0)]).tempo().unwrap_or(0.0);
    assert!((bpm - 83.0).abs() < 1e-9, "{bpm}");
    assert_eq!(view(Vec::new()).tempo(), None, "unwarped audio has none");
    assert_eq!(view(vec![(0.0, 1.0), (4.0, 1.0)]).tempo(), None, "markers that do not rise");
}

/// A tempo or an unwarped clip's pitch dragged in the clip panel draws the clip at the length
/// it will have, on every frame between the values sent: an octave up halves an unwarped clip,
/// a tempo from 83 to 166 BPM doubles a warped one.
#[test]
fn a_dragged_tempo_or_pitch_draws_the_clip_at_its_new_length() {
    use crate::arrangement::{Dragged, TempoPreview};
    let view = |markers: Vec<(f64, f64)>, rate: f64| AudioView {
        warped: !markers.is_empty(),
        file: String::new(),
        offset: 0.0,
        loop_range: None,
        markers,
        seconds_per_beat: 0.5,
        rate,
        gain_db: 0.0,
        envelope: Vec::new(),
    };
    let preview = |value| TempoPreview { clip: ClipId(1), value, frames: 60 };
    let unwarped = view(Vec::new(), 1.0);
    let octave = preview(Dragged::Transpose(12.0)).factor(&unwarped).unwrap_or(0.0);
    assert!((octave - 0.5).abs() < 1e-9, "{octave}");
    // Already an octave up: dragged back to 0 it is twice as long as now.
    let back = preview(Dragged::Transpose(0.0)).factor(&view(Vec::new(), 2.0)).unwrap_or(0.0);
    assert!((back - 2.0).abs() < 1e-9, "{back}");
    assert_eq!(preview(Dragged::Transpose(0.0)).factor(&unwarped), None, "the length it has");
    let warped = view(vec![(0.0, 0.0), (16.0, 16.0 * 60.0 / 83.0)], 1.0);
    let tempo = preview(Dragged::Tempo(166.0)).factor(&warped).unwrap_or(0.0);
    assert!((tempo - 2.0).abs() < 1e-9, "{tempo}");
    assert_eq!(preview(Dragged::Tempo(120.0)).factor(&unwarped), None, "unwarped audio has no tempo");
}

#[test]
fn only_clips_that_share_a_linked_content_show_as_linked() {
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    let content = lane.clips[0].content;
    let mut copy = lane.clips[0].clone();
    copy.start += 256.0;
    lane.clips.push(copy);
    let linked = |project: &Project| -> Vec<bool> {
        Timeline::build(project, None)
            .lanes
            .iter()
            .flat_map(|l| &l.clips)
            .filter(|c| c.linked)
            .map(|c| c.linked)
            .collect()
    };
    assert!(linked(&project).is_empty(), "a shared content that is not linked is no linked copy");
    project.contents.iter_mut().filter(|c| c.id == content).for_each(|c| c.linked = true);
    assert_eq!(linked(&project).len(), 2, "both clips of the linked content");
    project.arrangement.lanes[0].clips.pop();
    assert!(linked(&project).is_empty(), "a linked content one clip plays shows no mark");
}

/// Two clips that play the same content from the same beat (an import's doubled placements) each
/// keep their own row from one build to the next: they no longer swap rows on every rebuild, as
/// soloing another track made them do.
#[test]
fn two_clips_of_one_content_at_one_beat_keep_their_rows_across_builds() {
    let mut project = demo_project();
    let lane = &mut project.arrangement.lanes[0];
    let first = lane.clips[0].clone();
    let mut second = first.clone();
    second.id = suhina_engine::model::ClipId(first.id.0 + 10_000);
    second.length = first.length / 2.0;
    lane.clips = vec![first, second];
    let ids = |t: &Timeline| t.lanes[0].clips.iter().map(|c| (c.id, c.row)).collect::<Vec<_>>();
    let mut built = Timeline::build(&project, None);
    let rows = ids(&built);
    assert_ne!(rows[0].1, rows[1].1, "they stack");
    for _ in 0..4 {
        built = Timeline::build_after(&project, None, &built.stack_rows);
        assert_eq!(ids(&built), rows);
    }
}

/// A clip on a track whose archive-bound ARA device predates clip hosts still carries the
/// plug-in's name and suppresses comp cuts between legacy clips.
#[test]
fn a_legacy_archive_bound_device_names_the_clips_it_edits() {
    use suhina_engine::model::*;
    let mut p = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = p.tracks[0].channel.unwrap();
    let mut legacy = Device::new("Tune", DeviceKind::Vst3 { id: "Tune".into() });
    legacy.state = Some(suhina_plugins::protocol::wrap_ara_state(Vec::new(), Some(("doc".into(), vec![1]))).into());
    p.channel_mut(channel).unwrap().devices.push(legacy);
    p.assign_ids().unwrap();
    let timeline = Timeline::build(&p, None);
    let lane = timeline.lanes.iter().find(|l| l.track == TrackId(1)).unwrap();
    assert_eq!(lane.clips[0].ara.as_deref(), Some("Tune"));
    assert_eq!(ara_host_index(&p, TrackId(1), &p.arrangement.lanes[0].clips[0]), Some(0));
}

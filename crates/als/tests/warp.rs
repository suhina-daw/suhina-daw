// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Warp modes and their settings on audio clips, written by hand from `docs/spec/als-format.md`
//! › Warp modes (corpus series 13).

#![allow(clippy::panic)]

use suhina_als::read_xml;
use suhina_model::{Clip, SliceAt, SliceTail, StretchMode, WarpSettings};

/// An audio track whose arrangement holds one clip for each body (the fields after `WarpMode`),
/// four beats apart, named `c0`, `c1`, …
fn set(clips: &[String]) -> String {
    let clips: String = clips
        .iter()
        .enumerate()
        .map(|(i, body)| {
            let (start, end) = (i * 4, i * 4 + 4);
            format!(
                r#"<AudioClip Id="{i}" Time="{start}">
                     <CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
                     <Loop><LoopStart Value="0"/><LoopEnd Value="4"/><StartRelative Value="0"/>
                           <LoopOn Value="false"/><OutMarker Value="4"/></Loop>
                     <Name Value="c{i}"/><IsWarped Value="true"/>
                     <SampleRef><FileRef><RelativePath Value="Samples/vox.wav"/></FileRef></SampleRef>
                     {body}
                   </AudioClip>"#
            )
        })
        .collect();
    format!(
        r#"<Ableton><LiveSet><Tracks><AudioTrack Id="1"><Name><EffectiveName Value="Vox"/></Name>
           <DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{clips}</Events></ArrangerAutomation></Sample>
           </MainSequencer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
    )
}

/// A clip in `mode` with every mode's settings, as Live stores them (file `901`'s defaults
/// unless `changes` replaces a field: `("GranularityTones", "100")`).
fn clip(mode: &str, changes: &[(&str, &str)]) -> String {
    let mut fields = vec![
        ("GranularityTones", "30"),
        ("GranularityTexture", "65"),
        ("FluctuationTexture", "25"),
        ("TransientResolution", "6"),
        ("TransientLoopMode", "2"),
        ("TransientEnvelope", "100"),
        ("ComplexProFormants", "100"),
        ("ComplexProEnvelope", "128"),
    ];
    for (name, value) in changes {
        match fields.iter_mut().find(|(n, _)| n == name) {
            Some(field) => field.1 = value,
            None => fields.push((name, value)),
        }
    }
    let fields: String = fields.iter().map(|(n, v)| format!(r#"<{n} Value="{v}"/>"#)).collect();
    format!(r#"<WarpMode Value="{mode}"/>{fields}"#)
}

fn import(clips: &[String]) -> (Vec<Clip>, Vec<String>) {
    let imported = read_xml(&set(clips)).unwrap_or_else(|e| panic!("{e}"));
    let clips = imported.project.arrangement.lanes.first().map(|l| l.clips.clone()).unwrap_or_default();
    // The bare set also warns about its missing main track and mixer; only the clips' count here.
    let warnings = imported.warnings.into_iter().filter(|w| w.contains("audio clip")).collect();
    (clips, warnings)
}

#[test]
fn each_warp_mode_code_becomes_its_stretch_mode() {
    let codes = ["0", "1", "2", "3", "4", "6"];
    let (clips, warnings) = import(&codes.map(|c| clip(c, &[])));
    let modes: Vec<StretchMode> = clips.iter().map(|c| c.audio.stretch).collect();
    assert_eq!(
        modes,
        [
            StretchMode::Rhythmic,
            StretchMode::Tonal,
            StretchMode::Texture,
            StretchMode::Repitch,
            StretchMode::Smooth,
            StretchMode::HighQuality,
        ]
    );
    assert!(warnings.iter().all(|w| !w.contains("warp mode")), "{warnings:?}");
}

#[test]
fn an_unknown_code_plays_smooth_and_says_so() {
    let (clips, warnings) = import(&[clip("5", &[]), clip("x", &[])]);
    assert!(clips.iter().all(|c| c.audio.stretch == StretchMode::Smooth));
    assert!(warnings.iter().any(|w| w.contains("\"c0\" uses warp mode 5")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("\"c1\" uses warp mode x")), "{warnings:?}");
}

#[test]
fn a_rhythmic_clip_takes_its_slices_tail_and_envelope() {
    let (clips, warnings) = import(&[
        clip("0", &[]),
        clip("0", &[("TransientResolution", "4"), ("TransientLoopMode", "0"), ("TransientEnvelope", "50")]),
        clip("0", &[("TransientResolution", "2"), ("TransientLoopMode", "1")]),
        clip("0", &[("TransientResolution", "3")]),
        clip("0", &[("TransientResolution", "5")]),
    ]);
    let got: Vec<(SliceAt, SliceTail, f64)> =
        clips.iter().map(|c| (c.audio.warp.slice, c.audio.warp.tail, c.audio.warp.envelope)).collect();
    assert_eq!(
        got,
        [
            (SliceAt::Transients, SliceTail::BackAndForth, 100.0),
            (SliceAt::Sixteenth, SliceTail::Off, 50.0),
            (SliceAt::Quarter, SliceTail::Loop, 100.0),
            (SliceAt::Eighth, SliceTail::BackAndForth, 100.0),
            (SliceAt::ThirtySecond, SliceTail::BackAndForth, 100.0),
        ]
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn slices_of_a_bar_or_half_a_bar_become_quarters_with_a_warning() {
    let (clips, warnings) =
        import(&[clip("0", &[("TransientResolution", "0")]), clip("0", &[("TransientResolution", "1")])]);
    assert!(clips.iter().all(|c| c.audio.warp.slice == SliceAt::Quarter));
    assert!(warnings.iter().any(|w| w.contains("\"c0\" slices every 1 bar")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("\"c1\" slices every 1/2 bar")), "{warnings:?}");
}

#[test]
fn tonal_and_texture_clips_take_their_own_grain_and_scatter() {
    let (clips, _) = import(&[
        clip("1", &[("GranularityTones", "100"), ("GranularityTexture", "200")]),
        clip("2", &[("GranularityTones", "100"), ("GranularityTexture", "200"), ("FluctuationTexture", "50")]),
    ]);
    let tonal = clips[0].audio.warp;
    assert_eq!((tonal.grain, tonal.scatter), (100.0, WarpSettings::default().scatter));
    let texture = clips[1].audio.warp;
    assert_eq!((texture.grain, texture.scatter), (200.0, 50.0));
}

/// The other modes' settings keep Suhina's defaults, whatever the file holds for them.
#[test]
fn a_clip_reads_only_its_own_modes_settings() {
    let changes = [("TransientResolution", "4"), ("GranularityTones", "100"), ("FluctuationTexture", "80")];
    let (clips, _) = import(&[clip("4", &changes), clip("3", &changes)]);
    assert!(clips.iter().all(|c| c.audio.warp == WarpSettings::default()));
}

#[test]
fn settings_outside_suhinas_ranges_are_held() {
    let (clips, _) = import(&[
        clip("2", &[("GranularityTexture", "2"), ("FluctuationTexture", "1000")]),
        clip("1", &[("GranularityTones", "nan")]),
        clip("0", &[("TransientEnvelope", "-5"), ("TransientResolution", "99"), ("TransientLoopMode", "7")]),
    ]);
    assert_eq!((clips[0].audio.warp.grain, clips[0].audio.warp.scatter), (10.0, 100.0));
    assert_eq!(clips[1].audio.warp.grain, WarpSettings::default().grain);
    let rhythmic = clips[2].audio.warp;
    assert_eq!((rhythmic.envelope, rhythmic.slice, rhythmic.tail), (0.0, SliceAt::Transients, SliceTail::Loop));
    assert!(clips.iter().all(|c| c.audio.is_valid()));
    let (high, _) = import(&[clip("6", &[("ComplexProFormants", "150")])]);
    assert_eq!(high[0].audio.warp.formants, 100.0);
}

#[test]
fn high_quality_reads_formants_and_warns_only_for_the_envelope() {
    let (clips, warnings) = import(&[
        clip("6", &[]),
        clip("6", &[("ComplexProFormants", "50")]),
        clip("6", &[("ComplexProEnvelope", "64")]),
    ]);
    assert!(clips.iter().all(|c| c.audio.stretch == StretchMode::HighQuality));
    assert_eq!((clips[0].audio.warp.formants, clips[1].audio.warp.formants), (100.0, 50.0));
    assert_eq!(warnings.iter().filter(|w| w.contains("envelope")).count(), 1, "{warnings:?}");
    assert!(warnings.iter().all(|w| !w.contains("formants")), "{warnings:?}");
}

#[test]
fn a_clip_without_a_warp_mode_is_smooth_without_a_warning() {
    let (clips, warnings) = import(&[String::new()]);
    assert_eq!(clips[0].audio.stretch, StretchMode::Smooth);
    assert_eq!(clips[0].audio.warp, WarpSettings::default());
    assert!(warnings.is_empty(), "{warnings:?}");
}

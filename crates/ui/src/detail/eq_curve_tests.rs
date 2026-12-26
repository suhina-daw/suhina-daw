// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_sdk::builtin;

/// The panel's parameters at the device's defaults, as `show` reads them.
fn panel_parameters() -> Vec<GraphParameter> {
    builtin::parameters(&suhina_device_eq::INFO).iter().map(|p| GraphParameter::new(p, p.default)).collect()
}

/// The display's rectangle, detached from the screen.
fn display() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(DISPLAY[2], DISPLAY[3]))
}

fn set(parameters: &mut [GraphParameter], id: &str, value: f64) {
    parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
}

/// The level in dB the curve's polyline shows at a frequency, between its neighbours.
fn level_at(points: &[Pos2], display: Rect, range: f64, frequency: f64) -> f64 {
    let x = frequency_x(frequency, display);
    let index = points.partition_point(|point| point.x < x).max(1).min(points.len() - 1);
    let (left, right) = (points[index - 1], points[index]);
    let t = ((x - left.x) / (right.x - left.x).max(1.0)).clamp(0.0, 1.0);
    y_db(left.y + (right.y - left.y) * t, display, range)
}

#[test]
fn the_axes_map_the_parameters_ranges_onto_the_display() {
    let display = display();
    for frequency in [10.0, 100.0, 1000.0, 65.3, 22_000.0] {
        let back = x_frequency(frequency_x(frequency, display), display);
        assert!((back - frequency).abs() < frequency * 1.0e-4, "{frequency} Hz mapped to {back} Hz");
    }
    for range in DB_RANGES {
        for db in [-range, -range / 2.0, 0.0, range / 3.0, range] {
            let back = y_db(db_y(db, display, range), display, range);
            assert!((back - db).abs() < 1.0e-3, "{db} dB mapped to {back} dB at ±{range}");
        }
        assert_eq!(db_y(-range, display, range), display.bottom());
        assert_eq!(db_y(range, display, range), display.top());
        assert_eq!(db_y(0.0, display, range), display.center().y);
    }
}

#[test]
fn a_bell_bends_the_curve_to_its_gain_at_its_frequency() {
    let display = display();
    let mut parameters = panel_parameters();
    // Band 3 is the defaults' Bell at 1 kHz: raising its gain bends the curve to it.
    set(&mut parameters, "a3Gain", 12.0);
    let bands = bands(&parameters);
    assert_eq!(bands[2].frequency, 1000.0);
    let stereo = curve_points(display, 15.0, &bands, |band| band.place == 0);
    assert!((level_at(&stereo, display, 15.0, 1000.0) - 12.0).abs() < 0.1);
    // Far from the bell the curve is the other bands', all flat at their defaults.
    assert!(level_at(&stereo, display, 15.0, 100.0).abs() < 0.5);
}

#[test]
fn a_band_on_one_side_bends_only_that_sides_curve() {
    let display = display();
    let mut parameters = panel_parameters();
    set(&mut parameters, "a3Gain", 9.0);
    set(&mut parameters, "a3Place", 4.0);
    let bands = bands(&parameters);
    let stereo = curve_points(display, 15.0, &bands, |band| band.place == 0);
    let side = curve_points(display, 15.0, &bands, |band| band.place == 0 || band.place == 4);
    assert!(level_at(&stereo, display, 15.0, 1000.0).abs() < 0.5, "the stereo curve stays flat");
    assert!((level_at(&side, display, 15.0, 1000.0) - 9.0).abs() < 0.1, "the side's curve has the bell");
}

#[test]
fn a_slot_not_in_use_shapes_no_curve() {
    let display = display();
    let mut parameters = panel_parameters();
    set(&mut parameters, "a3Gain", 12.0);
    set(&mut parameters, "a3InUse", 0.0);
    let bands = bands(&parameters);
    assert!(!bands[2].in_use);
    let stereo = curve_points(display, 15.0, &bands, |band| band.place == 0);
    assert!(level_at(&stereo, display, 15.0, 1000.0).abs() < 0.5);
}

#[test]
fn live_bands_use_the_effective_modulated_values_for_the_display() {
    let mut parameters = panel_parameters();
    set(&mut parameters, "a3Gain", 0.0);
    let gain = parameters.iter_mut().find(|p| p.id == "a3Gain").unwrap();
    gain.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 9.0,
        delta: 9.0,
        normalized_delta: 0.4,
        clamped: 0,
    });
    assert_eq!(bands(&parameters)[2].gain, 0.0, "editing stays on the stored base");
    assert_eq!(live_bands(&parameters)[2].gain, 9.0, "the display draws the live gain");
}

#[test]
fn the_bands_read_their_slots() {
    let parameters = panel_parameters();
    let bands = bands(&parameters);
    assert_eq!(bands.len(), BANDS);
    for (index, band) in bands.iter().enumerate() {
        assert_eq!(band.frequency, value(&parameters, &format!("a{}Frequency", index + 1)));
        assert_eq!(band.on, value(&parameters, &format!("a{}On", index + 1)) >= 0.5);
        assert_eq!(band.in_use, index < suhina_device_eq::FIRST_BANDS, "band {}", index + 1);
    }
    // The defaults: the first eight in use, four of them on.
    assert_eq!(bands.iter().filter(|band| band.heard()).count(), 4);
}

#[test]
fn a_frequency_reads_as_the_panel_reads_it() {
    assert_eq!(frequency_text(30.0), "30.0 Hz");
    assert_eq!(frequency_text(65.3), "65.3 Hz");
    assert_eq!(frequency_text(1000.0), "1.0 kHz");
    assert_eq!(frequency_text(18_000.0), "18.0 kHz");
    assert_eq!(gain_text(4.2), "+4.2 dB");
    assert_eq!(gain_text(-3.5), "-3.5 dB");
    assert_eq!(gain_text(0.0), "0.0 dB");
}

#[test]
fn a_frequency_reads_as_its_nearest_note_and_cents() {
    assert_eq!(note_text(440.0), "A4 +0");
    assert_eq!(note_text(261.63), "C4 +0");
    assert_eq!(note_text(27.5), "A0 +0");
    assert_eq!(note_text(440.0 * 2f64.powf(13.0 / 1200.0)), "A4 +13");
    assert_eq!(note_text(440.0 * 2f64.powf(-20.0 / 1200.0)), "A4 -20");
}

#[test]
fn the_analyser_folds_a_tone_onto_its_band() {
    // A sine a quarter of full scale at 1 kHz, windowed and folded the way the panel does
    // (`hann`, `fold`): its band reads about −12 dB and its neighbours are far below.
    let band_of_1k = ((1000.0f64 / FREQUENCY.0).ln() / (FREQUENCY.1 / FREQUENCY.0).ln() * ANALYSER_BANDS as f64)
        .floor()
        .clamp(0.0, (ANALYSER_BANDS - 1) as f64) as usize;
    let mut samples = [0.0f32; RING];
    for (n, sample) in samples.iter_mut().enumerate() {
        *sample = 0.25 * (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / 48_000.0).sin() as f32;
    }
    let window = hann(RING);
    let sum = window.iter().sum::<f32>();
    let mut bins: Vec<rustfft::num_complex::Complex<f32>> = samples
        .iter()
        .zip(window.iter())
        .map(|(&sample, &weight)| rustfft::num_complex::Complex::new(sample * weight, 0.0))
        .collect();
    rustfft::FftPlanner::<f32>::new().plan_fft_forward(RING).process(&mut bins);
    let bands = fold(&bins, sum, 48_000.0);
    assert!((bands[band_of_1k] + 12.0).abs() < 1.0, "the 1 kHz band reads the tone's level, got {}", bands[band_of_1k]);
    for (band, level) in bands.iter().enumerate() {
        // 256 bands are about 3 % wide: the window's main lobe spans a few on each side.
        if band.abs_diff(band_of_1k) > 5 {
            assert!(*level < -30.0, "band {band} is {level} dB, far from a tone at 1 kHz");
        }
    }
}

#[test]
fn the_analyser_draws_on_its_own_scale_across_the_display() {
    let display = display();
    assert_eq!(analyser_y(0.0, display), display.top(), "a full-scale band at the top edge");
    assert_eq!(analyser_y(ANALYSER_DB.1, display), display.bottom(), "the floor at the bottom edge");
    assert!(
        (analyser_y(ANALYSER_DB.1 / 2.0, display) - display.center().y).abs() < 1.0e-3,
        "half the floor is the middle of the display"
    );
    assert_eq!(analyser_y(6.0, display), display.top(), "above full scale clamps to the top edge");
    assert_eq!(analyser_y(-90.0, display), display.bottom(), "below the floor clamps to the bottom edge");
}

#[test]
fn a_band_rises_quickly_and_falls_slowly_across_frames() {
    let follower = AttackRelease::new(ANALYSER_ATTACK, ANALYSER_RELEASE, 1.0 / 0.030);
    let mut shown = -60.0;
    for _ in 0..10 {
        shown = follower.rise(shown, -10.0);
    }
    assert!(((shown + 10.0).abs()) < 4.0, "300 ms of rising sits on the louder reading, {shown}");
    let top = shown;
    for _ in 0..10 {
        shown = follower.rise(shown, -60.0);
    }
    assert!(shown < top - 3.0, "the band did fall, {shown} from {top}");
    assert!(shown > top - 18.0, "but 300 ms on it is still most of the way up, {shown} against {top}");
}

/// A top-level device is watched by its index, one inside a group by its path's key, apart from
/// every top-level index, so its panel never shows a top-level device's spectrum as its own.
#[test]
fn a_device_is_watched_by_its_path() {
    use crate::detail::detail_view::DeviceAt;
    assert_eq!(watch_key(&DeviceAt(vec![3])), Some(3), "a top-level device by its index");
    assert_eq!(watch_key(&DeviceAt(vec![])), None, "no path, no watch");
    let grouped = watch_key(&DeviceAt(vec![1, 0, 0])).expect("a grouped device is watched");
    assert!(grouped >= 1 << 31, "apart from the top level's indices: {grouped}");
    assert_eq!(Some(grouped), Some(spectrum::device_key(&[1, 0, 0])), "the key the group's branch taps by");
    assert_ne!(watch_key(&DeviceAt(vec![2, 1, 3, 0, 1])), Some(grouped), "nested groups have their own");
}

#[test]
fn a_typed_frequency_reads_numbers_k_notation_and_notes() {
    let near = |typed: &str, expected: f64| {
        let got = parse_frequency(typed).unwrap_or_else(|| panic!("{typed} did not read"));
        assert!((got - expected).abs() < expected * 1.0e-4, "{typed}: {got} against {expected}");
    };
    near("440", 440.0);
    near("1,5", 1.5);
    near("6k3", 6300.0);
    near("2k", 2000.0);
    near("1.2k", 1200.0);
    near("A4", 440.0);
    near("a", 440.0);
    near("A0", 27.5);
    near("C4", 261.6256);
    near("D#5", 622.254);
    near("Bb3", 233.082);
    near("A4 +13", 440.0 * 2f64.powf(13.0 / 1200.0));
    near("A4-20", 440.0 * 2f64.powf(-20.0 / 1200.0));
    near("A +13", 440.0 * 2f64.powf(13.0 / 1200.0));
    near("A -20", 440.0 * 2f64.powf(-20.0 / 1200.0));
    for nonsense in ["", "k", "H4", "A4 +x", "kk", "A999999999999999999", "A11", "A4 +5000"] {
        assert_eq!(parse_frequency(nonsense), None, "{nonsense}");
    }
    assert_eq!(parse_number("-3,5"), Some(-3.5));
    assert_eq!(parse_number("x"), None);
}

/// A drawn curve: 0 dB everywhere it is drawn, with `shape` added over the columns it names.
fn stroke(shape: impl Fn(usize) -> f64) -> Vec<Option<f64>> {
    (0..STROKE_COLUMNS).map(|c| Some(shape(c))).collect()
}

#[test]
fn a_gain_on_the_display_is_divided_by_scale() {
    assert_eq!(gain_divisor(&[]), 1.0, "no Scale: the display shows the gains as they are");
    assert_eq!(divisor(Some(0.33)), 0.33);
    assert_eq!(divisor(Some(-0.5)), -0.5, "a negative Scale turns the gains over");
    assert_eq!(divisor(Some(0.0)), 0.01, "Scale at 0 never divides by 0");
}

#[test]
fn a_drawn_hump_becomes_a_bell_at_its_peak() {
    let peak = 64;
    let columns = stroke(|c| 9.0 * (-((c as f64 - peak as f64) / 6.0).powi(2)).exp());
    let bands = stroke_bands(&columns);
    assert_eq!(bands.len(), 1, "{bands:?}");
    let (kind, frequency, gain, q) = bands[0];
    assert_eq!(kind, 2, "a bell");
    assert!((frequency - column_frequency(peak)).abs() < 1.0);
    assert!((gain - 9.0).abs() < 0.01);
    assert!(q > 0.3 && q < 12.0, "{q}");
    // A narrower hump gives a higher Q.
    let narrow = stroke_bands(&stroke(|c| 9.0 * (-((c as f64 - peak as f64) / 2.0).powi(2)).exp()));
    assert!(narrow[0].3 > q, "{} against {q}", narrow[0].3);
}

#[test]
fn a_drawn_curve_makes_one_band_per_stretch_away_from_0_db() {
    let columns = stroke(|c| match c {
        30..=40 => 6.0,
        80..=90 => -8.0,
        _ => 0.0,
    });
    let bands = stroke_bands(&columns);
    assert_eq!(bands.len(), 2, "{bands:?}");
    assert!(bands[0].2 > 0.0 && bands[1].2 < 0.0, "a boost then a cut, low to high");
    assert!(bands[0].1 < bands[1].1);
}

/// Slots for a drawn curve: `used` as `(frequency, replaceable)`, then free slots up to 24.
fn drawable(used: &[(f64, bool)]) -> Vec<Drawable> {
    let mut slots: Vec<Drawable> =
        used.iter().map(|&(frequency, replaceable)| Drawable { in_use: true, replaceable, frequency }).collect();
    slots.resize_with(24, || Drawable { in_use: false, replaceable: true, frequency: 1_000.0 });
    slots
}

#[test]
fn a_curve_drawn_over_bands_replaces_them_in_their_slots() {
    // Bands at 2 kHz and 500 Hz under the stroke, one at 100 Hz beside it.
    let slots = drawable(&[(2_000.0, true), (100.0, true), (500.0, true)]);
    let (into, freed) = stroke_slots(&slots, (300.0, 5_000.0), false, 2);
    assert_eq!(into, vec![2, 0], "the new bands take the covered slots, low to high");
    assert!(freed.is_empty());
    // Drawn again with one band: the covered slot left over is freed, the one beside it stays.
    let (into, freed) = stroke_slots(&slots, (300.0, 5_000.0), false, 1);
    assert_eq!((into, freed), (vec![2], vec![0]));
    // More bands than covered slots: the rest take free slots.
    let (into, _) = stroke_slots(&slots, (300.0, 5_000.0), false, 4);
    assert_eq!(into, vec![2, 0, 3, 4]);
    // A flat stroke makes nothing and clears what it covers.
    assert_eq!(stroke_slots(&slots, (300.0, 5_000.0), false, 0), (vec![], vec![2, 0]));
}

#[test]
fn a_drawn_curve_keeps_dynamic_and_placed_bands_and_adds_with_shift() {
    let slots = drawable(&[(1_000.0, false), (1_200.0, true)]);
    let (into, freed) = stroke_slots(&slots, (300.0, 5_000.0), false, 2);
    assert_eq!((into, freed), (vec![1, 2], vec![]), "the Dynamic (or placed) band stays");
    let (into, freed) = stroke_slots(&slots, (300.0, 5_000.0), true, 1);
    assert_eq!((into, freed), (vec![2], vec![]), "adding replaces nothing");
    // Every slot in use and nothing covered: nothing is made.
    let full: Vec<Drawable> = (0..24).map(|_| Drawable { in_use: true, replaceable: true, frequency: 50.0 }).collect();
    assert_eq!(stroke_slots(&full, (300.0, 5_000.0), false, 2), (vec![], vec![]));
}

#[test]
fn a_drawn_curve_covers_out_to_an_edge_it_starts_near() {
    let middle: Vec<Option<f64>> = (0..STROKE_COLUMNS).map(|c| (40..80).contains(&c).then_some(0.0)).collect();
    let (low, high) = stroke_span(&middle).unwrap_or((0.0, 0.0));
    assert!(low > 100.0 && high < 10_000.0 && low < high, "{low} – {high}");
    let edges = stroke_span(&stroke(|_| 0.0)).unwrap_or((1.0, 1.0));
    assert_eq!(edges, (0.0, f64::INFINITY));
    assert_eq!(stroke_span(&vec![None; STROKE_COLUMNS]), None);
}

#[test]
fn a_drawn_curve_from_an_edge_is_a_shelf_or_a_cut() {
    let shelf = stroke_bands(&stroke(|c| if c < 40 { 6.0 } else { 0.0 }));
    assert_eq!(shelf.iter().map(|b| b.0).collect::<Vec<_>>(), [1], "a low shelf");
    let cut = stroke_bands(&stroke(|c| if c > 110 { -24.0 } else { 0.0 }));
    assert_eq!(cut.iter().map(|b| b.0).collect::<Vec<_>>(), [HIGH_CUT], "a high cut");
    assert!(stroke_bands(&vec![None; STROKE_COLUMNS]).is_empty(), "nothing drawn, nothing made");
    assert!(stroke_bands(&stroke(|_| 0.5)).is_empty(), "a flat curve makes nothing");
}

#[test]
fn the_analysers_range_and_tilt_move_its_line() {
    let display = display();
    assert_eq!(analyser_y_in(-120.0, display, 120.0), display.bottom(), "the floor at the bottom of a 120 dB range");
    assert!((analyser_y_in(-60.0, display, 120.0) - display.center().y).abs() < 1.0e-3, "-60 dB halfway down");
    assert_eq!(tilted(-30.0, 1000.0, 4.5), -30.0, "the tilt pivots at 1 kHz");
    assert!((tilted(-30.0, 2000.0, 4.5) + 25.5).abs() < 1.0e-9, "an octave up, 4.5 dB higher");
    assert!((tilted(-30.0, 500.0, 3.0) + 33.0).abs() < 1.0e-9, "an octave down, 3 dB lower");
}

#[test]
fn a_stroke_is_smoothed_and_keeps_its_ends() {
    let zigzag: Vec<Pos2> = (0..20).map(|i| Pos2::new(i as f32 * 5.0, if i % 2 == 0 { 0.0 } else { 10.0 })).collect();
    let smooth = smooth_path(&zigzag, 0.5);
    assert_eq!(smooth.len(), zigzag.len());
    assert_eq!(smooth.first(), zigzag.first(), "it starts where it was pressed");
    assert_eq!(smooth.last(), zigzag.last(), "it reaches the pointer");
    let swing = |p: &[Pos2]| p.windows(2).map(|w| (w[1].y - w[0].y).abs()).sum::<f32>();
    assert!(swing(&smooth[..19]) < swing(&zigzag[..19]) / 2.0, "the zigzag is calmer");
    assert_eq!(smooth_path(&zigzag, 0.0), zigzag, "no smoothing leaves it as it is");
    assert!(smooth_path(&[], 0.5).is_empty());
}

#[test]
fn a_stroke_fills_the_columns_it_passes_and_redraws_what_it_crosses_again() {
    let display = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
    let mut columns = vec![None; 100];
    // From +range at the left to −range at x 50, then back to x 25 at 0 dB.
    let path = [Pos2::new(0.0, 0.0), Pos2::new(50.0, 100.0), Pos2::new(25.0, 50.0)];
    fill_columns(&mut columns, &path, display, display, 12.0);
    assert_eq!(columns[0], Some(12.0));
    assert!(columns[60].is_none(), "past the stroke nothing is drawn");
    assert!(columns[10].is_some_and(|g| g > 6.0), "the first pass is kept where it was not crossed again");
    assert!(columns[40].is_some_and(|g| g < -4.0), "the way back crosses x 25 – 50 again");
    // The pointer's gain at a column: the line runs where the pointer went, not a column away.
    assert!(columns[25].is_some_and(|g| g.abs() < 0.5));
    let coarse = coarse_columns(&columns);
    assert_eq!(coarse.len(), STROKE_COLUMNS);
    assert!(coarse[0].is_some() && coarse[STROKE_COLUMNS - 1].is_none());
}

#[test]
fn the_db_lines_follow_the_range() {
    assert_eq!(db_lines(3.0), [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0]);
    assert_eq!(db_lines(6.0), [-6.0, -4.0, -2.0, 0.0, 2.0, 4.0, 6.0]);
    assert_eq!(db_lines(12.0), [-12.0, -9.0, -6.0, -3.0, 0.0, 3.0, 6.0, 9.0, 12.0]);
    assert_eq!(db_lines(15.0), [-15.0, -12.0, -6.0, 0.0, 6.0, 12.0, 15.0]);
    assert_eq!(db_lines(30.0), [-30.0, -20.0, -10.0, 0.0, 10.0, 20.0, 30.0]);
    // A typed range keeps its own ends.
    assert_eq!(db_lines(7.5), [-7.5, -6.0, -4.0, -2.0, 0.0, 2.0, 4.0, 6.0, 7.5]);
}

/// The analyser's window is a whole Hann window: it starts and ends at nothing and peaks in the
/// middle, where half of one ended at full weight on the newest sample and spread a tone wide.
#[test]
fn the_analyser_window_is_a_whole_hann_window() {
    let window = hann(RING);
    assert!(window[0].abs() < 1e-6, "{}", window[0]);
    assert!((window[RING / 2] - 1.0).abs() < 1e-6, "{}", window[RING / 2]);
    assert!(window[RING - 1] < 1e-3, "the newest sample is weighed near nothing: {}", window[RING - 1]);
    assert!((window[RING / 4] - window[3 * RING / 4]).abs() < 1e-5, "symmetric about the middle");
}

/// A band's card goes over its dot, and where another band's dot is there, under it or beside it
/// instead, so it never hides a dot the pointer could go for.
#[test]
fn a_band_card_keeps_clear_of_the_other_dots() {
    let display = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 200.0));
    let at = Pos2::new(240.0, 120.0);
    let (alone, side) = card_rect(at, 6.0, display, &[]);
    assert_eq!(side, CardSide::Above);
    assert!(alone.bottom() < at.y, "over its dot: {alone:?}");
    let over = Pos2::new(250.0, 70.0);
    let (moved, side) = card_rect(at, 6.0, display, &[over]);
    assert_eq!(side, CardSide::Below);
    assert!(!moved.expand(6.0).contains(over), "clear of the dot above: {moved:?}");
    assert!(!moved.expand(6.0).contains(at), "and of its own: {moved:?}");
    assert_eq!(card_at(at, 6.0, display, CardSide::Below), moved, "the side places it");
    // With a dot on every side, it goes over its own dot as before.
    let around = [over, Pos2::new(240.0, 160.0), Pos2::new(320.0, 120.0), Pos2::new(160.0, 120.0)];
    assert_eq!(card_rect(at, 6.0, display, &around), (alone, CardSide::Above));
}

/// An EQ panel with a band heard alone that is not drawn in a frame (the track changed by a key
/// while the band was held) has the band let go: the window sends `device.audition` with band 0
/// while a player plays, and the panel drawn again starts with nothing heard (#1747).
#[test]
fn a_band_heard_alone_is_let_go_when_its_panel_is_not_drawn() {
    let held = |playing: bool| {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let state = egui::Id::unique("test-eq-state");
        let listening = PanelState { listening: Some(2), ..PanelState::default() };
        ctx.data_mut(|d| {
            d.insert_temp(state, KeptState { frame: 0, pass: 0, began: listening, state: listening });
            let heard = Heard { state, track: TrackId(1), target: json!(0), frame: 0 };
            d.insert_temp(egui::Id::unique(LISTENING), vec![heard]);
            if playing {
                d.insert_temp(egui::Id::unique("eq-spectrum"), Arc::new(MeterMonitor::default()));
            }
        });
        let mut actions = Vec::new();
        finish_listening(&ctx, &mut actions);
        let kept = ctx.data(|d| d.get_temp::<KeptState>(state)).map(|k| (k.began.listening, k.state.listening));
        (actions, kept)
    };
    let (actions, kept) = held(true);
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].id, "device.audition");
    assert_eq!(actions[0].params["band"], json!(0), "the whole EQ again");
    assert_eq!(kept, Some((None, None)), "drawn again, nothing heard");
    let (actions, kept) = held(false);
    assert!(actions.is_empty(), "no player, nothing to send: {actions:?}");
    assert_eq!(kept, Some((None, None)));
}

/// Shift pressed in the middle of a drag makes only the rest of it fine: the distance so far stays,
/// so the value does not jump; let go, the drag goes on at full speed from there (#1747).
#[test]
fn shift_in_the_middle_of_a_drag_scales_only_the_rest() {
    let (state, moved) = rescaled(None, Vec2::new(0.0, 40.0), 1.0);
    assert_eq!(moved, Vec2::new(0.0, 40.0));
    // Shift down at 40 points: still 40, then a tenth of what follows.
    let (state, moved) = rescaled(Some(state), Vec2::new(0.0, 40.0), 0.1);
    assert_eq!(moved, Vec2::new(0.0, 40.0), "no jump as Shift goes down");
    let (state, moved) = rescaled(Some(state), Vec2::new(0.0, 60.0), 0.1);
    assert!((moved.y - 42.0).abs() < 1e-4, "{moved:?}");
    // The same input again (a pass run again) gives the same distance.
    let (again, same) = rescaled(Some(state), Vec2::new(0.0, 60.0), 0.1);
    assert_eq!((again, same), (state, moved));
    // Shift up at 60: still 42, then full speed.
    let (state, moved) = rescaled(Some(state), Vec2::new(0.0, 60.0), 1.0);
    assert!((moved.y - 42.0).abs() < 1e-4, "no jump as Shift comes up: {moved:?}");
    let (_, moved) = rescaled(Some(state), Vec2::new(0.0, 70.0), 1.0);
    assert!((moved.y - 52.0).abs() < 1e-4, "{moved:?}");
}

/// A double-click makes a band whose shape follows the place: a cut at either end, a shelf just in
/// from it, a notch low in the curve's area, a bell elsewhere at the pointer's gain (#1745).
#[test]
fn a_new_bands_shape_follows_its_place() {
    let display = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 200.0));
    let plot = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 180.0));
    let at = |x: f32, y: f32| new_band_at(Pos2::new(x, y), display, plot, 12.0, 1.0);
    let kind = |x: f32, y: f32| at(x, y).0;
    assert_eq!(kind(30.0, 90.0), LOW_CUT, "the far left: a low cut");
    assert_eq!(kind(970.0, 90.0), HIGH_CUT, "the far right: a high cut");
    assert_eq!(kind(100.0, 60.0), 1, "just in from the left: a low shelf");
    assert_eq!(kind(900.0, 60.0), 4, "just in from the right: a high shelf");
    assert_eq!(kind(500.0, 170.0), 3, "low in the curve's area: a notch");
    let (bell, _, gain) = at(500.0, 45.0);
    assert_eq!(bell, 2, "elsewhere a bell");
    assert!((gain - 6.0).abs() < 1e-9, "at the pointer's gain: {gain}");
    assert_eq!(at(100.0, 45.0).2, 6.0, "a shelf takes the pointer's gain too");
    assert_eq!(at(500.0, 170.0).2, 0.0, "a notch has none");
}

/// With the piano axis shown a dragged dot lands on the nearest note (#1745).
#[test]
fn a_frequency_snaps_to_the_nearest_note_on_the_piano_axis() {
    assert!((nearest_note(445.0) - 440.0).abs() < 1e-9);
    assert!((nearest_note(460.0) - 466.163_761_518).abs() < 1e-6, "A#4");
    assert!((nearest_note(1_000.0) - 987.766_602_512).abs() < 1e-6, "B5");
    assert_eq!(on_note(445.0, false), 445.0, "without the piano, as it is");
    assert!((on_note(445.0, true) - 440.0).abs() < 1e-9);
}

/// A Shift-click selects the bands in use between the selected band's frequency and the clicked
/// one's, both included, wherever their numbers fall (#1745).
#[test]
fn a_shift_click_selects_the_bands_between_two_frequencies() {
    let mut parameters = panel_parameters();
    for (n, frequency, in_use) in
        [(1, 100.0, 1.0), (2, 5_000.0, 1.0), (3, 300.0, 1.0), (4, 1_000.0, 0.0), (5, 900.0, 1.0)]
    {
        set(&mut parameters, &format!("a{n}InUse"), in_use);
        set(&mut parameters, &format!("a{n}Frequency"), frequency);
    }
    for n in 6..=24 {
        set(&mut parameters, &format!("a{n}InUse"), 0.0);
    }
    let bands = bands(&parameters);
    assert_eq!(range_between(&bands, 0, 4), 0b10101, "bands 1, 3 and 5 (100 – 900 Hz); 4 is not in use");
    assert_eq!(range_between(&bands, 4, 0), 0b10101, "either way round");
    assert_eq!(range_between(&bands, 2, 2), 0b00100, "one band alone");
    // With band 5 modulated below band 1, range selection follows the visible live ordering.
    let band5 = parameters.iter_mut().find(|p| p.id == "a5Frequency").unwrap();
    band5.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 50.0,
        delta: -850.0,
        normalized_delta: -0.5,
        clamped: 0,
    });
    assert_eq!(range_between(&live_bands(&parameters), 0, 4), 0b10001, "live bands 1 and 5 (50 – 100 Hz)");
}

/// A cut's name carries its slope, a cut's Gain field is its Slope, typed in dB/octave onto the
/// nearest one there is (#1745).
#[test]
fn a_cuts_slope_is_named_and_typed_in_db_per_octave() {
    let mut parameters = panel_parameters();
    set(&mut parameters, "a1Type", LOW_CUT as f64);
    set(&mut parameters, "a1Slope", 7.0);
    let band = bands(&parameters)[0];
    assert_eq!(shape_name(&band), "Low Cut 72");
    assert_eq!(shape_name(&bands(&panel_parameters())[2]), "Bell", "a bell has no slope in its name");
    assert_eq!(field_text(SLOPE_FIELD, 6.0), "48 dB/oct");
    assert_eq!(parse_field(SLOPE_FIELD, "24"), Some(3.0));
    assert_eq!(parse_field(SLOPE_FIELD, "40"), Some(5.0), "40 lands on the nearer of 36 and 48: 36");
    assert_eq!(nearest_slope(45.0), 6, "45 on 48");
    assert_eq!(nearest_slope(200.0), 8, "past the steepest, the steepest");
}

/// Every resolution the analyser offers folds a tone onto its band at its level: a shorter
/// transform reads the newest samples alone and spreads the tone a little wider (#1745).
#[test]
fn every_resolution_folds_a_tone_onto_its_band() {
    let band_of_1k =
        ((1000.0f64 / FREQUENCY.0).ln() / (FREQUENCY.1 / FREQUENCY.0).ln() * ANALYSER_BANDS as f64).floor() as usize;
    for points in SPECTRUM_RESOLUTIONS {
        let window = hann(points);
        let sum = window.iter().sum::<f32>();
        let mut bins: Vec<rustfft::num_complex::Complex<f32>> = (0..points)
            .zip(window.iter())
            .map(|(n, &weight)| {
                let sample = 0.25 * (std::f64::consts::TAU * 1000.0 * n as f64 / 48_000.0).sin() as f32;
                rustfft::num_complex::Complex::new(sample * weight, 0.0)
            })
            .collect();
        rustfft::FftPlanner::<f32>::new().plan_fft_forward(points).process(&mut bins);
        let bands = fold(&bins, sum, 48_000.0);
        // At 1024 and 2048 points a bin is wider than a band at 1 kHz: the band reads between the
        // two bins around it, the window's scalloping (up to 1.4 dB) a little low.
        let within = if points < 4096 { 2.0 } else { 1.0 };
        assert!(
            (bands[band_of_1k] + 12.0).abs() < within,
            "{points} points: the 1 kHz band reads {}",
            bands[band_of_1k]
        );
        for (band, level) in bands.iter().enumerate() {
            if band.abs_diff(band_of_1k) > 6 {
                assert!(*level < -30.0, "{points} points: band {band} is {level} dB, far from a tone at 1 kHz");
            }
        }
    }
}

/// The overlap of the output and the external spectrum is marked where both are strong: within
/// 18 dB of their own loudest band and above the display's floor (#1745).
#[test]
fn the_overlap_is_where_both_spectra_are_strong() {
    let mut own = [-90.0; ANALYSER_BANDS];
    let mut external = [-90.0; ANALYSER_BANDS];
    own[10..30].fill(-20.0);
    own[20] = -10.0;
    own[26] = -40.0;
    external[25..40].fill(-15.0);
    external[35] = -12.0;
    let marked = overlap(&own, &external, -60.0);
    let at: Vec<usize> = (0..ANALYSER_BANDS).filter(|&band| marked[band] > 0.0).collect();
    assert_eq!(at, [25, 27, 28, 29], "both strong; band 26 is 30 dB under the output's loudest");
    assert!(
        overlap(&[-70.0; ANALYSER_BANDS], &[-70.0; ANALYSER_BANDS], -60.0).iter().all(|m| *m == 0.0),
        "below the floor"
    );
    // The heat: the weaker of the two against its own loudest. The output's −20 is 10 dB under
    // its −10 top, the external's −15 3 dB under its −12.
    assert!((marked[25] - (1.0 - 10.0 / 18.0) as f32).abs() < 1e-6, "{}", marked[25]);
    // Two spectra at their tops in the same band clash hardest.
    let peak = |band: usize| {
        let mut levels = [-90.0; ANALYSER_BANDS];
        levels[band] = -10.0;
        levels
    };
    assert_eq!(overlap(&peak(12), &peak(12), -60.0)[12], 1.0);
}

/// The overlap's mark runs from the theme's warning ink, a mild clash, to its error ink, a hard
/// one, as a heat map does.
#[test]
fn the_overlaps_heat_runs_from_warning_to_error() {
    let opaque = |c: Color32| {
        let [r, g, b, _] = c.to_array();
        [r, g, b]
    };
    let strength = ANALYSER_OVERLAP;
    assert_eq!(opaque(overlap_color(0.0)), opaque(crate::kit::element::warning_ink().gamma_multiply(strength)));
    assert_eq!(opaque(overlap_color(1.0)), opaque(crate::kit::element::error_ink().gamma_multiply(strength)));
}

/// One panel at a time shows its external spectrum: the external row watches one device. The
/// panel that chose an EQ last has it; once it is no longer drawn (a frame missed) or no longer
/// wants one, the next panel that wants one takes it (#1745).
#[test]
fn one_panel_at_a_time_shows_its_external_spectrum() {
    let ctx = egui::Context::default();
    let (a, b) = (egui::Id::unique("panel a"), egui::Id::unique("panel b"));
    let frame = |run: &mut dyn FnMut(&egui::Context)| {
        ctx.run_ui(egui::RawInput::default(), |ui| run(ui.ctx())).textures_delta.clear();
    };
    frame(&mut |ctx| {
        assert!(external_owner(ctx, a, true), "the first that wants one");
        assert!(!external_owner(ctx, b, true), "the second waits");
    });
    // Panel a is not drawn: it keeps the row for a frame, then b takes it.
    frame(&mut |ctx| assert!(!external_owner(ctx, b, true)));
    frame(&mut |ctx| assert!(external_owner(ctx, b, true), "a was not drawn"));
    // Panel a chooses an EQ again: it takes the row at once.
    frame(&mut |ctx| {
        take_external(ctx, a);
        assert!(shows_external(ctx, a));
        assert!(!external_owner(ctx, b, true));
        assert!(external_owner(ctx, a, true));
    });
    // Panel a lets its external EQ go: b takes the row in the same frame.
    frame(&mut |ctx| {
        assert!(!external_owner(ctx, a, false));
        assert!(external_owner(ctx, b, true));
    });
}

/// Every EQ on a chain's top level is offered as an external spectrum, named by its track and
/// itself; a device that is no EQ is not, and the list is built again only when its key moves
/// (#1745).
#[test]
fn every_top_level_eq_is_offered_as_an_external_spectrum() {
    use suhina_engine::model::{Device, DeviceKind};
    let mut project = crate::demo::demo_project();
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    project.channels[0].devices.push(Device::new("Tone", DeviceKind::Builtin("eq".into())));
    let track = project.tracks.iter().find(|t| t.channel == Some(project.channels[0].id)).cloned().unwrap();
    let list = externals(&project);
    assert_eq!(list, [External { track: track.id.0, device: 1, name: format!("{} · Tone", track.name) }]);
    let ctx = egui::Context::default();
    publish_externals(&ctx, Some(&project), (1, Some(0)));
    project.channels[0].devices.clear();
    publish_externals(&ctx, Some(&project), (1, Some(0)));
    let kept = ctx.data(|d| d.get_temp::<ExternalList>(egui::Id::unique(EXTERNALS))).map(|(_, l)| l.len());
    assert_eq!(kept, Some(1), "the same key keeps the list");
    publish_externals(&ctx, Some(&project), (2, Some(0)));
    let kept = ctx.data(|d| d.get_temp::<ExternalList>(egui::Id::unique(EXTERNALS))).map(|(_, l)| l.len());
    assert_eq!(kept, Some(0), "a new revision builds it again");
}

/// The device's live response is read by placement: each of the five parts, at any frequency
/// between its points, and added to a curve for the placements it hears (#1746).
#[test]
fn the_live_response_is_read_by_placement() {
    let points = suhina_device_eq::LIVE_RESPONSE_POINTS;
    let mut response = vec![0.0f32; 5 * points];
    response[points..2 * points].fill(-6.0);
    response[3 * points + points / 2] = -9.0;
    let frequencies = grid();
    let places = live_by_place(&response, &frequencies);
    assert_eq!(places.len(), 5);
    assert!(places[0].iter().all(|v| *v == 0.0), "nothing on the stereo bands");
    assert!(places[1].iter().all(|v| (*v + 6.0).abs() < 1e-9), "−6 dB on the left");
    assert!(places[3].iter().any(|v| *v < -4.0), "the mid's narrow cut shows");
    let mut curve = vec![1.0; frequencies.len()];
    add_live(&mut curve, Some(&places), &[0, 1]);
    assert!(curve.iter().all(|v| (*v + 5.0).abs() < 1e-9), "the left curve hears the stereo and the left");
}

/// The Gain dial's ring turns as the dial's pointer does: from 135° left of the top at 0 to 135°
/// right of it at 1, on its radius, and runs either way (#1746).
#[test]
fn a_dials_ring_turns_with_its_pointer() {
    let center = Pos2::new(50.0, 50.0);
    let ring = dial_arc(center, 10.0, 0.0, 1.0);
    let (first, last) = (ring[0], ring[ring.len() - 1]);
    let left = Pos2::new(50.0 - 10.0 * 0.5f32.sqrt(), 50.0 + 10.0 * 0.5f32.sqrt());
    assert!(first.distance(left) < 1e-3, "{first:?}");
    assert!(last.distance(Pos2::new(50.0 + 10.0 * 0.5f32.sqrt(), 50.0 + 10.0 * 0.5f32.sqrt())) < 1e-3, "{last:?}");
    assert!(ring.iter().all(|p| (p.distance(center) - 10.0).abs() < 1e-3), "on the radius");
    let top = dial_arc(center, 10.0, 0.5, 0.5);
    assert!(top.iter().all(|p| p.distance(Pos2::new(50.0, 40.0)) < 1e-3), "the middle at the top");
    let down = dial_arc(center, 10.0, 0.75, 0.25);
    assert!(down[0].x > 50.0 && down[down.len() - 1].x < 50.0, "a cut runs back from the gain");
}

/// The drawn live cut follows the device's over `LIVE_GLIDE` instead of jumping to each hop's
/// (#1746): none of the way at once, about two thirds of it in that time, all of it soon after.
#[test]
fn the_live_cut_glides_to_the_devices() {
    let (shown, to) = ([0.0f32, -6.0], [-6.0f32, 0.0]);
    assert_eq!(glide(&shown, &to, 0.0), shown.to_vec());
    let partway = glide(&shown, &to, LIVE_GLIDE);
    assert!((partway[0] + 6.0 * (1.0 - (-1.0f32).exp())).abs() < 1e-4, "{partway:?}");
    assert!((partway[1] + 6.0 * (-1.0f32).exp()).abs() < 1e-4, "{partway:?}");
    let settled = glide(&shown, &to, 1.0);
    assert!(settled.iter().zip(to).all(|(a, b)| (a - b).abs() < 0.01), "{settled:?}");
}

/// A line of more points than pixels is drawn with the highest point of each pixel column, and
/// its first and last: the peaks stay, and the frame carries no more triangles than show.
#[test]
fn a_dense_line_keeps_one_point_a_pixel_and_its_peaks() {
    let line: Vec<Pos2> = (0..400).map(|i| Pos2::new(i as f32 * 0.25, if i == 201 { 5.0 } else { 50.0 })).collect();
    let kept = per_pixel(&line);
    assert!(kept.len() <= 101, "{} points for 100 columns", kept.len());
    assert!(kept.contains(&201), "the peak stays");
    assert_eq!(kept.first(), Some(&0));
    assert_eq!(kept.last(), Some(&399));
    let sparse: Vec<Pos2> = (0..10).map(|i| Pos2::new(i as f32 * 3.0, 1.0)).collect();
    assert_eq!(per_pixel(&sparse), (0..10).collect::<Vec<_>>(), "a sparse line keeps every point");
}

/// The glide asks for frames only while what is left of it would show: a cut a tenth of a dB
/// away on a display where half a pixel is 0.2 dB draws nothing new.
#[test]
fn the_glide_asks_for_frames_only_while_it_shows() {
    assert!(still_moving(&[0.0, -3.0], &[0.0, -2.0], 0.2));
    assert!(!still_moving(&[0.0, -3.0], &[0.05, -2.9], 0.2));
}

/// The analyser's settings in a low strip go on in columns side by side rather than past its
/// bottom: all seven rows in one column while they fit, fewer per column as it gets lower.
#[test]
fn the_analysers_settings_go_on_in_columns_where_the_strip_is_low() {
    let whole = 24.0 + SPECTRUM_ROWS as f32 * SPECTRUM_ROW + 6.0;
    assert_eq!(spectrum_columns(whole), (SPECTRUM_ROWS, 1));
    assert_eq!(spectrum_columns(whole + 200.0), (SPECTRUM_ROWS, 1));
    assert_eq!(spectrum_columns(30.0 + 3.0 * SPECTRUM_ROW), (3, 3));
    assert_eq!(spectrum_columns(30.0 + 4.0 * SPECTRUM_ROW), (4, 2));
    assert_eq!(spectrum_columns(10.0), (1, SPECTRUM_ROWS), "too low for a row: one a column");
}

/// Frozen, the analyser holds its spectrum as it was when Freeze came on: a louder reading does
/// not raise it, a quieter one does not lower it; unfrozen, it follows again.
#[test]
fn a_frozen_analyser_holds_its_spectrum_still() {
    let follower = AttackRelease::new(ANALYSER_ATTACK, 0.3, 60.0);
    let mut levels = [-40.0f32; ANALYSER_BANDS];
    step_levels(&mut levels, &[-10.0; ANALYSER_BANDS], true, &follower);
    assert_eq!(levels, [-40.0; ANALYSER_BANDS], "a louder reading leaves it");
    step_levels(&mut levels, &[-90.0; ANALYSER_BANDS], true, &follower);
    assert_eq!(levels, [-40.0; ANALYSER_BANDS], "a quieter one too");
    step_levels(&mut levels, &[-10.0; ANALYSER_BANDS], false, &follower);
    assert!(levels.iter().all(|l| *l > -40.0), "unfrozen, it rises again");
}

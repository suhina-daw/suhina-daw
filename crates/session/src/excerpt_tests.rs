// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const RATE: u32 = 8000;
const HOUR: u64 = 3600 * RATE as u64;

#[test]
fn a_source_longer_than_an_hour_is_measured_up_to_the_limit_when_no_duration_is_given() {
    let range = Selection::new((0.0, None), RATE, 2 * HOUR, false).unwrap();
    assert_eq!((range.start, range.end), (0, HOUR));
    let described = range.describe(&json!({"sample": "long.wav"}), Vec::new());
    assert!(described["next_start"].is_null(), "a start at the limit would be refused");
    assert_eq!(described["warnings"].as_array().unwrap().len(), 1);
    assert!(described["warnings"][0].as_str().unwrap().contains("one hour"));
}

#[test]
fn a_source_of_exactly_an_hour_is_measured_whole_without_a_warning() {
    let range = Selection::new((0.0, None), RATE, HOUR, false).unwrap();
    assert_eq!((range.start, range.end), (0, HOUR));
    let described = range.describe(&json!({}), Vec::new());
    assert!(described["warnings"].as_array().unwrap().is_empty());
    assert!(described["next_start"].is_null());
}

#[test]
fn a_duration_that_ends_past_the_hour_is_still_refused() {
    assert!(Selection::new((3599.0, Some(2.0)), RATE, 2 * HOUR, false).is_err());
}

#[test]
fn a_shorter_window_of_a_long_source_names_where_the_next_one_starts() {
    let range = Selection::new((0.0, Some(1.0)), RATE, 2 * HOUR, false).unwrap();
    let described = range.describe(&json!({"seconds": 1.0}), Vec::new());
    assert_eq!(described["next_start"], 1.0);
    assert!(described["warnings"].as_array().unwrap().is_empty());
}

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::app::project_dialog::Lists;
use crate::app::start_panel::{self, AudioSummary, StartChoice, StartState};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::time::SystemTime;

fn build() -> Build {
    Build {
        version: "0.0.1-nightly.20261106+abcdef1".into(),
        url: "https://example.invalid/suhina.zip".into(),
        size: 1_000_000,
        sha256: None,
        needs_sign_in: false,
        pr: None,
        commit: "abcdef1".into(),
        created: "2026-11-06T02:00:00Z".into(),
        page: "https://example.invalid/nightly".into(),
    }
}

/// What the start panel and the dialog drawn over it chose.
type Chosen = (Option<StartChoice>, Option<Choice>);

/// The window with no project open: the start panel with its update line for `phase`, and
/// Help › Check for updates… open over it, drawn in that order as the window draws them.
fn start_panel_under_the_dialog(phase: Phase) -> Harness<'static, Chosen> {
    let updates = Updates::default();
    let audio = AudioSummary { device: "Speakers".into(), sample_rate: "48000 Hz".into(), buffer: "256".into() };
    let mut state = StartState::default();
    Harness::builder().allow_missing_glyphs().with_size(Vec2::new(1000.0, 700.0)).build_ui_state(
        move |ui, (start, dialog): &mut Chosen| {
            let _frame = crate::kit::native_css::frame_with_motion(ui, false);
            let area = ui.max_rect();
            let notice = notice_of(phase.clone());
            let lists = Lists::default();
            if let Some(choice) = start_panel::show(
                ui,
                area,
                &mut state,
                &lists,
                &audio,
                VERSION,
                notice.as_ref(),
                SystemTime::UNIX_EPOCH,
            ) {
                *start = Some(choice);
            }
            if let Some(choice) = updates.dialog(ui.ctx(), area, Channel::Nightly, phase.clone()) {
                *dialog = Some(choice);
            }
        },
        (None, None),
    )
}

/// Clicks the dialog's button labelled `label`: the start panel's line has one of the same
/// label, nearer the top of the window.
fn click_the_dialogs(harness: &mut Harness<'static, Chosen>, label: &str) {
    harness.run();
    let lowest = harness.query_all_by_label(label).max_by(|a, b| a.rect().bottom().total_cmp(&b.rect().bottom()));
    lowest.unwrap_or_else(|| panic!("no {label} button")).click();
    harness.run();
}

/// #1229: with no project open, the start panel's update line and the dialog both show the
/// phase's button; a click on the dialog's reaches the dialog, not the panel under it.
#[test]
fn the_dialogs_update_buttons_work_over_the_start_panels_line() {
    for (phase, label, expected) in [
        (
            Phase::Checked { newer: Some(build()), builds: vec![build()] },
            "Download update now",
            Choice::Install(build()),
        ),
        (Phase::Installed(build()), "Restart now", Choice::Restart),
        (
            Phase::InstallFailed { build: build(), reason: "no connection".into() },
            "Try again",
            Choice::Install(build()),
        ),
    ] {
        let mut harness = start_panel_under_the_dialog(phase);
        assert_eq!(harness.query_all_by_label(label).count(), 2, "{label} on the start panel and in the dialog");
        click_the_dialogs(&mut harness, label);
        assert_eq!(harness.state(), &(None, Some(expected)), "{label}");
    }
}

/// The bar over an open project for `phase`, and what was chosen in it.
fn bar(phase: Phase) -> Harness<'static, Option<BarChoice>> {
    Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(1000.0, crate::kit::theme::ROW + 12.0))
        .build_ui_state(
            move |ui, chosen: &mut Option<BarChoice>| {
                if let Some(choice) = bar_line(ui, ui.max_rect(), phase.clone()) {
                    *chosen = Some(choice);
                }
            },
            None,
        )
}

/// A newer nightly is named as one in the bar over an open project, with its button, its page and
/// *Later*.
#[test]
fn a_newer_nightly_is_offered_in_the_bar_over_a_project() {
    let offer = Phase::Checked { newer: Some(build()), builds: vec![build()] };
    let text = notice_of(offer.clone()).map(|n| n.text).unwrap_or_default();
    assert_eq!(text, "New nightly available: Suhina 0.0.1-nightly.20261106+abcdef1");
    let mut harness = bar(offer);
    harness.run();
    harness.get_by_label("Download update now").click();
    harness.run();
    assert_eq!(harness.state(), &Some(BarChoice::Button));
    harness.get_by_label("What's new in the new version").click();
    harness.run();
    assert_eq!(harness.state(), &Some(BarChoice::Page(build().page)));
    harness.get_by_label("Hide the update offer").click();
    harness.run();
    assert_eq!(harness.state(), &Some(BarChoice::Later));
}

/// An installed update and a failed one can be put away with *Later* too; a download or an
/// install has nothing to put off.
#[test]
fn the_bar_has_later_while_it_waits_on_the_person() {
    for (phase, label) in [
        (Phase::Installed(build()), "Restart later"),
        (Phase::InstallFailed { build: build(), reason: "no space".into() }, "Hide the failed update"),
    ] {
        let mut harness = bar(phase);
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(harness.state(), &Some(BarChoice::Later), "{label}");
    }
    for phase in [Phase::Downloading { build: build(), done: 0 }, Phase::Installing(build())] {
        let mut harness = bar(phase.clone());
        harness.run();
        for label in ["Hide the update offer", "Restart later", "Hide the failed update"] {
            assert!(harness.query_by_label(label).is_none(), "{label} in {phase:?}");
        }
    }
}

/// A test build is not called a nightly.
#[test]
fn a_newer_test_build_is_named_as_one() {
    let test_build = Build { pr: Some(663), ..build() };
    let notice = notice_of(Phase::Checked { newer: Some(test_build.clone()), builds: vec![test_build] });
    let text = notice.map(|n| n.text).unwrap_or_default();
    assert!(text.starts_with("New test build available: the test build of #663"), "{text}");
}

/// *Later* hides the offer of that build only; a download or a failure shows again, and the bar has
/// nothing to show while nothing is newer.
#[test]
fn later_hides_only_the_offer_it_was_pressed_on() {
    let mut updates = Updates::default();
    let offer = Phase::Checked { newer: Some(build()), builds: vec![build()] };
    assert!(updates.bar_shows_for(&offer));
    updates.later(offer.clone());
    assert!(!updates.bar_shows_for(&offer));
    let newer = Build { version: "0.0.1-nightly.20261107+1234567".into(), ..build() };
    assert!(updates.bar_shows_for(&Phase::Checked { newer: Some(newer.clone()), builds: vec![newer] }));
    assert!(updates.bar_shows_for(&Phase::InstallFailed { build: build(), reason: "no space".into() }));
    assert!(updates.bar_shows_for(&Phase::Installed(build())));
    assert!(!updates.bar_shows_for(&Phase::Checked { newer: None, builds: vec![build()] }));
    // A nightly without a build for this system has nothing to offer.
    assert!(!updates.bar_shows_for(&Phase::NoPackage { version: build().version }));
    assert!(!updates.bar_shows_for(&Phase::Idle));
}

/// *Later* on an installed or failed update hides that state only: a new failure, a new install
/// or a new offer shows again.
#[test]
fn later_hides_an_installed_or_failed_update_until_the_updater_moves_on() {
    let mut updates = Updates::default();
    let installed = Phase::Installed(build());
    updates.later(installed.clone());
    assert!(!updates.bar_shows_for(&installed));
    let failed = Phase::InstallFailed { build: build(), reason: "no space".into() };
    assert!(updates.bar_shows_for(&failed));
    updates.later(failed.clone());
    assert!(!updates.bar_shows_for(&failed));
    assert!(updates.bar_shows_for(&Phase::InstallFailed { build: build(), reason: "no connection".into() }));
    assert!(updates.bar_shows_for(&Phase::Checked { newer: Some(build()), builds: vec![build()] }));
}

/// #1229 again: when the install cannot start (a test build with no gh sign-in), the bar's and the
/// start panel's button opens Help › Check for updates…, which says why and offers *Connect
/// Suhina to your gh*, instead of doing nothing.
#[test]
fn a_press_that_cannot_install_opens_the_dialog_with_the_reason() {
    let mut updates = Updates::default();
    let test_build = Build { pr: Some(663), needs_sign_in: true, ..build() };
    let offer = Phase::Checked { newer: Some(test_build.clone()), builds: vec![test_build] };
    assert_eq!(updates.pressed(&egui::Context::default(), offer), None);
    assert!(updates.open);
    assert!(updates.note.as_deref().is_some_and(|note| note.contains("gh")), "{:?}", updates.note);
}

/// `progress-fill` is read inside the `progress` bar it is the done part of, so a rule for
/// `progress progress-fill` reaches the fill of the start page's update line and of the update
/// dialog (#1440 review).
#[test]
fn a_descendant_rule_reaches_the_progress_fill() {
    let fill = egui::Color32::from_rgb(0x13, 0x57, 0x99);
    let css = "progress progress-fill { background-color: #135799; }";
    crate::kit::skin::configure(&crate::kit::skin::Skin { css: Some(css.into()), ..Default::default() });
    let mut harness = start_panel_under_the_dialog(Phase::Downloading { build: build(), done: 500_000 });
    for _ in 0..4 {
        harness.step();
    }
    fn walk(shape: &egui::Shape, fill: egui::Color32, count: &mut usize) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, fill, count)),
            egui::Shape::Rect(rect) if rect.fill == fill => *count += 1,
            _ => {}
        }
    }
    let mut count = 0;
    harness.output().shapes.iter().for_each(|shape| walk(&shape.shape, fill, &mut count));
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    assert!(count >= 2, "the line's fill and the dialog's fill take the rule: {count}");
}

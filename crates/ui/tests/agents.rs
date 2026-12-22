// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Agents in the window (ADR 0028): the person allows or denies each one that connects, may
//! remember that decision until the last project closes or agents are disconnected or turned
//! off, and disconnects one from the control bar.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, kit::theme};

fn window(app: App) -> Harness<'static, App> {
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .with_step_dt(0.25)
        .with_max_steps(4)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness
}

fn demo_app() -> App {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(demo_project()), &[]);
    app
}

/// `demo_app` with agents turned on, as the person has them when a question is shown.
fn agents_app() -> App {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.agents = true;
    app.set_settings(&egui::Context::default(), settings);
    app
}

#[test]
fn the_person_allows_or_denies_each_agent_that_connects() {
    let mut app = demo_app();
    app.ask_agent(7, "Claude Code".into());
    app.ask_agent(8, "Other agent".into());
    let mut harness = window(app);
    // One question at a time, the first first.
    assert!(harness.query_by_label("Allow Other agent").is_none());
    harness.get_by_label("Allow Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, true)]);
    harness.get_by_label("Deny Other agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(8, false)]);
    assert!(harness.query_by_label("Deny Other agent").is_none(), "no question is left");
}

#[test]
fn a_question_goes_away_when_its_agent_leaves() {
    let mut app = demo_app();
    app.ask_agent(3, "Claude Code".into());
    app.agent_gone(3);
    let harness = window(app);
    assert!(harness.query_by_label("Allow Claude Code").is_none());
}

#[test]
fn an_agent_let_in_shows_in_the_control_bar_and_a_click_disconnects_it() {
    let mut app = demo_app();
    app.set_agents(vec![(5, "Claude Code".into())]);
    let mut harness = window(app);
    harness.get_by_label("Disconnect Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![5]);
}

#[test]
fn remembering_allow_answers_later_agents_until_a_disconnect_or_the_last_project_closes() {
    let mut app = agents_app();
    app.ask_agent(7, "Claude Code".into());
    let mut harness = window(app);
    assert!(harness.query_by_label("Remember decision").is_some());
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, true)]);

    // A later connection is allowed without a question.
    harness.state_mut().ask_agent(8, "Other agent".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(8, true)]);
    assert!(harness.query_by_label("Allow Other agent").is_none(), "no question was shown");

    // Disconnecting forgets the remembered answer.
    harness.state_mut().set_agents(vec![(8, "Other agent".into())]);
    harness.run();
    harness.get_by_label("Disconnect Other agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![8]);
    harness.state_mut().ask_agent(9, "Third agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Third agent").is_some(), "the question is back");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Without the box ticked, the next connection asks again.
    harness.get_by_label("Allow Third agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(9, true)]);
    harness.state_mut().ask_agent(10, "Fourth agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Fourth agent").is_some(), "unticked does not remember");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Tick it once more, and closing the last project forgets the remembered answer.
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Fourth agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(10, true)]);
    let id = harness.state().projects().active().expect("open project");
    harness.state_mut().projects_mut().execute("project.close", &json!({"project": id.0})).unwrap();
    harness.run();
    harness.state_mut().ask_agent(11, "Fifth agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Fifth agent").is_some(), "closing the last project forgets it");
    assert!(harness.state_mut().take_agent_answers().is_empty());
}

#[test]
fn remembering_deny_answers_later_agents_without_asking() {
    let mut app = agents_app();
    app.ask_agent(7, "Claude Code".into());
    app.ask_agent(8, "Other agent".into());
    let mut harness = window(app);
    assert!(harness.query_by_label("Allow Other agent").is_none(), "one question at a time");
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Deny Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, false), (8, false)]);
    assert!(harness.query_by_label("Deny Other agent").is_none(), "the waiting question is answered too");
    harness.state_mut().ask_agent(9, "Later".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(9, false)]);
    assert!(harness.query_by_label("Allow Later").is_none());
}

#[test]
fn turning_agents_off_forgets_a_remembered_decision() {
    let mut app = agents_app();
    app.ask_agent(1, "Helper".into());
    let mut harness = window(app);
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Helper").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(1, true)]);
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.agents = false;
    harness.state_mut().set_settings(&ctx, settings.clone());
    harness.run();
    settings.agents = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.state_mut().ask_agent(2, "Later".into());
    harness.run();
    assert!(harness.query_by_label("Allow Later").is_some(), "the question is back");
    assert!(harness.state_mut().take_agent_answers().is_empty());
}

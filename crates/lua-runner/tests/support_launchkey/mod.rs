// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A stand-in Suhina for the shipped Launchkey 61 MK4 program's tests: the script runs in a
//! plain Lua state against `fake_suhina.lua`, a `suhina` table that records the commands and
//! send-backs it makes. A test drives it in Lua (`fake.ports`, `fake.state`, `fake.cc`, …) and
//! checks what it recorded with Lua's `assert`, so a failure names the check that failed. No
//! socket, no clock.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)] // a test harness

use mlua::Lua;

pub struct Fake {
    lua: Lua,
}

impl Fake {
    /// Loads the stand-in, then runs the script's chunk, as the runner does at start-up.
    pub fn new(script: &str) -> Self {
        let lua = Lua::new();
        let fake: mlua::Table = lua.load(include_str!("fake_suhina.lua")).set_name("fake_suhina.lua").eval().unwrap();
        lua.globals().set("fake", fake).unwrap();
        lua.load(script).set_name("script.lua").exec().unwrap();
        Self { lua }
    }

    /// Runs Lua against the stand-in; a failed `assert` fails the test with its message.
    pub fn run(&self, code: &str) {
        if let Err(error) = self.lua.load(code).set_name("check").exec() {
            panic!("{error}");
        }
    }
}

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn macos_and_windows_open_their_own_settings_whatever_the_variable_says() {
    for env in [None, Some(""), Some("other-program")] {
        assert_eq!(command(Platform::MacOs, env), Ok(Some(words(&["open", "x-apple.systempreferences:"]))));
        assert_eq!(command(Platform::Windows, env), Ok(Some(words(&["explorer", "ms-settings:"]))));
        assert!(available(Platform::MacOs, env));
        assert!(available(Platform::Windows, env));
    }
}

#[test]
fn elsewhere_the_entry_is_hidden_while_the_variable_is_unset_or_blank() {
    for env in [None, Some(""), Some("   \t ")] {
        assert_eq!(command(Platform::Other, env), Ok(None), "{env:?}");
        assert!(!available(Platform::Other, env), "{env:?}");
    }
}

#[test]
fn elsewhere_the_variable_is_split_like_a_shell_would_and_run_without_one() {
    assert_eq!(
        command(Platform::Other, Some("  gnome-control-center   sound ")),
        Ok(Some(words(&["gnome-control-center", "sound"])))
    );
    assert_eq!(
        command(Platform::Other, Some(r#"'/opt/my settings/run' --page "a \"b\"" c\ d '$HOME;rm'"#)),
        Ok(Some(words(&["/opt/my settings/run", "--page", "a \"b\"", "c d", "$HOME;rm"])))
    );
    assert!(available(Platform::Other, Some("systemsettings")));
}

#[test]
fn a_malformed_variable_keeps_the_entry_and_says_what_is_wrong() {
    for line in ["prog 'open", "prog \"open", "prog \\"] {
        let error = command(Platform::Other, Some(line)).expect_err(line);
        assert!(error.starts_with(ENV), "{error}");
        assert!(available(Platform::Other, Some(line)));
    }
}

#[test]
fn split_keeps_empty_quoted_words_and_literal_backslashes_in_double_quotes() {
    assert_eq!(split("a '' \"\" b"), Ok(words(&["a", "", "", "b"])));
    assert_eq!(split(r#""a\nb" 'c\d'"#), Ok(words(&["a\\nb", "c\\d"])));
    assert_eq!(split("one\\\ntwo"), Ok(words(&["onetwo"])));
    assert_eq!(split(""), Ok(Vec::new()));
}

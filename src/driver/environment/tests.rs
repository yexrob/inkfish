use super::color_level;
use crate::ColorLevel::{Ansi256, Basic, None as NoColor, TrueColor};

#[test]
fn color_rules() {
    // Every supports-color decision is otherwise invisible to frame tests,
    // which supply their own color level rather than reading the environment.
    for (env, expected) in [
        (
            vec![("FORCE_COLOR", "false"), ("TERM", "xterm-kitty")],
            NoColor,
        ),
        (
            vec![("FORCE_COLOR", "true"), ("COLORTERM", "truecolor")],
            TrueColor,
        ),
        (vec![("FORCE_COLOR", "")], Basic),
        (
            vec![("FORCE_COLOR", "0002"), ("TERM", "xterm-kitty")],
            Ansi256,
        ),
        (vec![("FORCE_COLOR", "invalid"), ("TERM", "xterm")], Basic),
        (vec![("TF_BUILD", ""), ("AGENT_NAME", "")], Basic),
        (
            vec![("TERM", "dumb"), ("CI", "true"), ("GITHUB_ACTIONS", "true")],
            NoColor,
        ),
        (vec![("CI", "false"), ("GITHUB_ACTIONS", "")], TrueColor),
        (vec![("CI", "true"), ("TRAVIS", "")], Basic),
        (vec![("CI", "true"), ("CI_NAME", "codeship")], Basic),
        (vec![("CI", "true"), ("COLORTERM", "truecolor")], NoColor),
        (vec![("TEAMCITY_VERSION", "9.01.0")], Basic),
        (vec![("TEAMCITY_VERSION", "10.0")], Basic),
        (
            vec![("TEAMCITY_VERSION", "9.0.0"), ("FORCE_COLOR", "true")],
            NoColor,
        ),
        (vec![("COLORTERM", "truecolor")], TrueColor),
        (vec![("TERM", "xterm-kitty")], TrueColor),
        (vec![("TERM", "xterm-ghostty")], TrueColor),
        (vec![("TERM", "wezterm")], TrueColor),
        (
            vec![
                ("TERM_PROGRAM", "iTerm.app"),
                ("TERM_PROGRAM_VERSION", "3.0"),
            ],
            TrueColor,
        ),
        (vec![("TERM_PROGRAM", "iTerm.app")], Ansi256),
        (vec![("TERM_PROGRAM", "Apple_Terminal")], Ansi256),
        (
            vec![("TERM_PROGRAM", "unknown"), ("TERM", "XTERM-256COLOR")],
            Ansi256,
        ),
        (vec![("TERM", "screen")], Basic),
        (vec![("TERM", "my-ansi-terminal")], Basic),
        (vec![("COLORTERM", "")], Basic),
        (vec![], NoColor),
    ] {
        assert_eq!(
            color_level(false, |key| env
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())),
            expected,
            "{env:?}"
        );
    }
}

#[test]
fn graphics_excludes_terminals_without_unicode_placeholders() {
    for (program, konsole, allowed) in [
        (None, None, true),
        (Some("WezTerm"), None, false),
        (Some("ghostty"), None, true),
        (None, Some(""), false),
    ] {
        assert_eq!(
            super::graphics_allowed(|key| match key {
                "TERM_PROGRAM" => program.map(str::to_owned),
                "KONSOLE_VERSION" => konsole.map(str::to_owned),
                _ => None,
            }),
            allowed
        );
    }
}

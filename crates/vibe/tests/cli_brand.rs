#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Brand output: glyph layout under colour, the stable text without it, `--json` untouched.
mod common;
use common::Home;

const FORCE: [(&str, &str); 3] = [
    ("CLICOLOR_FORCE", "1"),
    ("COLORTERM", "truecolor"),
    ("LC_ALL", "C.UTF-8"),
];

fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn help_is_plain_and_grouped_without_a_tty() {
    let home = Home::new("brand-help");
    let out = home.vibe(&["--help"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    assert!(!text.contains('\x1b'), "{text}");
    assert!(text.starts_with("vibe/kit "), "{text}");
    for row in [
        "USAGE  vibe <command> [flags]",
        "SET UP   install - uninstall - doctor",
        "WORK     spec - flow - review - task",
        "CONFIG   config",
        "Docs and issues: github.com/LennardZuendorf/vibe",
    ] {
        assert!(text.contains(row), "{row}\n{text}");
    }
    assert!(!text.contains("hook"), "{text}");
    assert!(
        home.vibe(&["hook", "--help"], &[]).code == 0,
        "hook stays callable"
    );
}

#[test]
fn help_takes_volt_under_forced_colour() {
    let home = Home::new("brand-help-colour");
    let out = home.vibe(&["--help"], &FORCE);
    let text = out.text();
    assert!(
        text.contains("\x1b[1;38;2;212;255;0mUSAGE\x1b[0m"),
        "{text:?}"
    );
    assert!(strip_ansi(&text).contains("SET UP   install \u{b7} uninstall \u{b7} doctor"));
}

#[test]
fn no_color_beats_force_and_no_args_still_exit_two() {
    let home = Home::new("brand-no-color");
    let mut env = FORCE.to_vec();
    env.push(("NO_COLOR", "1"));
    assert!(!home.vibe(&["--help"], &env).text().contains('\x1b'));
    let none = home.vibe(&[], &[]);
    assert_eq!(none.code, 2);
    assert!(none.stderr.contains("USAGE"), "{}", none.stderr);
}

#[test]
fn doctor_uses_glyphs_under_colour_and_stable_text_without() {
    let home = Home::new("brand-doctor");
    let plain = home.vibe(&["doctor"], &[]).text();
    assert!(plain.lines().any(|l| l == "store ok"), "{plain}");
    let rich = home.vibe(&["doctor"], &FORCE).text();
    let flat = strip_ansi(&rich);
    assert!(flat.lines().any(|l| l == "\u{2713} store"), "{flat}");
    assert!(
        flat.lines().any(|l| l.starts_with("\u{b7} codex")),
        "{flat}"
    );
    assert!(rich.contains("\x1b[38;2;212;255;0m\u{2713}"), "{rich:?}");
    let ascii = home.vibe(&["doctor"], &[("CLICOLOR_FORCE", "1")]);
    assert!(
        strip_ansi(&ascii.text()).lines().any(|l| l == "ok store"),
        "{}",
        ascii.text()
    );
}

#[test]
fn config_status_and_install_plan_use_glyphs_under_colour() {
    let home = Home::new("brand-status");
    let status = strip_ansi(&home.vibe(&["config", "status"], &FORCE).text());
    assert!(status.lines().next() == Some("\u{2713} store"), "{status}");
    let dry = strip_ansi(&home.vibe(&["install", "--dry-run"], &FORCE).text());
    assert!(
        dry.lines().any(|l| l.starts_with("\u{b7} would write ")),
        "{dry}"
    );
    assert!(
        dry.lines()
            .any(|l| l.starts_with("\u{b7} codex: not detected")),
        "{dry}"
    );
}

#[test]
fn json_is_never_styled() {
    let home = Home::new("brand-json");
    for args in [&["doctor", "--json"][..], &["config", "status", "--json"]] {
        let plain = home.vibe(args, &[]);
        let forced = home.vibe(args, &FORCE);
        assert!(!forced.text().contains('\x1b'), "{args:?}");
        assert_eq!(plain.text(), forced.text(), "{args:?}");
    }
}

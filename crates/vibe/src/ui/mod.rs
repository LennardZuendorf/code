//! Terminal presentation: the glyph and colour system from the brand guide.
pub mod style;

use style::{PAPER, Style, VOLT};

const TAGLINE: &str = "vibe coding with structure.";

/// The top-level help screen. The logo shows only on a TTY at least 60 columns wide.
pub fn help(s: &Style, version: &str) -> String {
    let sep = format!(" {} ", s.smoke(s.glyphs().mute));
    let mut out = String::new();
    if s.tty && s.columns >= 60 {
        let (blk, low) = if s.unicode {
            ("\u{2588}\u{2588}", "\u{2584}\u{2584}\u{2584}")
        } else {
            ("##", "___")
        };
        let v = |t: &str| s.paint(VOLT, t);
        out.push_str(&format!("{}      {}\n", v(blk), v(blk)));
        out.push_str(&format!(
            " {}    {}      {}  {}\n",
            v(blk),
            v(blk),
            s.bold(PAPER, "vibe/kit"),
            s.smoke(version)
        ));
        out.push_str(&format!("  {}  {}       {}\n", v(blk), v(blk), TAGLINE));
        out.push_str(&format!(
            "   {}  {}\n\n",
            v(&blk.repeat(2)),
            s.paint(PAPER, low)
        ));
    } else {
        out.push_str(&format!(
            "{} {}  {TAGLINE}\n\n",
            s.bold(PAPER, "vibe/kit"),
            s.smoke(version)
        ));
    }
    out.push_str(&format!(
        "{}  vibe <command> [flags]\n\n",
        s.heading("USAGE")
    ));
    for (name, cmds) in [
        ("SET UP", ["install", "uninstall", "doctor"].as_slice()),
        ("WORK", ["spec", "flow", "review", "task"].as_slice()),
        ("CONFIG", ["config"].as_slice()),
    ] {
        let pad = " ".repeat(9 - name.len());
        out.push_str(&format!("{}{pad}{}\n", s.heading(name), cmds.join(&sep)));
    }
    out.push_str("\nRun vibe <command> --help for flags.\n");
    out.push_str("Docs and issues: github.com/LennardZuendorf/vibe\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tty(columns: usize, unicode: bool) -> Style {
        Style {
            tty: true,
            columns,
            unicode,
            ..Style::PLAIN
        }
    }

    #[test]
    fn logo_needs_a_wide_tty() {
        assert!(
            help(&tty(80, true), "1.0.0").starts_with("\u{2588}\u{2588}      \u{2588}\u{2588}\n")
        );
        assert!(help(&tty(59, true), "1.0.0").starts_with("vibe/kit 1.0.0"));
        assert!(help(&Style::PLAIN, "1.0.0").starts_with("vibe/kit 1.0.0"));
    }

    #[test]
    fn logo_rows_line_up() {
        let h = help(&tty(80, true), "1.0.0");
        let rows: Vec<&str> = h.lines().take(4).collect();
        assert_eq!(
            rows[1],
            " \u{2588}\u{2588}    \u{2588}\u{2588}      vibe/kit  1.0.0"
        );
        assert_eq!(
            rows[3],
            "   \u{2588}\u{2588}\u{2588}\u{2588}  \u{2584}\u{2584}\u{2584}"
        );
    }

    #[test]
    fn help_hides_hook_and_names_real_commands() {
        let h = help(&Style::PLAIN, "1.0.0");
        assert!(!h.contains("hook"));
        for c in [
            "install",
            "uninstall",
            "doctor",
            "spec",
            "flow",
            "task",
            "config",
        ] {
            assert!(h.contains(c), "{c}");
        }
    }
}

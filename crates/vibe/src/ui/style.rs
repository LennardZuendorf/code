//! Colour and glyph rules for `vibe` output.
//!
//! Colour is on only for a TTY, `NO_COLOR` turns it off, `CLICOLOR_FORCE` turns it on. Every
//! status line starts with one glyph; a non-UTF-8 locale gets the ASCII set. Palette values
//! mirror `docs/brand/tokens.json` (a test keeps the two in step). `--json` output never comes
//! through here.
use std::io::IsTerminal;

/// How much colour the terminal takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Off,
    Ansi16,
    Ansi256,
    TrueColor,
}

/// A palette entry: its truecolor value, ANSI-256 index and 16-colour code.
#[derive(Clone, Copy)]
pub struct Tone {
    pub rgb: (u8, u8, u8),
    pub a256: u8,
    pub a16: u8,
}

pub const VOLT: Tone = Tone {
    rgb: (0xD4, 0xFF, 0x00),
    a256: 190,
    a16: 92,
};
pub const WARN: Tone = Tone {
    rgb: (0xF5, 0xC5, 0x42),
    a256: 221,
    a16: 93,
};
pub const ERROR: Tone = Tone {
    rgb: (0xFF, 0x5C, 0x5C),
    a256: 203,
    a16: 91,
};
pub const SMOKE: Tone = Tone {
    rgb: (0x8B, 0x8B, 0x94),
    a256: 245,
    a16: 90,
};
pub const PAPER: Tone = Tone {
    rgb: (0xF2, 0xF2, 0xEE),
    a256: 255,
    a16: 97,
};
pub const LINE: Tone = Tone {
    rgb: (0x2A, 0x2A, 0x30),
    a256: 236,
    a16: 90,
};

/// The glyph set: Unicode by default, ASCII under a non-UTF-8 locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyphs {
    pub ok: &'static str,
    pub warn: &'static str,
    pub err: &'static str,
    pub here: &'static str,
    pub mute: &'static str,
    pub block: &'static str,
}

const UNICODE: Glyphs = Glyphs {
    ok: "\u{2713}",
    warn: "!",
    err: "\u{2717}",
    here: "\u{203A}",
    mute: "\u{00B7}",
    block: "\u{25A0}",
};
const ASCII: Glyphs = Glyphs {
    ok: "ok",
    warn: "!",
    err: "x",
    here: ">",
    mute: "-",
    block: "#",
};

/// What the environment says about the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub depth: Depth,
    pub unicode: bool,
    pub tty: bool,
    pub columns: usize,
}

impl Style {
    /// No colour, ASCII glyphs, 80 columns: what a pipe gets under a bare locale.
    pub const PLAIN: Style = Style {
        depth: Depth::Off,
        unicode: false,
        tty: false,
        columns: 80,
    };

    /// The style for the process's stdout.
    pub fn stdout() -> Style {
        Style::resolve(|k| std::env::var(k).ok(), std::io::stdout().is_terminal())
    }

    /// The style for the process's stderr.
    pub fn stderr() -> Style {
        Style::resolve(|k| std::env::var(k).ok(), std::io::stderr().is_terminal())
    }

    /// Resolves the rules against an environment lookup and a TTY flag.
    pub fn resolve(get: impl Fn(&str) -> Option<String>, tty: bool) -> Style {
        let set = |k: &str| get(k).is_some_and(|v| !v.is_empty());
        let forced = get("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0");
        let dumb = get("TERM").is_some_and(|t| t == "dumb");
        let on = if set("NO_COLOR") {
            false
        } else if forced {
            true
        } else {
            tty && !dumb && get("CLICOLOR").is_none_or(|v| v != "0")
        };
        let depth = if !on {
            Depth::Off
        } else {
            match get("COLORTERM").as_deref() {
                Some("truecolor" | "24bit") => Depth::TrueColor,
                _ if get("TERM").is_some_and(|t| t.contains("256")) => Depth::Ansi256,
                _ => Depth::Ansi16,
            }
        };
        let unicode = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .find_map(|k| get(k).filter(|v| !v.is_empty()))
            .is_some_and(|v| {
                let v = v.to_ascii_lowercase();
                v.contains("utf-8") || v.contains("utf8")
            });
        let columns = get("COLUMNS")
            .and_then(|c| c.parse().ok())
            .filter(|c| *c > 0)
            .unwrap_or(80);
        Style {
            depth,
            unicode,
            tty,
            columns,
        }
    }

    /// Glyph layouts apply only when colour does; piped and `NO_COLOR` output keeps the stable text.
    pub fn rich(&self) -> bool {
        self.depth != Depth::Off
    }

    pub fn glyphs(&self) -> Glyphs {
        if self.unicode { UNICODE } else { ASCII }
    }

    fn open(&self, t: Tone, bold: bool) -> String {
        let b = if bold { "1;" } else { "" };
        match self.depth {
            Depth::Off => String::new(),
            Depth::TrueColor => format!("\x1b[{b}38;2;{};{};{}m", t.rgb.0, t.rgb.1, t.rgb.2),
            Depth::Ansi256 => format!("\x1b[{b}38;5;{}m", t.a256),
            Depth::Ansi16 => format!("\x1b[{b}{}m", t.a16),
        }
    }

    /// Wraps `s` in a colour; unchanged when colour is off.
    pub fn paint(&self, t: Tone, s: &str) -> String {
        self.wrap(t, false, s)
    }

    /// Like [`Style::paint`], bold.
    pub fn bold(&self, t: Tone, s: &str) -> String {
        self.wrap(t, true, s)
    }

    fn wrap(&self, t: Tone, bold: bool, s: &str) -> String {
        if self.depth == Depth::Off {
            s.to_string()
        } else {
            format!("{}{s}\x1b[0m", self.open(t, bold))
        }
    }

    /// `✓ msg`: done, result first.
    pub fn ok(&self, msg: &str) -> String {
        format!("{} {msg}", self.paint(VOLT, self.glyphs().ok))
    }

    /// `! msg`: a warning.
    pub fn warn(&self, msg: &str) -> String {
        format!("{} {msg}", self.paint(WARN, self.glyphs().warn))
    }

    /// `✗ msg`: an error; callers end it with the command that fixes it.
    pub fn err(&self, msg: &str) -> String {
        format!("{} {msg}", self.paint(ERROR, self.glyphs().err))
    }

    /// `› msg`: the current phase, task or host.
    pub fn here(&self, msg: &str) -> String {
        format!(
            "{} {}",
            self.bold(VOLT, self.glyphs().here),
            self.bold(PAPER, msg)
        )
    }

    /// `· msg`: muted detail.
    pub fn mute(&self, msg: &str) -> String {
        format!(
            "{} {}",
            self.paint(SMOKE, self.glyphs().mute),
            self.paint(SMOKE, msg)
        )
    }

    /// A volt heading.
    pub fn heading(&self, s: &str) -> String {
        self.bold(VOLT, s)
    }

    /// Smoke text for paths, hints, timings.
    pub fn smoke(&self, s: &str) -> String {
        self.paint(SMOKE, s)
    }

    /// A bar of `total` blocks, `filled` of them volt.
    pub fn bar(&self, filled: usize, total: usize) -> String {
        let b = self.glyphs().block;
        (0..total)
            .map(|i| {
                if i < filled {
                    self.paint(VOLT, b)
                } else {
                    self.paint(LINE, b)
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn a_pipe_is_plain() {
        let s = Style::resolve(env(&[("COLORTERM", "truecolor")]), false);
        assert_eq!(s.depth, Depth::Off);
        assert_eq!(s.paint(VOLT, "x"), "x");
    }

    #[test]
    fn a_tty_takes_colour_and_no_color_wins() {
        assert_eq!(
            Style::resolve(env(&[("COLORTERM", "24bit")]), true).depth,
            Depth::TrueColor
        );
        assert_eq!(
            Style::resolve(env(&[("TERM", "xterm-256color")]), true).depth,
            Depth::Ansi256
        );
        assert_eq!(Style::resolve(env(&[]), true).depth, Depth::Ansi16);
        let off = Style::resolve(env(&[("NO_COLOR", "1"), ("CLICOLOR_FORCE", "1")]), true);
        assert_eq!(off.depth, Depth::Off);
        assert_eq!(
            Style::resolve(env(&[("TERM", "dumb")]), true).depth,
            Depth::Off
        );
        assert_eq!(
            Style::resolve(env(&[("CLICOLOR", "0")]), true).depth,
            Depth::Off
        );
    }

    #[test]
    fn clicolor_force_colours_a_pipe() {
        let s = Style::resolve(
            env(&[("CLICOLOR_FORCE", "1"), ("COLORTERM", "truecolor")]),
            false,
        );
        assert_eq!(s.paint(VOLT, "x"), "\x1b[38;2;212;255;0mx\x1b[0m");
        let s = Style::resolve(
            env(&[("CLICOLOR_FORCE", "1"), ("TERM", "xterm-256color")]),
            false,
        );
        assert_eq!(s.paint(VOLT, "x"), "\x1b[38;5;190mx\x1b[0m");
        let s = Style::resolve(env(&[("CLICOLOR_FORCE", "1")]), false);
        assert_eq!(s.paint(VOLT, "x"), "\x1b[92mx\x1b[0m");
        assert_eq!(
            Style::resolve(env(&[("CLICOLOR_FORCE", "0")]), false).depth,
            Depth::Off
        );
    }

    #[test]
    fn glyphs_follow_the_locale() {
        let u = Style::resolve(env(&[("LANG", "en_US.UTF-8")]), false);
        assert_eq!(u.ok("done"), "\u{2713} done");
        assert_eq!(u.here("flow"), "\u{203A} flow");
        let a = Style::resolve(env(&[("LANG", "C")]), false);
        assert_eq!(a.ok("done"), "ok done");
        assert_eq!(a.err("broke"), "x broke");
        assert_eq!(a.mute("path"), "- path");
        let lc = Style::resolve(env(&[("LC_ALL", "C"), ("LANG", "en_US.UTF-8")]), false);
        assert!(!lc.unicode, "LC_ALL outranks LANG");
    }

    #[test]
    fn palette_matches_the_brand_tokens() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/brand/tokens.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        vibe_core::json::parse(&text).expect("tokens.json parses");
        let color = &text[text.find("\"color\"").expect("color block")..];
        for (name, tone) in [
            ("volt", VOLT),
            ("warn", WARN),
            ("error", ERROR),
            ("smoke", SMOKE),
            ("paper", PAPER),
            ("line", LINE),
        ] {
            let at = color.find(&format!("\"{name}\"")).expect("token present");
            let rest = &color[at..];
            let hex = &rest[rest.find("\"hex\"").expect("hex") + 8..];
            let hex = &hex[hex.find('#').expect("#") + 1..][..6];
            let want = format!("{:02X}{:02X}{:02X}", tone.rgb.0, tone.rgb.1, tone.rgb.2);
            assert!(
                hex.eq_ignore_ascii_case(&want),
                "{name} drifted from tokens.json: {hex} vs {want}"
            );
        }
    }
}

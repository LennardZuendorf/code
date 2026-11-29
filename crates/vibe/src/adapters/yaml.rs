//! A line reader for the block-style YAML a hand-kept `config.yaml` uses.
//!
//! It is not a YAML parser. It finds a key, tells whether its value is an (empty or filled)
//! block mapping, a block list or something else, and says where text can be inserted without
//! touching a byte of what the user wrote. Whatever it cannot place it refuses: flow style,
//! anchors and aliases, scalars, tabs, document markers and a byte order mark.
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Blank,
    Comment,
    Content,
}

struct Ln<'a> {
    end: usize,
    indent: usize,
    text: &'a str,
    kind: Kind,
}

/// A key line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Node {
    /// The line index.
    pub idx: usize,
    /// The key's column.
    pub indent: usize,
    /// True when the value follows the key on the same line (a scalar, a flow collection,
    /// an anchor or an alias): vibe cannot add to it.
    pub inline: bool,
}

/// What stands under a key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Nothing: `key:` followed by a line that is not part of it.
    Empty,
    /// A block mapping.
    Map {
        /// The children's column.
        indent: usize,
        /// The children's keys with their lines.
        keys: Vec<(String, Node)>,
    },
    /// A block list.
    Seq {
        /// The dashes' column.
        indent: usize,
        /// Each item's scalar text, unquoted, without a trailing comment.
        items: Vec<String>,
    },
}

/// A scanned document.
pub(crate) struct Doc<'a> {
    text: &'a str,
    lines: Vec<Ln<'a>>,
}

fn is_dash(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// The double-quoted key at the start of `text`: the unescaped key and the rest after it.
fn double_quoted(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = text.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => match chars.next()?.1 {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            },
            '"' => return Some((out, &text[i + 1..])),
            c => out.push(c),
        }
    }
    None
}

fn single_quoted(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\'' {
            if chars.peek().is_some_and(|(_, n)| *n == '\'') {
                out.push('\'');
                chars.next();
            } else {
                return Some((out, &text[i + 1..]));
            }
        } else {
            out.push(c);
        }
    }
    None
}

/// Reads `key: rest`; `rest` is what follows the colon, trimmed, with a comment-only rest
/// reported as empty.
fn key_of(text: &str) -> Option<(String, &str)> {
    let (key, after) = if text.starts_with('"') {
        double_quoted(text)?
    } else if text.starts_with('\'') {
        single_quoted(text)?
    } else {
        if is_dash(text)
            || text
                .chars()
                .next()
                .is_none_or(|c| "[{&*!|>%@`?,#".contains(c))
        {
            return None;
        }
        let at = text.char_indices().find_map(|(i, c)| {
            (c == ':' && text[i + 1..].chars().next().is_none_or(char::is_whitespace)).then_some(i)
        })?;
        let key = text[..at].trim_end();
        if key.contains(" #") {
            return None;
        }
        (key.to_string(), &text[at..])
    };
    let rest = after.strip_prefix(':')?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim();
    Some((key, if rest.starts_with('#') { "" } else { rest }))
}

/// A list item's scalar: unquoted, a trailing comment cut off.
fn item_text(text: &str) -> String {
    let body = text.strip_prefix('-').unwrap_or(text).trim();
    if body.starts_with('"')
        && let Some((s, _)) = double_quoted(body)
    {
        return s;
    }
    if body.starts_with('\'')
        && let Some((s, _)) = single_quoted(body)
    {
        return s;
    }
    body.split(" #").next().unwrap_or(body).trim().to_string()
}

impl<'a> Doc<'a> {
    /// Scans `text`; `Err` names the feature vibe will not merge into.
    pub(crate) fn scan(text: &'a str) -> Result<Doc<'a>, String> {
        if text.starts_with('\u{feff}') {
            return Err("starts with a byte order mark".to_string());
        }
        let mut lines = Vec::new();
        let mut offset = 0;
        for raw in text.split_inclusive('\n') {
            let end = offset + raw.len();
            offset = end;
            let body = raw.trim_end_matches(['\n', '\r']);
            let indent = body.len() - body.trim_start_matches(' ').len();
            let text = &body[indent..];
            let kind = if text.trim().is_empty() {
                Kind::Blank
            } else if text.starts_with('#') {
                Kind::Comment
            } else {
                Kind::Content
            };
            if kind == Kind::Content && text.starts_with('\t') {
                return Err("uses tab characters in its indentation".to_string());
            }
            let marker = text == "---" || text == "..." || text.starts_with("--- ");
            if kind == Kind::Content && indent == 0 && marker {
                return Err("has YAML document markers (--- or ...)".to_string());
            }
            lines.push(Ln {
                end,
                indent,
                text,
                kind,
            });
        }
        Ok(Doc { text, lines })
    }

    /// The byte offset just after line `idx`: where a block placed under it starts.
    pub(crate) fn after(&self, idx: usize) -> usize {
        self.lines[idx].end
    }

    /// The text this document was scanned from.
    pub(crate) fn text(&self) -> &str {
        self.text
    }

    fn node(&self, idx: usize, rest: &str) -> Node {
        Node {
            idx,
            indent: self.lines[idx].indent,
            inline: !rest.is_empty(),
        }
    }

    /// The top-level key `name`; `Err` when it appears twice (a YAML loader keeps the last).
    pub(crate) fn top_key(&self, name: &str) -> Result<Option<Node>, String> {
        let mut found = None;
        for (idx, l) in self.lines.iter().enumerate() {
            if l.kind != Kind::Content || l.indent != 0 {
                continue;
            }
            if let Some((key, rest)) = key_of(l.text)
                && key == name
            {
                if found.is_some() {
                    return Err(format!("`{name}` appears twice"));
                }
                found = Some(self.node(idx, rest));
            }
        }
        Ok(found)
    }

    /// What stands under `node`.
    pub(crate) fn shape(&self, node: Node) -> Result<Shape, String> {
        let mut shape = Shape::Empty;
        for (idx, l) in self.lines.iter().enumerate().skip(node.idx + 1) {
            if l.kind != Kind::Content {
                continue;
            }
            let dash = is_dash(l.text);
            if !(l.indent > node.indent || (l.indent == node.indent && dash)) {
                break;
            }
            match &mut shape {
                Shape::Empty if dash => {
                    shape = Shape::Seq {
                        indent: l.indent,
                        items: vec![item_text(l.text)],
                    };
                }
                Shape::Empty => {
                    let Some((key, rest)) = key_of(l.text) else {
                        return Err("has a line vibe cannot read".to_string());
                    };
                    let child = self.node(idx, rest);
                    shape = Shape::Map {
                        indent: l.indent,
                        keys: vec![(key, child)],
                    };
                }
                Shape::Seq { indent, items } => {
                    if l.indent == *indent {
                        if !dash {
                            return Err("mixes list items and keys".to_string());
                        }
                        items.push(item_text(l.text));
                    } else if l.indent < *indent {
                        return Err("has inconsistent indentation".to_string());
                    }
                }
                Shape::Map { indent, keys } => {
                    if l.indent == *indent && dash {
                        // A list written at its key's own column belongs to that key.
                        continue;
                    }
                    if l.indent == *indent {
                        let Some((key, rest)) = key_of(l.text) else {
                            return Err("has a line vibe cannot read".to_string());
                        };
                        keys.push((key, self.node(idx, rest)));
                    } else if l.indent < *indent {
                        return Err("has inconsistent indentation".to_string());
                    }
                }
            }
        }
        Ok(shape)
    }
}

/// The names in `keys`, for a collision check.
pub(crate) fn names(keys: &[(String, Node)]) -> BTreeSet<&str> {
    keys.iter().map(|(k, _)| k.as_str()).collect()
}

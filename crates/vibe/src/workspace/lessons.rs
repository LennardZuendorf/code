//! Lessons merge for the `vibe:lessons` block (design §5.4). Pure functions, no I/O.

/// One lesson entry: a `### <title>` with its `**Rule:**` and `**Tags:**` lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lesson {
    /// The heading text.
    pub title: String,
    /// The `**Rule:**` text; `None` when the line is missing or empty.
    pub rule: Option<String>,
    /// The `**Tags:**` entries, trimmed, in file order.
    pub tags: Vec<String>,
}

/// Parses `### <title>` entries out of a lessons file. Headings inside code fences are text.
pub fn parse(text: &str) -> Vec<Lesson> {
    let mut out: Vec<Lesson> = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(title) = line.strip_prefix("### ") {
            out.push(Lesson {
                title: title.trim().to_string(),
                rule: None,
                tags: Vec::new(),
            });
            continue;
        }
        let Some(current) = out.last_mut() else {
            continue;
        };
        if let Some(rest) = line.strip_prefix("**Rule:**") {
            let rule = rest.trim();
            if current.rule.is_none() && !rule.is_empty() {
                current.rule = Some(rule.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("**Tags:**")
            && current.tags.is_empty()
        {
            current.tags = rest
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect();
        }
    }
    out
}

/// The tags as a sorted, lowercase, deduplicated list, so `b, a` equals `a, B`.
fn tag_set(tags: &[String]) -> Vec<String> {
    let mut set: Vec<String> = tags.iter().map(|t| t.to_lowercase()).collect();
    set.sort();
    set.dedup();
    set
}

fn line(lesson: &Lesson, rule: &str) -> String {
    if lesson.tags.is_empty() {
        format!("- {rule}\n")
    } else {
        format!("- {rule} ({})\n", lesson.tags.join(", "))
    }
}

fn section(name: &str, lines: &[String]) -> String {
    let mut s = format!("### {name}\n\n");
    for l in lines {
        s.push_str(l);
    }
    s
}

/// Merges the global library with each repository's lessons.
///
/// `repos` holds `(repo name, lessons.md text)`. The body has a `Global` section, then one per
/// repository, each entry rendered `- <rule> (tag, tag)`. A global entry is dropped when a
/// repository entry has the same title or the same non-empty tag set. Entries without a Rule
/// line are skipped and counted in one advice line. An absent global library is clean.
pub fn render(global: Option<&str>, repos: &[(String, String)]) -> (String, Vec<String>) {
    let mut skipped = 0usize;
    let mut keep = |text: &str| -> Vec<(Lesson, String)> {
        let mut kept = Vec::new();
        for lesson in parse(text) {
            match lesson.rule.clone() {
                Some(rule) => kept.push((lesson, rule)),
                None => skipped += 1,
            }
        }
        kept
    };
    let repo_entries: Vec<(&str, Vec<(Lesson, String)>)> = repos
        .iter()
        .map(|(name, text)| (name.as_str(), keep(text)))
        .collect();
    let global_entries = global.map(&mut keep);

    let mut sections: Vec<String> = Vec::new();
    if let Some(entries) = global_entries {
        let shadowed = |l: &Lesson| {
            let tags = tag_set(&l.tags);
            repo_entries
                .iter()
                .flat_map(|(_, e)| e)
                .any(|(r, _)| r.title == l.title || (!tags.is_empty() && tag_set(&r.tags) == tags))
        };
        let lines: Vec<String> = entries
            .iter()
            .filter(|(l, _)| !shadowed(l))
            .map(|(l, rule)| line(l, rule))
            .collect();
        if !lines.is_empty() {
            sections.push(section("Global", &lines));
        }
    }
    for (name, entries) in &repo_entries {
        let lines: Vec<String> = entries.iter().map(|(l, rule)| line(l, rule)).collect();
        if !lines.is_empty() {
            sections.push(section(name, &lines));
        }
    }
    let body = if sections.is_empty() {
        "No lessons recorded yet.\n".to_string()
    } else {
        sections.join("\n")
    };
    let mut advice = Vec::new();
    if skipped > 0 {
        advice.push(format!(
            "advice: skipped {skipped} lessons without a Rule line"
        ));
    }
    (body, advice)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn entry(title: &str, rule: &str, tags: &str) -> String {
        format!(
            "### {title}\n**Pattern:** p\n**Rule:** {rule}\n**Tags:** {tags}\n**Date:** 2026-01-01\n\n"
        )
    }

    fn doc(entries: &[(&str, &str, &str)]) -> String {
        let mut s = String::from("# Lessons\n\nIntro text.\n\n");
        for (t, r, g) in entries {
            s.push_str(&entry(t, r, g));
        }
        s
    }

    #[test]
    fn parse_reads_title_rule_tags() {
        let text = doc(&[("First", "Do A.", "x, y ,z"), ("Second", "Do B.", "q")]);
        assert_eq!(
            parse(&text),
            vec![
                Lesson {
                    title: "First".into(),
                    rule: Some("Do A.".into()),
                    tags: vec!["x".into(), "y".into(), "z".into()],
                },
                Lesson {
                    title: "Second".into(),
                    rule: Some("Do B.".into()),
                    tags: vec!["q".into()],
                },
            ]
        );
    }

    #[test]
    fn parse_ignores_headings_inside_code_fences() {
        let text = "### Real\n**Rule:** R.\n**Tags:** t\n\n```\n### Fake\n**Rule:** no\n```\n";
        let got = parse(text);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Real");
        assert_eq!(got[0].rule.as_deref(), Some("R."));
    }

    #[test]
    fn parse_empty_rule_is_none_and_missing_tags_are_empty() {
        let got = parse("### T\n**Rule:**   \n");
        assert_eq!(got[0].rule, None);
        assert!(got[0].tags.is_empty());
    }

    #[test]
    fn render_golden_global_then_repos() {
        let global = doc(&[("G1", "Global rule.", "a, b")]);
        let r1 = doc(&[("R1", "Repo one rule.", "c"), ("R2", "Repo two rule.", "")]);
        let r2 = doc(&[("S1", "Second repo rule.", "d, e")]);
        let (body, advice) = render(Some(&global), &[("alpha".into(), r1), ("beta".into(), r2)]);
        assert_eq!(
            body,
            "### Global\n\n- Global rule. (a, b)\n\n### alpha\n\n- Repo one rule. (c)\n- Repo two rule.\n\n### beta\n\n- Second repo rule. (d, e)\n"
        );
        assert!(advice.is_empty());
    }

    #[test]
    fn repo_wins_on_same_title() {
        let global = doc(&[("Same", "Global.", "a"), ("Keep", "Kept.", "k")]);
        let repo = doc(&[("Same", "Repo.", "z")]);
        let (body, _) = render(Some(&global), &[("r".into(), repo)]);
        assert_eq!(body, "### Global\n\n- Kept. (k)\n\n### r\n\n- Repo. (z)\n");
    }

    #[test]
    fn repo_wins_on_same_tag_set() {
        let global = doc(&[("G", "Global.", "b, a"), ("Other", "Other.", "a")]);
        let repo = doc(&[("R", "Repo.", "a, b")]);
        let (body, _) = render(Some(&global), &[("r".into(), repo)]);
        assert_eq!(
            body,
            "### Global\n\n- Other. (a)\n\n### r\n\n- Repo. (a, b)\n"
        );
    }

    #[test]
    fn empty_tag_sets_never_conflict() {
        let global = doc(&[("G", "Global.", "")]);
        let repo = doc(&[("R", "Repo.", "")]);
        let (body, _) = render(Some(&global), &[("r".into(), repo)]);
        assert_eq!(body, "### Global\n\n- Global.\n\n### r\n\n- Repo.\n");
    }

    #[test]
    fn absent_global_is_clean() {
        let repo = doc(&[("R", "Repo.", "a")]);
        let (body, advice) = render(None, &[("r".into(), repo)]);
        assert_eq!(body, "### r\n\n- Repo. (a)\n");
        assert!(advice.is_empty());
    }

    #[test]
    fn entry_without_rule_is_skipped_with_advice() {
        let global = "### NoRule\n**Tags:** a\n\n### Ok\n**Rule:** Fine.\n**Tags:** b\n";
        let repo = "### Also\n**Pattern:** only a pattern\n";
        let (body, advice) = render(Some(global), &[("r".into(), repo.into())]);
        assert_eq!(body, "### Global\n\n- Fine. (b)\n");
        assert_eq!(
            advice,
            vec!["advice: skipped 2 lessons without a Rule line".to_string()]
        );
    }

    #[test]
    fn nothing_to_show_renders_a_placeholder() {
        let (body, advice) = render(None, &[("r".into(), String::new())]);
        assert_eq!(body, "No lessons recorded yet.\n");
        assert!(advice.is_empty());
    }

    #[test]
    fn render_is_deterministic() {
        let g = doc(&[("G", "Global.", "a")]);
        let r = doc(&[("R", "Repo.", "b")]);
        let a = render(Some(&g), &[("r".into(), r.clone())]);
        let b = render(Some(&g), &[("r".into(), r)]);
        assert_eq!(a, b);
    }
}

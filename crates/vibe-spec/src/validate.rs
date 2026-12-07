//! `vibe-spec validate` — port of `spec/scripts/validate.sh`.
//!
//! F16 ports it byte for byte: ANSI colours, `echo -e` escapes, the error
//! and warning counters (including the one warning the oracle prints from a
//! pipeline subshell and so never counts), and the exit code. F17 changes
//! behaviour. Deliberate divergence (pinned): with no spec root, the error
//! names `vibe-spec init`, not the oracle's `setup.sh` path.
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vibe_core::exit;

use crate::adherence;
use crate::check;
use crate::content;
use crate::layered;
use crate::pattern::{md_link_target, md_links, paren_links};
use crate::report::Report;
use crate::root::{Miss, Root};
use crate::superpowers;
use crate::text::{
    first_line, has_line_starting, is_space, join_raw, lines, lossy, md_files, name_of, read_lines,
    strip_prefix_or, trim_start_space,
};

const ROOT_NAMES: [&str; 5] = [
    "product.md",
    "tech.md",
    "design.md",
    "plan.md",
    "lessons.md",
];
const ENTRYPOINTS: [&str; 4] = ["product.md", "tech.md", "design.md", "plan.md"];

/// `--format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    /// The oracle's coloured report.
    Text,
    /// Spec JSON v1 `validate`.
    Json,
    /// Hook JSON for `--event` (P4-R5): nothing when there are no findings.
    Hook,
}

/// Parsed `validate` flags.
pub struct Options {
    /// `--strict`.
    pub strict: bool,
    /// `--format` (`--json` sets `Json`).
    pub format: Format,
    /// `--changed`: keep the findings of changed files and of the tree.
    pub changed: bool,
    /// `--file`: keep only this file's findings (project-relative or absolute).
    pub file: Option<String>,
    /// `--event` for `--format hook`: `PostToolUse` or `Stop`.
    pub event: Option<String>,
}

/// Which findings survive `--file` / `--changed`.
enum Filter {
    /// Every finding.
    All,
    /// `--file`: this project-relative path only.
    File(String),
    /// `--changed`: these files, plus the tree-level findings.
    Changed(BTreeSet<String>),
}

impl Filter {
    fn keeps(&self, file: &str) -> bool {
        match self {
            Filter::All => true,
            Filter::File(f) => file == f,
            Filter::Changed(set) => file.is_empty() || set.contains(file),
        }
    }
}

/// `file` (relative to `cwd` when not absolute) as a project-relative path,
/// when it lies under the spec root `display`; file identity as in the guard.
fn under_root(project: &Path, display: &str, cwd: &Path, file: &str) -> Option<String> {
    let abs = if crate::hook::is_absolute(file) {
        file.to_string()
    } else {
        format!("{}/{file}", cwd.to_string_lossy())
    };
    let id = crate::hook::identity(&abs);
    let base = crate::hook::identity(&project.to_string_lossy());
    let rel = crate::hook::under(&base, &id)?;
    (rel.starts_with(&format!("{}/", display.trim_end_matches('/')))).then(|| rel.to_string())
}

/// The files `--changed` keeps, project-relative. Git first; without a work
/// tree, files under the root newer than `.vibe/run/spec-session`; without that
/// marker, None (every file).
fn changed_set(
    cx: &crate::api::Execution<'_>,
    project: &Path,
    dir: &Path,
    display: &str,
) -> Option<BTreeSet<String>> {
    if let Some(top) = crate::git::top(cx, project)
        && let Some(files) = crate::git::changed_files(cx, &top)
    {
        let canon = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.to_path_buf());
        let prefix = canon(project).strip_prefix(canon(&top)).map_or_else(
            |_| String::new(),
            |r| {
                let s = r.to_string_lossy().replace('\\', "/");
                if s.is_empty() { s } else { format!("{s}/") }
            },
        );
        // Only files under the spec root.
        let root = format!("{}/", display.trim_end_matches('/'));
        return Some(
            files
                .iter()
                .filter_map(|f| f.strip_prefix(&prefix))
                .filter(|f| f.starts_with(&root))
                .map(str::to_string)
                .collect(),
        );
    }
    let since = std::fs::metadata(project.join(".vibe/run/spec-session"))
        .and_then(|m| m.modified())
        .ok()?;
    let mut out = BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t > since)
                && let Ok(rel) = path.strip_prefix(project)
            {
                out.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Some(out)
}

/// The hook JSON for `r`'s findings; empty when there are none.
fn hook_json(r: &Report, event: &str) -> Vec<u8> {
    let lines: Vec<String> = r
        .findings
        .iter()
        .map(|f| {
            let msg = lossy(&f.message).replace('\n', " ");
            let sev = f.severity.as_str();
            if f.file.is_empty() {
                format!("{} {sev}: {msg}", f.check)
            } else {
                format!("{} {sev} {}: {msg}", f.check, f.file)
            }
        })
        .collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let text = lines.join("\n");
    let v = if event == "PostToolUse" {
        serde_json::json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": text}})
    } else {
        serde_json::json!({ "systemMessage": text })
    };
    format!("{v}\n").into_bytes()
}

/// Runs the command.
pub fn run(
    cx: &crate::api::Execution<'_>,
    found: &Result<Root, Miss>,
    cwd: &Path,
    opts: &Options,
) -> (u8, Vec<u8>) {
    run_checked(cx, found, cwd, opts).unwrap_or_else(|why| {
        diag!(cx, "vibe-spec: {why}");
        (exit::USAGE, Vec::new())
    })
}

/// Like [`run`], but a config error comes back as `Err` instead of being
/// printed (the hook worker must print nothing after its cap fires).
pub fn run_checked(
    cx: &crate::api::Execution<'_>,
    found: &Result<Root, Miss>,
    cwd: &Path,
    opts: &Options,
) -> Result<(u8, Vec<u8>), String> {
    run_checked_mode(cx, found, cwd, opts, false)
}
pub(crate) fn run_registered(
    cx: &crate::api::Execution<'_>,
    found: &Result<Root, Miss>,
    cwd: &Path,
    opts: &Options,
) -> (u8, Vec<u8>) {
    run_checked_mode(cx, found, cwd, opts, true).unwrap_or_else(|why| {
        diag!(cx, "vibe-spec: {why}");
        (exit::USAGE, Vec::new())
    })
}
fn run_checked_mode(
    cx: &crate::api::Execution<'_>,
    found: &Result<Root, Miss>,
    cwd: &Path,
    opts: &Options,
    managed: bool,
) -> Result<(u8, Vec<u8>), String> {
    let (dir, project, display): (PathBuf, PathBuf, String) = match found {
        Ok(root) => (root.dir.clone(), root.project.clone(), root.display()),
        Err(Miss::NotFound) if opts.format != Format::Text => {
            diag!(cx, "{}", Miss::NotFound.message());
            return Ok((exit::NO_ROOT, Vec::new()));
        }
        Err(Miss::NotFound) => (cwd.join(".spec"), cwd.to_path_buf(), ".spec".to_string()), // literal
        Err(miss) => {
            diag!(cx, "{}", miss.message());
            return Ok((miss.code(), Vec::new()));
        }
    };
    let levels = match check::load(cx, &project, opts.strict) {
        Ok(levels) => levels,
        Err(why) => return Err(why.to_string()),
    };
    let filter = if let Some(file) = &opts.file {
        match under_root(&project, &display, cwd, file) {
            Some(rel) => Filter::File(rel),
            None => match opts.format {
                Format::Text => {
                    return Ok((
                        exit::OK,
                        format!("validate: {file} is not under the spec root\n").into_bytes(),
                    ));
                }
                Format::Hook => return Ok((exit::OK, Vec::new())),
                // An empty report: no finding has this name.
                Format::Json => Filter::File("\0outside".to_string()),
            },
        }
    } else if opts.changed {
        match changed_set(cx, &project, &dir, &display) {
            Some(set) => {
                if set.is_empty() && opts.format == Format::Text {
                    return Ok((exit::OK, b"validate: no spec changes\n".to_vec()));
                }
                Filter::Changed(set)
            }
            None => Filter::All,
        }
    } else {
        Filter::All
    };
    let artifacts = project.join("docs/superpowers");
    let (r, layout, summary) = produce(
        cx,
        &dir,
        Some(&project),
        &artifacts,
        &display,
        "docs/superpowers",
        levels,
        opts.strict,
        match &filter {
            Filter::Changed(set) => Some(set),
            _ => None,
        },
        managed,
        true,
    );
    Ok(finish(r, &display, opts, &filter, summary, layout))
}

#[allow(clippy::too_many_arguments)]
fn produce(
    cx: &crate::api::Execution<'_>,
    dir: &Path,
    project: Option<&Path>,
    artifacts: &Path,
    display: &str,
    artifact_display: &str,
    levels: check::Levels,
    strict: bool,
    changed: Option<&BTreeSet<String>>,
    managed: bool,
    external_lint: bool,
) -> (Report, layered::Layout, bool) {
    let mut r = Report::new(project.unwrap_or(dir), levels);
    r.bind(display, dir);
    r.bind(artifact_display, artifacts);
    r.line(format!("Validating {display}/...").as_bytes());
    r.line(b"");
    if !dir.is_dir() {
        r.at("");
        r.refuse(b"No spec root found. Run setup first: vibe-spec init");
        return (r, layered::Layout::Flat, false);
    }
    let specs = md_files(dir);
    if specs.is_empty() {
        r.at("");
        r.refuse(format!("No spec files found in {display}/").as_bytes());
        return (r, layered::Layout::Flat, false);
    }
    let ctx = Ctx {
        dir,
        project,
        artifacts,
        external_lint,
        managed,
        display,
        changed,
    };
    let layout = layered::detect(dir);
    let is_layered = layout == layered::Layout::Layered;
    for file in &specs {
        // Layered: only the four hubs get the legacy root checks; every
        // other root `.md` is SF30's.
        if is_layered && !ENTRYPOINTS.contains(&name_of(file).as_str()) {
            continue;
        }
        root_file(cx, &mut r, &ctx, file, is_layered);
    }
    for name in ENTRYPOINTS {
        children(&mut r, &ctx, name);
    }
    let features = dir.join("features");
    if features.is_dir() {
        for fdir in adherence::feature_dirs(dir, managed) {
            feature(cx, &mut r, &ctx, &fdir);
        }
    }
    if let Some(project) = project {
        if managed {
            claude_anchored(&mut r, project, dir, display);
        } else {
            claude_md(&mut r, project, display);
        }
    }
    sf13(&mut r, dir, display);
    content::sf14(&mut r, dir, display);
    if !is_layered {
        sf15(cx, &mut r, dir, display);
    }
    sf16(&mut r, dir, display);
    let files = if is_layered {
        layered::spec_files(dir)
    } else {
        adherence::flat_files(dir)
    };
    adherence::run(cx, &mut r, &ctx, &files, is_layered);
    if is_layered {
        layered::run(&mut r, &ctx);
    }
    superpowers::run_anchored(&mut r, project, artifacts, artifact_display);
    if strict && (r.examined() == 0 || r.levels().all_off()) {
        r.at("");
        r.refuse(b"validate --strict examined nothing (no spec file, or every check is off); refusing to report green");
    }
    (r, layout, true)
}

/// The run's answer: the exit code and stdout in the chosen format. Text
/// mode closes a full run with the oracle's summary lines.
fn finish(
    mut r: Report,
    display: &str,
    opts: &Options,
    filter: &Filter,
    summary: bool,
    layout: layered::Layout,
) -> (u8, Vec<u8>) {
    let format = opts.format;
    if !matches!(filter, Filter::All) {
        // The counts come from the kept findings, so the oracle's uncounted warning counts here.
        let header = format!("Validating {display}/...\n\n");
        r.retain(header.as_bytes(), |f| filter.keeps(&f.file));
    }
    let code = if r.errors > 0 {
        exit::FINDINGS
    } else {
        exit::OK
    };
    match format {
        Format::Json => (code, r.json(display, layout.as_str())),
        Format::Hook => (code, hook_json(&r, opts.event.as_deref().unwrap_or(""))),
        Format::Text => {
            if summary {
                let (errors, warnings) = (r.errors, r.warnings);
                r.line(b"========================");
                r.line(format!("Errors:   {errors}").as_bytes());
                r.line(format!("Warnings: {warnings}").as_bytes());
            }
            (code, r.out)
        }
    }
}

/// Where the spec lives.
pub struct Ctx<'a> {
    /// The spec root (absolute).
    pub dir: &'a Path,
    /// The project directory: the oracle's cwd after it `cd`s to the root's parent.
    pub project: Option<&'a Path>,
    pub artifacts: &'a Path,
    pub external_lint: bool,
    pub managed: bool,
    /// The root relative to the project, as the oracle spells `$SPEC_DIR` (`.spec`). // literal
    pub display: &'a str,
    /// Under `--changed`: the changed files, project-relative. SF29 reads this
    /// edit as a bump against the file at `HEAD` rather than as one commit.
    pub changed: Option<&'a BTreeSet<String>>,
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// The root-layer loop body for one `$SPEC_DIR/*.md` file.
fn root_file(
    cx: &crate::api::Execution<'_>,
    r: &mut Report,
    ctx: &Ctx,
    file: &Path,
    layered: bool,
) {
    let name = name_of(file);
    let n = name.as_bytes();
    let dsp = ctx.display;
    r.line(&cat!("--- ", n, " ---"));
    r.examine(&format!("{dsp}/{name}"));
    if name == "lessons.md" {
        r.green(&cat!(
            n,
            ": checked (lessons file, no frontmatter required)"
        ));
        r.line(b"");
        return;
    }
    let text = read(file);
    if first_line(&text) != b"---" {
        r.error("SF20", &cat!(n, ": missing YAML frontmatter"));
        return;
    }
    if crate::frontmatter::parse(&text).is_none() {
        r.error(
            "SF20",
            &cat!(n, ": unterminated frontmatter (no closing '---')"),
        );
        return;
    }
    if !has_line_starting(&text, b"type:") {
        r.error("SF20", &cat!(n, ": missing 'type:' in frontmatter"));
    }
    if !has_line_starting(&text, b"updated:") {
        r.error("SF20", &cat!(n, ": missing 'updated:' in frontmatter"));
    }
    if has_line_starting(&text, b"type: entrypoint") && !has_line_starting(&text, b"children:") {
        if name == "plan.md" {
            r.warn(
                "SF20",
                &cat!(
                    n,
                    ": entrypoint has no 'children:' list (add sub-plans if needed)"
                ),
            );
        } else {
            r.error("SF20", &cat!(n, ": entrypoint missing 'children:' list"));
        }
    }
    let branch = [
        &b"type: product-topic"[..],
        b"type: tech-topic",
        b"type: plan-topic",
    ];
    if branch.iter().any(|p| has_line_starting(&text, p)) {
        if !has_line_starting(&text, b"parent:") {
            r.error("SF20", &cat!(n, ": branch doc missing 'parent:' field"));
        }
        if !has_line_starting(&text, b"scope:") {
            r.warn("SF20", &cat!(n, ": branch doc missing 'scope:' field"));
        }
        if !has_line_starting(&text, b"covers:") {
            r.warn("SF20", &cat!(n, ": branch doc missing 'covers:' field"));
        }
    }
    if !ROOT_NAMES.contains(&name.as_str()) {
        if !["product-", "tech-", "plan-"]
            .iter()
            .any(|p| name.starts_with(p))
        {
            r.error("SF21", &cat!(n, ": must start with 'product-', 'tech-', or 'plan-' (e.g., product-design.md, tech-api.md, plan-editor.md)"));
        }
        if let Some(topic) = topic_of(&name)
            && !topic_ok(topic.as_bytes())
        {
            r.error("SF21", &cat!(n, ": topic must be lowercase with hyphens only, no leading/trailing hyphens (found: '", topic, "')"));
        }
    }
    if name == "design.md" {
        content::design_tokens(r, &text, n);
        if ctx.external_lint
            && let Some(project) = ctx.project
        {
            let target = if ctx.managed {
                file.to_string_lossy().into_owned()
            } else {
                format!("{}/design.md", ctx.display)
            };
            lint_design(cx, r, project, &target, n);
        }
    }
    if name == "plan.md" {
        content::root_plan_milestones(r, &text, n);
    }
    content::requirements_scenarios(r, &text, n);
    content::scenario_grammar(r, &text, n);
    // A layered hub's links belong to the layered checker (SF22).
    for line in lines(&text) {
        if layered {
            break;
        }
        for link in md_links(line) {
            let target = md_link_target(link);
            if target.is_empty()
                || !target.ends_with(b".md")
                || target.starts_with(b"http")
                || target.contains(&b'{')
            {
                continue;
            }
            let parent = file.parent().unwrap_or(ctx.dir);
            let broken = if ctx.managed {
                layered::link_exists(ctx, file, &target) == Some(false)
            } else {
                !join_raw(ctx.dir, &target).is_file() && !join_raw(parent, &target).is_file()
            };
            if broken {
                r.error("SF22", &cat!(n, ": broken link to '", target, "'"));
            }
        }
    }
    r.green(&cat!(n, ": checked"));
    r.line(b"");
}

/// `^(product|tech|plan)-(.+)\.md$` → the topic.
fn topic_of(name: &str) -> Option<&str> {
    ["product-", "tech-", "plan-"].iter().find_map(|p| {
        let rest = name.strip_prefix(p)?;
        (rest.len() >= 4 && rest.ends_with(".md")).then(|| &rest[..rest.len() - 3])
    })
}

/// `^[a-z0-9]([a-z0-9-]*[a-z0-9])?$` — the same rule the feature queries use
/// (`text::slug`), so a name is a slug or it is not, wherever it is read.
fn topic_ok(t: &[u8]) -> bool {
    crate::text::slug(t)
}

/// "Validate entrypoint children exist" for one entrypoint.
fn children(r: &mut Report, ctx: &Ctx, name: &str) {
    let dir = ctx.dir;
    let path = dir.join(name);
    if !path.is_file() {
        return;
    }
    r.at(&format!("{}/{name}", ctx.display));
    let text = read(&path);
    let mut in_children = false;
    for line in read_lines(&text) {
        if line == b"children:" {
            in_children = true;
            continue;
        }
        if !in_children {
            continue;
        }
        match list_item(line) {
            Some(child) => {
                let broken = if ctx.managed {
                    layered::link_exists(ctx, &path, child) == Some(false)
                } else {
                    !join_raw(dir, child).is_file()
                };
                if !child.contains(&b'{') && broken {
                    r.error(
                        "SF22",
                        &cat!(
                            name,
                            ": child '",
                            child,
                            "' listed in frontmatter but file doesn't exist"
                        ),
                    );
                }
            }
            None => in_children = false,
        }
    }
}

/// `^[[:space:]]*-[[:space:]]+(.*)` → the text after the dash and its spaces.
fn list_item(line: &[u8]) -> Option<&[u8]> {
    let rest = trim_start_space(line).strip_prefix(b"-")?;
    let after = trim_start_space(rest);
    (after.len() < rest.len()).then_some(after)
}

/// "Validate feature folders" for one feature directory.
fn feature(cx: &crate::api::Execution<'_>, r: &mut Report, ctx: &Ctx, fdir: &Path) {
    let fname = name_of(fdir);
    let label = format!("features/{fname}");
    let dsp = ctx.display;
    r.line(format!("--- {label}/ ---").as_bytes());
    for required in ["product.md", "tech.md"] {
        let file = fdir.join(required);
        if !file.is_file() {
            r.at(&format!("{dsp}/{label}/{required}"));
            r.error(
                "SF23",
                format!("{label}/: missing required '{required}'").as_bytes(),
            );
            continue;
        }
        let doc = format!("{label}/{required}");
        r.examine(&format!("{dsp}/{label}/{required}"));
        let text = read(&file);
        if !feature_doc(r, &text, &doc, required) {
            continue;
        }
        let kind = required.trim_end_matches(".md");
        content::feature_frontmatter(r, &text, doc.as_bytes(), kind);
        // P3c-R11: REMOVED blocks are deletions, not requirements.
        let reqs = if required == "product.md" {
            crate::delta::without_removed(&text)
        } else {
            text.clone()
        };
        if required == "product.md" {
            content::feature_scope(r, &text, doc.as_bytes());
            content::requirement_population(r, &reqs, doc.as_bytes());
        }
        content::requirements_scenarios(r, &reqs, doc.as_bytes());
        content::scenario_grammar(r, &reqs, doc.as_bytes());
        for line in lines(&text) {
            for link in md_links(line) {
                let target = md_link_target(link);
                if target.is_empty() || !target.ends_with(b".md") || target.starts_with(b"http") {
                    continue;
                }
                if (target == b"design.md" || target == b"plan.md")
                    && !join_raw(fdir, &target).is_file()
                {
                    continue;
                }
                let broken = if ctx.managed {
                    layered::link_exists(ctx, &file, &target) == Some(false)
                } else {
                    !resolve_in(fdir, &target).is_file()
                };
                if broken {
                    r.error("SF22", &cat!(doc, ": broken link to '", target, "'"));
                }
            }
        }
    }
    for optional in ["design.md", "plan.md"] {
        let file = fdir.join(optional);
        if !file.is_file() {
            continue;
        }
        let doc = format!("{label}/{optional}");
        r.examine(&format!("{dsp}/{label}/{optional}"));
        let text = read(&file);
        if !feature_doc(r, &text, &doc, optional) {
            continue;
        }
        content::feature_frontmatter(r, &text, doc.as_bytes(), optional.trim_end_matches(".md"));
        if optional == "design.md" {
            content::design_tokens(r, &text, doc.as_bytes());
            if ctx.external_lint
                && let Some(project) = ctx.project
            {
                lint_design(
                    cx,
                    r,
                    project,
                    &if ctx.managed {
                        file.to_string_lossy().into_owned()
                    } else {
                        format!("{}/{label}/design.md", ctx.display)
                    },
                    doc.as_bytes(),
                );
            }
        }
        if optional == "plan.md" {
            content::plan_structure(r, &text, doc.as_bytes());
            content::id_traceability(r, &fdir.join("product.md"), &text, label.as_bytes());
            content::cross_deps(r, &text, &fname, doc.as_bytes());
        }
        content::requirements_scenarios(r, &text, doc.as_bytes());
        content::scenario_grammar(r, &text, doc.as_bytes());
    }
    r.green(format!("{label}/: checked").as_bytes());
    r.line(b"");
}

/// Frontmatter, `type:`/`updated:` and expected-type checks of one feature
/// doc. False when it has no frontmatter (the oracle `continue`s).
fn feature_doc(r: &mut Report, text: &[u8], doc: &str, file: &str) -> bool {
    if first_line(text) != b"---" {
        r.error(
            "SF20",
            format!("{doc}: missing YAML frontmatter").as_bytes(),
        );
        return false;
    }
    if !has_line_starting(text, b"type:") {
        r.error(
            "SF20",
            format!("{doc}: missing 'type:' in frontmatter").as_bytes(),
        );
    }
    if !has_line_starting(text, b"updated:") {
        r.error(
            "SF20",
            format!("{doc}: missing 'updated:' in frontmatter").as_bytes(),
        );
    }
    let expected = format!("feature-{}", file.trim_end_matches(".md"));
    if !has_line_starting(text, format!("type: {expected}").as_bytes()) {
        r.warn(
            "SF20",
            format!("{doc}: expected 'type: {expected}'").as_bytes(),
        );
    }
    true
}

/// `cd "$feature_dir" && [[ -f "$target" ]]`: absolute targets stay absolute.
fn resolve_in(dir: &Path, target: &[u8]) -> PathBuf {
    if target.first() == Some(&b'/') {
        join_raw(Path::new(""), target.get(1..).unwrap_or_default())
    } else {
        join_raw(dir, target)
    }
}

/// "Validate CLAUDE.md links": only links into the spec root are checked.
fn claude_md(r: &mut Report, project: &Path, display: &str) {
    let path = project.join("CLAUDE.md");
    if !path.is_file() {
        return;
    }
    r.line(b"--- CLAUDE.md ---");
    r.examine("CLAUDE.md");
    let prefix = format!("{display}/");
    let text = read(&path);
    for line in lines(&text) {
        for link in md_links(line) {
            let target = md_link_target(link);
            let into_spec = target.starts_with(prefix.as_bytes())
                && target.ends_with(b".md")
                && target.len() >= prefix.len() + 3;
            // An outside `--root` displays as an absolute path; check it as is.
            let checked = resolve_in(project, &target);
            if into_spec && !checked.is_file() {
                r.error("SF22", &cat!("CLAUDE.md: broken link to '", target, "'"));
            }
        }
    }
    r.green(b"CLAUDE.md: checked");
    r.line(b"");
}

/// SF13: stale non-`.md` links to `features/` or `archive/` from the root hubs.
fn sf13(r: &mut Report, dir: &Path, display: &str) {
    for name in ENTRYPOINTS {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        r.at(&format!("{display}/{name}"));
        let text = read(&path);
        for line in lines(&text) {
            for target in paren_links(line) {
                if target.ends_with(b".md")
                    || target.contains(&b'{')
                    || join_raw(dir, target).exists()
                {
                    continue;
                }
                r.warn(
                    "SF13",
                    &cat!(
                        "SF13: stale link in ",
                        display,
                        "/",
                        name,
                        " → ",
                        target,
                        " (not found)"
                    ),
                );
            }
        }
    }
}

/// SF15: root spec length over `$SPEC_ROOT_MAX_LINES` (default 300) newlines.
fn sf15(cx: &crate::api::Execution<'_>, r: &mut Report, dir: &Path, display: &str) {
    let raw = cx
        .var("SPEC_ROOT_MAX_LINES")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "300".to_string());
    // `[[ $count -gt $max_lines ]]` is bash arithmetic; an invalid value is
    // an arithmetic error, so the comparison never succeeds.
    let max = parse_arith(&raw);
    for name in ROOT_NAMES {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        r.at(&format!("{display}/{name}"));
        let count = read(&path).iter().filter(|&&b| b == b'\n').count();
        if max.is_some_and(|m| i64::try_from(count).is_ok_and(|c| c > m)) {
            r.warn("SF15", format!("SF15: {display}/{name} is {count} lines (>{raw}); consider splitting into a branch doc (product-{{topic}}.md, tech-{{topic}}.md)").as_bytes());
        }
    }
}

/// The subset of bash integer arithmetic SF15 needs: surrounding blanks,
/// optional sign, `0x` hex, leading-`0` octal, else decimal. `None` is an
/// arithmetic error (bad digit, bad base, overflow).
fn parse_arith(raw: &str) -> Option<i64> {
    let t = raw.trim_matches(|c: char| c.is_ascii_whitespace());
    let (neg, body) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    let (radix, digits) =
        if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16, h)
        } else if body.len() > 1 && body.starts_with('0') {
            (8, &body[1..])
        } else {
            (10, body)
        };
    if digits.is_empty() || !digits.bytes().all(|b| (b as char).is_digit(radix)) {
        return None;
    }
    let v = i64::from_str_radix(digits, radix).ok()?;
    Some(if neg { -v } else { v })
}

/// SF16: lessons without a `**Tags:**` line. A final line without a
/// newline is not read (the oracle's `while read` drops it).
fn sf16(r: &mut Report, dir: &Path, display: &str) {
    let path = dir.join("lessons.md");
    if !path.is_file() {
        return;
    }
    r.at(&format!("{display}/lessons.md"));
    let text = read(&path);
    let mut title: Vec<u8> = Vec::new();
    let mut has_tags = false;
    let flag = |r: &mut Report, title: &[u8], has_tags: bool| {
        if !title.is_empty() && !has_tags {
            r.warn(
                "SF16",
                &cat!(
                    "SF16: lesson '",
                    title,
                    "' in lessons.md has no **Tags:** line"
                ),
            );
        }
    };
    for line in read_lines(&text) {
        if line.starts_with(b"###") && line.get(3).is_some_and(|&c| is_space(c)) {
            flag(r, &title, has_tags);
            title = strip_prefix_or(line, b"### ").to_vec();
            has_tags = false;
        } else if line.starts_with(b"**Tags:**") {
            has_tags = true;
        }
    }
    flag(r, &title, has_tags);
}

/// SF4: the optional external design.md linter (`VIBE_DESIGN_LINT=1`),
/// advisory and graceful-degrade, run from the project like the oracle.
fn lint_design(
    cx: &crate::api::Execution<'_>,
    r: &mut Report,
    project: &Path,
    rel: &str,
    label: &[u8],
) {
    if cx.var_os("VIBE_DESIGN_LINT").as_deref() != Some(OsStr::new("1")) {
        return;
    }
    if !on_path(cx, "node") || !on_path(cx, "npx") {
        r.warn(
            "SF4",
            &cat!(label, ": design.md lint skipped (node/npx not found)"),
        );
        return;
    }
    let reachable = cx
        .command("curl")
        .args(["-fsS", "--max-time", "3", "https://registry.npmjs.org/"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !reachable {
        r.warn(
            "SF4",
            &cat!(label, ": design.md lint skipped (npm registry unreachable)"),
        );
        return;
    }
    let (ok, mut text) = match lint_command(cx, rel)
        .current_dir(project)
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) if cfg!(unix) => (o.status.success(), o.stdout),
        Ok(o) => (o.status.success(), [o.stdout, o.stderr].concat()),
        Err(_) => (false, Vec::new()),
    };
    if ok {
        return;
    }
    r.warn(
        "SF4",
        &cat!(label, ": design.md lint reported issues (advisory)"),
    );
    while text.last() == Some(&b'\n') {
        text.pop();
    }
    for line in text.split(|&b| b == b'\n') {
        if !line.is_empty() {
            r.warn("SF4", &cat!(label, ":   ", line));
        }
    }
}

/// `$(npx … 2>&1)`: on unix one shell pipe keeps stdout and stderr in write order.
#[cfg(unix)]
fn lint_command(cx: &crate::api::Execution<'_>, rel: &str) -> Command {
    let mut cmd = cx.command("sh");
    cmd.args([
        "-c",
        "npx --yes @google/design.md lint \"$1\" 2>&1",
        "sh",
        rel,
    ]);
    cmd
}

#[cfg(not(unix))]
fn lint_command(cx: &crate::api::Execution<'_>, rel: &str) -> Command {
    let mut cmd = cx.command("npx");
    cmd.args(["--yes", "@google/design.md", "lint", rel]);
    cmd
}

/// `command -v <name>`: an executable file in a `PATH` directory.
fn on_path(cx: &crate::api::Execution<'_>, name: &str) -> bool {
    cx.var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|dir| crate::api::executable(&cx.runtime.cwd.join(dir).join(name)))
    })
}

/// Managed validation never grants external-process capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationScope {
    SpecOnly,
    WithCode,
}
#[derive(Clone, Debug)]
pub struct ValidateRequest {
    pub selector: crate::ContextSelector,
    pub scope: ValidationScope,
    pub strict: bool,
}
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct ValidationResult {
    pub strict: bool,
    pub checks: Vec<(String, String)>,
    pub errors: u32,
    pub warnings: u32,
    pub examined: usize,
    pub layout: String,
    pub findings: Vec<ValidationFinding>,
    pub diagnostics: Vec<Diagnostic>,
}
#[derive(Clone, Debug)]
pub struct ValidationFinding {
    pub check: String,
    pub severity: String,
    pub file: String,
    pub message: String,
}
impl ValidationResult {
    pub(crate) fn value(&self) -> serde_json::Value {
        serde_json::json!({"strict":self.strict,"checks":self.checks.iter().map(|(id,level)|serde_json::json!({"id":id,"level":level})).collect::<Vec<_>>(),"errors":self.errors,"warnings":self.warnings,"examined":self.examined,"layout":self.layout,"findings":self.findings.iter().map(|f|serde_json::json!({"check":f.check,"severity":f.severity,"file":f.file,"message":f.message})).collect::<Vec<_>>(),"diagnostics":self.diagnostics.iter().map(|d|serde_json::json!({"code":d.code,"message":d.message})).collect::<Vec<_>>()})
    }
    pub(crate) fn from_report(
        r: Report,
        layout: layered::Layout,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        Self {
            strict: r.levels().strict(),
            checks: check::CHECKS
                .iter()
                .map(|c| (c.id.into(), r.levels().describe(c.id).into()))
                .collect(),
            errors: r.errors,
            warnings: r.warnings,
            examined: r.examined(),
            layout: layout.as_str().into(),
            findings: r
                .findings
                .into_iter()
                .map(|f| ValidationFinding {
                    check: f.check.into(),
                    severity: f.severity.as_str().into(),
                    file: f.file,
                    message: lossy(&f.message),
                })
                .collect(),
            diagnostics,
        }
    }
}
pub(crate) fn context_result(
    runtime: &crate::Runtime,
    context: &crate::SpecContext,
    scope: ValidationScope,
    strict: bool,
) -> Result<ValidationResult, crate::SpecError> {
    crate::documents::collect(context)?;
    if scope == ValidationScope::WithCode {
        context.require_code()?;
    }
    let cx = crate::api::Execution::new(runtime);
    let code = if scope == ValidationScope::WithCode {
        context.checkout.as_deref()
    } else {
        None
    };
    let (levels, mut diagnostics) = check::load_data(&cx, context.checkout.as_deref(), strict)
        .map_err(|e| crate::SpecError::new("invalid_config", e))?;
    let (report, layout, _) = produce(
        &cx,
        &context.spec_root,
        code,
        &context.artifact_root,
        "spec",
        "superpowers",
        levels,
        strict,
        None,
        true,
        false,
    );
    if scope == ValidationScope::SpecOnly {
        diagnostics.push(Diagnostic {
            code: "code_checks_skipped".into(),
            message: "Code references and checkout checks were not examined".into(),
        });
    }
    if context.checkout.is_none() {
        diagnostics.push(Diagnostic{code:"code_config_unavailable".into(),message:"Checkout-local configuration is unavailable; defaults and explicit runtime overrides apply".into()});
    }
    if cx.var_os("VIBE_DESIGN_LINT").as_deref() == Some(OsStr::new("1")) {
        diagnostics.push(Diagnostic {
            code: "external_lint_disabled".into(),
            message: "External design lint is disabled for managed validation".into(),
        });
    }
    Ok(ValidationResult::from_report(report, layout, diagnostics))
}
impl crate::SpecApi {
    pub fn validate(
        &self,
        request: &ValidateRequest,
    ) -> Result<(crate::SpecContext, ValidationResult), crate::SpecError> {
        crate::transaction::read_typed(self, &request.selector, |context| {
            context_result(&self.runtime, context, request.scope, request.strict)
        })
    }
}
/// Validate a completed managed tree without code, registry lookup, writes or external lint.
/// Reconciliation publication requires zero errors; warnings remain diagnostics.
pub(crate) fn completed_tree(
    runtime: &crate::Runtime,
    context: &crate::SpecContext,
    spec: &Path,
    artifacts: &Path,
) -> Result<ValidationResult, crate::SpecError> {
    let mut tree = context.clone();
    tree.spec_root = spec.into();
    tree.artifact_root = artifacts.into();
    tree.checkout = None;
    tree.code_available = false;
    context_result(runtime, &tree, ValidationScope::SpecOnly, false)
}

pub(crate) fn legacy_context_result(
    runtime: &crate::Runtime,
    context: &crate::SpecContext,
    scope: ValidationScope,
    strict: bool,
    changed: bool,
    file: Option<&str>,
) -> Result<ValidationResult, crate::SpecError> {
    crate::documents::collect(context)?;
    if scope == ValidationScope::WithCode {
        context.require_code()?;
    }
    let cx = crate::api::Execution::new(runtime);
    let (levels, diagnostics) = check::load_data(&cx, context.checkout.as_deref(), strict)
        .map_err(|e| crate::SpecError::new("invalid_config", e))?;
    let changed = if changed {
        Some(crate::transaction::changed_documents(
            &crate::SpecApi::new(runtime.clone())?,
            context,
        )?)
    } else {
        None
    };
    let (report, layout, _) = produce(
        &cx,
        &context.spec_root,
        if scope == ValidationScope::WithCode {
            context.checkout.as_deref()
        } else {
            None
        },
        &context.artifact_root,
        "spec",
        "superpowers",
        levels,
        strict,
        changed.as_ref(),
        true,
        true,
    );
    let mut result = ValidationResult::from_report(report, layout, diagnostics);
    if let Some(changed) = changed {
        result
            .findings
            .retain(|f| f.file.is_empty() || changed.contains(&f.file));
        result.errors = result
            .findings
            .iter()
            .filter(|f| f.severity == "error")
            .count() as u32;
        result.warnings = result
            .findings
            .iter()
            .filter(|f| f.severity == "warning")
            .count() as u32;
    }
    if let Some(file) = file {
        let physical = runtime.cwd.join(file);
        let label = physical
            .strip_prefix(&context.spec_root)
            .map(|p| format!("spec/{}", p.to_string_lossy()))
            .or_else(|_| {
                physical
                    .strip_prefix(&context.artifact_root)
                    .map(|p| format!("superpowers/{}", p.to_string_lossy()))
            })
            .unwrap_or_else(|_| file.into());
        result.findings.retain(|f| f.file == label);
        result.errors = result
            .findings
            .iter()
            .filter(|f| f.severity == "error")
            .count() as u32;
        result.warnings = result
            .findings
            .iter()
            .filter(|f| f.severity == "warning")
            .count() as u32;
    }
    Ok(result)
}
pub(crate) fn render_managed(
    result: ValidationResult,
    format: Format,
    event: Option<&str>,
) -> (u8, Vec<u8>) {
    let code = if result.errors > 0 {
        exit::FINDINGS
    } else {
        exit::OK
    };
    let out = match format {
        Format::Json => {
            let mut v = result.value();
            if let Some(map) = v.as_object_mut() {
                map.remove("diagnostics");
            }
            for finding in v["findings"].as_array_mut().into_iter().flatten() {
                if finding["file"] == ""
                    && let Some(object) = finding.as_object_mut()
                {
                    object.remove("file");
                }
            }
            v["v"] = serde_json::json!(1);
            v["root"] = serde_json::json!("spec");
            format!("{v}\n").into_bytes()
        }
        Format::Text => {
            let mut out = "Validating spec/...\n\n".to_string();
            for f in &result.findings {
                out += &format!("{} {} {}: {}\n", f.check, f.severity, f.file, f.message);
            }
            out += &format!(
                "========================\nErrors:   {}\nWarnings: {}\n",
                result.errors, result.warnings
            );
            out.into_bytes()
        }
        Format::Hook => {
            if result.findings.is_empty() {
                Vec::new()
            } else {
                let text = result
                    .findings
                    .iter()
                    .map(|f| format!("{} {} {}: {}", f.check, f.severity, f.file, f.message))
                    .collect::<Vec<_>>()
                    .join("\n");
                let v = if event == Some("PostToolUse") {
                    serde_json::json!({"hookSpecificOutput":{"hookEventName":"PostToolUse","additionalContext":text}})
                } else {
                    serde_json::json!({"systemMessage":text})
                };
                format!("{v}\n").into_bytes()
            }
        }
    };
    (code, out)
}

fn claude_anchored(r: &mut Report, project: &Path, spec: &Path, display: &str) {
    let path = project.join("CLAUDE.md");
    if !path.is_file() {
        return;
    }
    r.examine("CLAUDE.md");
    if !path.canonicalize().is_ok_and(|p| p.starts_with(project)) {
        r.error("SF22", b"CLAUDE.md: link escapes the selected checkout");
        return;
    }
    for line in lines(&read(&path)) {
        for raw in md_links(line) {
            let target = md_link_target(raw);
            let text = lossy(&target);
            if let Some(relative) = text
                .strip_prefix(&format!("{display}/"))
                .or_else(|| text.strip_prefix("spec/"))
                .or_else(|| text.strip_prefix("docs/spec/"))
            {
                let physical = layered::lexical(&spec.join(relative));
                if crate::registry::confined(spec, &physical).is_err() || !physical.is_file() {
                    r.error(
                        "SF22",
                        format!("CLAUDE.md: broken link to '{text}'").as_bytes(),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_arith;

    #[test]
    fn parse_arith_follows_bash() {
        assert_eq!(parse_arith("300"), Some(300));
        assert_eq!(parse_arith(" 300 "), Some(300));
        assert_eq!(parse_arith("010"), Some(8));
        assert_eq!(parse_arith("0x10"), Some(16));
        assert_eq!(parse_arith("-5"), Some(-5));
        assert_eq!(parse_arith("+7"), Some(7));
        assert_eq!(parse_arith("0"), Some(0));
        assert_eq!(parse_arith("1x"), None);
        assert_eq!(parse_arith("09"), None);
        assert_eq!(parse_arith("abc"), None);
        assert_eq!(parse_arith("99999999999999999999"), None);
    }
}

#[cfg(test)]
mod completed_tree_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn spec_projects_mcp_5_completed_tree_requires_zero_errors_and_uses_physical_markers() {
        let owner = vibe_core::testscratch::scratch("lifecycle", "completed-tree");
        let spec = owner.join("supplied-spec");
        let artifacts = owner.join("supplied-artifacts");
        let context = crate::SpecContext {
            refresh: Default::default(),
            project_id: None,
            mode: crate::StorageMode::RepoFirst,
            checkout: None,
            code_ref: None,
            code_head: None,
            code_available: false,
            spec_root: spec.clone(),
            artifact_root: artifacts.clone(),
            spec_revision: None,
            revision_token: String::new(),
        };
        let runtime = crate::Runtime {
            cwd: owner.to_path_buf(),
            env: std::collections::BTreeMap::from([("VIBE_DESIGN_LINT".into(), "1".into())]),
        };
        for change in crate::init::plan(&context).unwrap() {
            let path = crate::documents::path(&context, &change.path).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, change.content.unwrap()).unwrap();
        }
        let result = completed_tree(&runtime, &context, &spec, &artifacts).unwrap();
        assert_eq!(result.errors, 0);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "external_lint_disabled")
        );
        std::fs::write(spec.join("product.md"), "Missing frontmatter\n").unwrap();
        let result = completed_tree(&runtime, &context, &spec, &artifacts).unwrap();
        assert!(result.errors > 0);
        assert!(
            result
                .findings
                .iter()
                .any(|f| f.check == "SF20" && f.file == "spec/product.md")
        );
        std::fs::write(
            spec.join("product.md"),
            "<!-- vibe-spec: allow SF20 -->\nMissing frontmatter\n",
        )
        .unwrap();
        let result = completed_tree(&runtime, &context, &spec, &artifacts).unwrap();
        assert_eq!(result.errors, 0, "{result:?}");
    }
}

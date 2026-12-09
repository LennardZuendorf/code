//! The tooling manifest: the one declaration of what vibe's skills assume, and the verdict
//! `vibe install` and `vibe doctor` share. See `docs/spec/features/tooling-manifest/tech.md`.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::adapters::marketplace::{self, SetChoice};
use crate::cmd::common;
use crate::cmd::doctor::find_on_path;
use crate::paths::Harness;
use crate::state::State;
use crate::store::Store;

/// How an item is obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mechanism {
    /// A link beside the `vibe` binary that `vibe install` creates.
    Shipped,
    /// A plugin of the official marketplace, installed through the host's own CLI.
    Marketplace,
    /// A program the host machine provides; vibe reports it and its fix, never installs it.
    OnPath,
}

impl Mechanism {
    /// The name `vibe doctor --json` carries.
    pub fn id(self) -> &'static str {
        match self {
            Mechanism::Shipped => "shipped",
            Mechanism::Marketplace => "marketplace",
            Mechanism::OnPath => "on-path",
        }
    }
}

/// One piece of tooling vibe expects.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    /// Stable id: `superpowers`, `vibe-spec`, `jq`.
    pub id: &'static str,
    /// One line for the report.
    pub what: &'static str,
    /// How it is obtained.
    pub mechanism: Mechanism,
    /// Every harness that needs it; empty means every harness.
    pub hosts: &'static [Harness],
    /// True when the shipped skills fail without it.
    pub required: bool,
    /// The install command for an [`Mechanism::OnPath`] item; empty otherwise.
    pub hint: &'static str,
}

/// Every harness: the `hosts` of an item every host needs.
const EVERY: &[Harness] = &[
    Harness::Claude,
    Harness::Codex,
    Harness::Opencode,
    Harness::Droid,
    Harness::Hermes,
    Harness::Omp,
];
/// The harnesses that install a plugin from the official marketplace.
const PLUGIN_HOSTS: &[Harness] = &[
    Harness::Claude,
    Harness::Codex,
    Harness::Droid,
    Harness::Omp,
];
/// The one harness whose flow uses `feature-dev`.
const CLAUDE_ONLY: &[Harness] = &[Harness::Claude];

/// The declaration. Order is the report's order.
pub const ITEMS: &[Item] = &[
    Item {
        id: "vibe-spec",
        what: "the spec skill and the hooks",
        mechanism: Mechanism::Shipped,
        hosts: EVERY,
        required: true,
        hint: "",
    },
    Item {
        id: "vibe-flow",
        what: "the flow skill and the hooks",
        mechanism: Mechanism::Shipped,
        hosts: EVERY,
        required: true,
        hint: "",
    },
    Item {
        id: "superpowers",
        what: "the plugin the flow delegates its states to",
        mechanism: Mechanism::Marketplace,
        hosts: PLUGIN_HOSTS,
        required: true,
        hint: "",
    },
    Item {
        id: "feature-dev",
        what: "the Claude flow's design and review path",
        mechanism: Mechanism::Marketplace,
        hosts: CLAUDE_ONLY,
        required: true,
        hint: "",
    },
    Item {
        id: "bash",
        what: "the shipped skills' legacy scripts",
        mechanism: Mechanism::OnPath,
        hosts: EVERY,
        required: false,
        hint: "install bash (bash 3.2+ works; macOS ships it as /bin/bash)",
    },
    Item {
        id: "jq",
        what: "the bash hook fallback and the legacy scripts",
        mechanism: Mechanism::OnPath,
        hosts: EVERY,
        required: false,
        hint: "brew install jq / apt-get install jq",
    },
    Item {
        id: "git",
        what: "task workspaces and `vibe-spec promote`",
        mechanism: Mechanism::OnPath,
        hosts: EVERY,
        required: false,
        hint: "brew install git / apt-get install git",
    },
];

/// The item called `id`, when the manifest declares one.
pub fn item(id: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.id == id)
}

/// What the verdict says about one item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// This run added it (a link it created, a record it wrote).
    Installed,
    /// It was there before this run and still is.
    Present,
    /// It is wanted and absent.
    Missing,
    /// A live listing was unavailable; ownership alone cannot establish presence.
    Unknown,
    /// No selected harness needs it, or no host's plugin set wants it.
    NotNeeded,
    /// A shipped item beside a build-directory binary: install deliberately writes no link there.
    Skipped,
}

impl Status {
    /// The word the report line carries.
    pub fn id(self) -> &'static str {
        match self {
            Status::Installed => "installed",
            Status::Present => "present",
            Status::Missing => "missing",
            Status::Unknown => "unknown",
            Status::NotNeeded => "not-needed",
            Status::Skipped => "skipped",
        }
    }
}

/// One item's verdict.
#[derive(Clone, Debug)]
pub struct ToolRow {
    /// The item's id.
    pub id: &'static str,
    /// How it is obtained.
    pub mechanism: Mechanism,
    /// Whether the shipped skills fail without it.
    pub required: bool,
    /// The selected harnesses that need it; empty when none does.
    pub hosts: Vec<Harness>,
    /// What the verdict is.
    pub status: Status,
    /// Why it is not present, or what to do about it; empty when there is nothing to say.
    pub detail: String,
}

impl ToolRow {
    /// The report line: `tooling <id> <status>`, plus ` \u{2014} <detail>` when there is one.
    pub fn line(&self) -> String {
        let head = format!("tooling {} {}", self.id, self.status.id());
        if self.detail.is_empty() {
            head
        } else {
            format!("{head} \u{2014} {}", self.detail)
        }
    }
}

/// The harnesses of `it` that are selected; empty when none is.
fn needed(it: &Item, selected: &[Harness]) -> Vec<Harness> {
    let wants = if it.hosts.is_empty() { EVERY } else { it.hosts };
    selected
        .iter()
        .copied()
        .filter(|h| wants.contains(h))
        .collect()
}

/// The detail of a `NotNeeded` row: which harnesses would have needed it and were not detected.
fn absent_detail(it: &Item) -> String {
    let hosts = if it.hosts.is_empty() { EVERY } else { it.hosts };
    // Canonical harness order, as every other list on the command line.
    let ids: Vec<&str> = hosts.iter().map(|h| h.id()).collect();
    format!("{} not detected", ids.join(", "))
}

/// True when `state` records `<id>@claude-plugins-official` for `h`.
fn recorded(state: &State, h: Harness, id: &str) -> bool {
    let want = format!("{id}@{}", marketplace::MARKETPLACE);
    state
        .owned
        .extra_plugins
        .get(h.id())
        .is_some_and(|list| list.contains(&want))
}

/// The link of `id` beside the real path of `exe`.
fn link_path(exe: &Path, id: &str) -> Option<std::path::PathBuf> {
    let real = fs::canonicalize(exe).ok()?;
    real.parent().map(|p| p.join(id))
}

/// True when `<canonical exe's parent>/<id>` is a symlink resolving to the canonical `exe`.
fn link_points_to(exe: &Path, id: &str) -> bool {
    let Some(link) = link_path(exe, id) else {
        return false;
    };
    let Ok(real) = fs::canonicalize(exe) else {
        return false;
    };
    fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink())
        && fs::canonicalize(&link).is_ok_and(|p| p == real)
}

/// True when something that is not vibe's link already occupies `<id>`'s place beside `exe`.
fn occupied(exe: &Path, id: &str) -> bool {
    link_path(exe, id)
        .is_some_and(|link| fs::symlink_metadata(&link).is_ok() && !link_points_to(exe, id))
}

/// The ids this run's plan added: a shipped link record or a marketplace plugin record that the
/// state did not carry before. Used for the `installed` word in the report; doctor has no run
/// context and reads the same records as `present`.
pub fn installed_ids(old: &State, new: &State) -> BTreeSet<&'static str> {
    let plugin = |state: &State| -> BTreeSet<String> {
        state
            .owned
            .extra_plugins
            .values()
            .flatten()
            .cloned()
            .collect()
    };
    let links = |state: &State| -> BTreeSet<String> {
        state
            .owned
            .links
            .iter()
            .filter_map(|(path, _)| {
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
            })
            .collect()
    };
    let (before_plugins, after_plugins) = (plugin(old), plugin(new));
    let (before_links, after_links) = (links(old), links(new));
    let mut ids = BTreeSet::new();
    for it in ITEMS {
        let added = match it.mechanism {
            Mechanism::Marketplace => {
                let id = format!("{}@{}", it.id, marketplace::MARKETPLACE);
                after_plugins.contains(&id) && !before_plugins.contains(&id)
            }
            Mechanism::Shipped => after_links.contains(it.id) && !before_links.contains(it.id),
            Mechanism::OnPath => false,
        };
        if added {
            ids.insert(it.id);
        }
    }
    ids
}

fn row(it: &Item, hosts: Vec<Harness>, status: Status, detail: impl Into<String>) -> ToolRow {
    ToolRow {
        id: it.id,
        mechanism: it.mechanism,
        required: it.required,
        hosts,
        status,
        detail: detail.into(),
    }
}

/// The marketplace verdict: what each needed host's wanted set says, then the record.
fn marketplace_verdict(
    it: &Item,
    hosts: Vec<Harness>,
    state: &State,
    store: &Store,
    choice: Option<&SetChoice>,
    installed: &BTreeSet<&'static str>,
) -> ToolRow {
    let choice = choice.cloned().unwrap_or_default();
    let wanted: Vec<(Harness, Vec<String>)> = hosts
        .iter()
        .map(|h| {
            (
                *h,
                marketplace::resolve(&choice, store.config.plugin_install.as_deref(), *h),
            )
        })
        .collect();
    let wanting: Vec<Harness> = wanted
        .iter()
        .filter(|(_, ids)| ids.iter().any(|id| id == it.id))
        .map(|(h, _)| *h)
        .collect();
    if wanting.is_empty() {
        let detail = match choice {
            SetChoice::Set(_) => "excluded by the plugin set (--only or --plugin)".to_string(),
            SetChoice::Default if store.config.plugin_install.is_some() => {
                "excluded by plugins.install".to_string()
            }
            SetChoice::Default if hosts.len() == 1 => {
                format!("{}'s set does not include it", hosts[0].id())
            }
            SetChoice::Default => "no needed host's plugin set includes it".to_string(),
        };
        return row(it, hosts, Status::NotNeeded, detail);
    }
    if installed.contains(it.id) {
        return row(it, hosts, Status::Installed, "");
    }
    let lacking: Vec<&str> = wanting
        .iter()
        .filter(|h| !recorded(state, **h, it.id))
        .map(|h| h.id())
        .collect();
    if !lacking.is_empty() {
        let detail = format!(
            "{} does not record it \u{2014} run `vibe install`",
            lacking.join(", ")
        );
        return row(it, hosts, Status::Missing, detail);
    }
    row(it, hosts, Status::Present, "")
}

// The signature is the design's (`tech.md` §The verdict): eight inputs, one verdict per item.
#[allow(clippy::too_many_arguments)]
fn verdict(
    it: &Item,
    state: &State,
    store: &Store,
    selected: &[Harness],
    path_var: Option<&str>,
    exe: &Path,
    choice: Option<&SetChoice>,
    installed: &BTreeSet<&'static str>,
) -> ToolRow {
    let hosts = needed(it, selected);
    if hosts.is_empty() {
        return row(it, hosts, Status::NotNeeded, absent_detail(it));
    }
    match it.mechanism {
        Mechanism::Marketplace => marketplace_verdict(it, hosts, state, store, choice, installed),
        Mechanism::Shipped => {
            if common::in_build_dir(exe) {
                return row(
                    it,
                    hosts,
                    Status::Skipped,
                    "build-directory binary; links are created from an installed vibe",
                );
            }
            if installed.contains(it.id) {
                return row(it, hosts, Status::Installed, "");
            }
            if link_points_to(exe, it.id) {
                return row(it, hosts, Status::Present, "");
            }
            // Something else already has the name: install keeps it, and the report says so
            // rather than claiming the item is missing (it is there, just not verifiably ours).
            if occupied(exe, it.id) {
                return row(
                    it,
                    hosts,
                    Status::Skipped,
                    "a file or link vibe did not create is in its place \u{2014} kept",
                );
            }
            row(
                it,
                hosts,
                Status::Missing,
                "run vibe install from the installed binary",
            )
        }
        Mechanism::OnPath => {
            if find_on_path(it.id, path_var).is_some() {
                row(it, hosts, Status::Present, "")
            } else {
                row(it, hosts, Status::Missing, it.hint)
            }
        }
    }
}

/// The verdict for every manifest item, in [`ITEMS`] order.
///
/// `installed` holds the ids this run's plan changed: a shipped link it created, or a
/// marketplace record it added. `choice` is `vibe install`'s CLI override; `None` in doctor.
#[allow(clippy::too_many_arguments)]
pub fn evaluate(
    state: &State,
    store: &Store,
    selected: &[Harness],
    path_var: Option<&str>,
    exe: &Path,
    choice: Option<&SetChoice>,
    installed: &BTreeSet<&'static str>,
) -> Vec<ToolRow> {
    ITEMS
        .iter()
        .map(|it| verdict(it, state, store, selected, path_var, exe, choice, installed))
        .collect()
}

/// Marketplace plugins are user-scope: `vibe install --local` leaves them to the user-scope run,
/// so a project-scope report says `not-needed`, with that reason, instead of `missing`. A row
/// that is already `present` or `installed` is a fact about the machine and stays as it is.
pub fn user_scope_not_needed(rows: &mut [ToolRow]) {
    for r in rows
        .iter_mut()
        .filter(|r| r.mechanism == Mechanism::Marketplace && r.status == Status::Missing)
    {
        r.status = Status::NotNeeded;
        r.detail = "user-scope plugin; `vibe install` at user scope installs it".to_string();
    }
}

/// `--only` narrows what the run plans: an item outside the set is deliberately not installed,
/// so a `missing` verdict for it is not a half-install and becomes `not-needed` with that reason.
/// On-path items are not planned at all, so `--only` says nothing about them.
pub fn only_not_needed(rows: &mut [ToolRow], only: &[&'static str]) {
    for r in rows.iter_mut().filter(|r| {
        !only.contains(&r.id) && matches!(r.mechanism, Mechanism::Shipped | Mechanism::Marketplace)
    }) {
        if r.status == Status::Missing {
            r.status = Status::NotNeeded;
            r.detail = format!("not selected by --only ({})", only.join(", "));
        }
    }
}

/// One `"<id>: missing \u{2014} <detail>"` line per row that is required and absent: what makes
/// an install exit 1 instead of reporting a green half-install.
pub fn failed_required(rows: &[ToolRow]) -> Vec<String> {
    rows.iter()
        .filter(|r| r.required && r.status == Status::Missing)
        .map(|r| format!("{}: missing \u{2014} {}", r.id, r.detail))
        .collect()
}

/// Applies host-native observations to marketplace rows, retaining record-based evidence when
/// a host cannot list. A confirmed absence on any needed host takes precedence.
pub fn observe_marketplace(
    rows: &mut [ToolRow],
    state: &State,
    store: &Store,
    observations: &std::collections::BTreeMap<Harness, marketplace::Observation>,
    choice: Option<&SetChoice>,
) {
    use crate::adapters::marketplace::{Observation, lists_user};
    for row in rows
        .iter_mut()
        .filter(|r| r.mechanism == Mechanism::Marketplace && r.status != Status::NotNeeded)
    {
        let mut missing = Vec::new();
        let mut unknown = Vec::new();
        for h in &row.hosts {
            if !marketplace::resolve(
                choice.unwrap_or(&SetChoice::Default),
                store.config.plugin_install.as_deref(),
                *h,
            )
            .iter()
            .any(|id| id == row.id)
            {
                continue;
            }
            let id = format!("{}@{}", row.id, marketplace::MARKETPLACE);
            match observations.get(h) {
                Some(Observation::Listed(text)) if !lists_user(*h, text, &id) => {
                    missing.push(h.id())
                }
                Some(Observation::Listed(_)) => {}
                Some(Observation::Unavailable(_)) => unknown.push(format!(
                    "{}: listing failed ({})",
                    h.id(),
                    if recorded(state, *h, row.id) {
                        "owned"
                    } else {
                        "unowned"
                    }
                )),
                _ => unknown.push(format!(
                    "{}: record-based ({})",
                    h.id(),
                    if recorded(state, *h, row.id) {
                        "owned"
                    } else {
                        "unowned"
                    }
                )),
            }
        }
        if !missing.is_empty() {
            row.status = Status::Missing;
            row.detail = format!(
                "{} does not list it — run `vibe install`",
                missing.join(", ")
            );
        } else if !unknown.is_empty() {
            row.status = Status::Unknown;
            row.detail = unknown.join(", ");
        } else {
            if row.status != Status::Installed {
                row.status = Status::Present;
            }
            row.detail.clear();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::paths::Paths;
    use vibe_core::dirs::Env;
    use vibe_core::testscratch::scratch;

    /// Paths over a scratch home, the home itself, and the reservation that keeps it alive.
    fn paths(name: &str) -> (Paths, std::path::PathBuf, vibe_core::testscratch::Scratch) {
        let home = scratch("vibe-test", name);
        let dir = (*home).to_path_buf();
        let env = Env::new([("HOME".to_string(), dir.display().to_string())], false);
        (Paths::from_env(&env).unwrap(), dir, home)
    }

    fn state_with(h: Harness, ids: &[&str]) -> State {
        let mut state = State::default();
        state.owned.extra_plugins.insert(
            h.id().to_string(),
            ids.iter()
                .map(|id| format!("{id}@{}", marketplace::MARKETPLACE))
                .collect(),
        );
        state
    }

    fn ids() -> Vec<&'static str> {
        ITEMS.iter().map(|i| i.id).collect()
    }

    #[test]
    fn ids_are_unique_and_every_item_declares_a_host() {
        let mut seen = ids();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), ITEMS.len(), "a duplicate id: {seen:?}");
        for it in ITEMS {
            assert!(!it.hosts.is_empty(), "{} declares no host", it.id);
            assert!(!it.what.is_empty(), "{} has no description", it.id);
            if it.mechanism == Mechanism::OnPath {
                assert!(!it.hint.is_empty(), "{} has no hint", it.id);
                assert!(!it.required, "{} cannot be installed by vibe", it.id);
            } else {
                assert!(it.hint.is_empty(), "{} carries an on-path hint", it.id);
            }
        }
    }

    #[test]
    fn shipped_links_beside_an_installed_binary_are_present_and_build_ones_skipped() {
        let (_paths, home, _keep) = paths("tooling-shipped");
        let store = Store::empty();
        let bin = home.join("pkg").join("vibe");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"x").unwrap();
        #[cfg(unix)]
        for name in ["vibe-spec", "vibe-flow"] {
            std::os::unix::fs::symlink(&bin, home.join("pkg").join(name)).unwrap();
        }
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Claude],
            Some(""),
            &bin,
            None,
            &BTreeSet::new(),
        );
        let status = |id: &str| rows.iter().find(|r| r.id == id).unwrap().status;
        #[cfg(unix)]
        {
            assert_eq!(status("vibe-spec"), Status::Present);
            assert_eq!(status("vibe-flow"), Status::Present);
        }
        assert!(
            !failed_required(&rows)
                .iter()
                .any(|l| l.starts_with("vibe-"))
        );

        // A build-directory binary: no links are written there.
        let build = std::path::Path::new(env!("VIBE_BUILD_PROFILE_DIR")).join("vibe");
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Claude],
            Some(""),
            &build,
            None,
            &BTreeSet::new(),
        );
        assert_eq!(
            rows.iter().find(|r| r.id == "vibe-spec").unwrap().status,
            Status::Skipped
        );

        // Nothing beside the binary: missing, and a required failure.
        let bare = home.join("bare").join("vibe");
        fs::create_dir_all(bare.parent().unwrap()).unwrap();
        fs::write(&bare, b"x").unwrap();
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Claude],
            Some(""),
            &bare,
            None,
            &BTreeSet::new(),
        );
        assert_eq!(
            rows.iter().find(|r| r.id == "vibe-spec").unwrap().status,
            Status::Missing
        );
        let shipped: Vec<String> = failed_required(&rows)
            .into_iter()
            .filter(|l| l.starts_with("vibe-"))
            .collect();
        assert_eq!(
            shipped,
            [
                "vibe-spec: missing \u{2014} run vibe install from the installed binary"
                    .to_string(),
                "vibe-flow: missing \u{2014} run vibe install from the installed binary"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn a_name_something_else_occupies_is_skipped_not_missing_and_installed_ids_are_past_tense() {
        let (_paths, home, _keep) = paths("tooling-installed");
        let store = Store::empty();
        let exe = home.join("pkg").join("vibe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"x").unwrap();
        // A file someone else put there: kept, reported, not called missing.
        fs::write(home.join("pkg").join("vibe-spec"), b"mine").unwrap();
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Claude],
            Some(""),
            &exe,
            None,
            &BTreeSet::new(),
        );
        let spec = rows.iter().find(|r| r.id == "vibe-spec").unwrap();
        assert_eq!(spec.status, Status::Skipped);
        assert!(spec.detail.contains("kept"), "{}", spec.detail);
        assert!(
            !failed_required(&rows)
                .iter()
                .any(|l| l.starts_with("vibe-spec:"))
        );

        // A run that added a plugin record and a link says so; doctor, reading the same state
        // with no run context, says `present`.
        let mut new = State::default();
        new.owned.extra_plugins.insert(
            "claude".to_string(),
            vec![format!("superpowers@{}", marketplace::MARKETPLACE)],
        );
        new.owned
            .links
            .push(("pkg/vibe-spec".to_string(), "vibe".to_string()));
        let installed = installed_ids(&State::default(), &new);
        assert!(installed.contains("superpowers"));
        assert!(installed.contains("vibe-spec"));
        assert!(!installed.contains("feature-dev"));
        assert!(!installed.contains("jq"));
        // Re-running with the same state adds nothing.
        assert!(installed_ids(&new, &new).is_empty());
    }

    #[test]
    fn marketplace_rows_follow_the_record_the_set_and_the_hosts() {
        let (_paths, _home, _keep) = paths("tooling-marketplace");
        let store = Store::empty();
        // A build-directory binary: the shipped rows are `skipped`, so the required failures
        // here are the marketplace ones alone.
        let exe = std::path::Path::new(env!("VIBE_BUILD_PROFILE_DIR")).join("vibe");

        // Claude records both: present.
        let rows = evaluate(
            &state_with(Harness::Claude, &["feature-dev", "superpowers"]),
            &store,
            &[Harness::Claude],
            Some(""),
            &exe,
            None,
            &BTreeSet::new(),
        );
        let status = |id: &str| rows.iter().find(|r| r.id == id).unwrap().status;
        assert_eq!(status("superpowers"), Status::Present);
        assert_eq!(status("feature-dev"), Status::Present);

        // Codex alone: superpowers is wanted and absent, feature-dev is not needed at all.
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Codex],
            Some(""),
            &exe,
            None,
            &BTreeSet::new(),
        );
        let feature = rows.iter().find(|r| r.id == "feature-dev").unwrap();
        assert_eq!(feature.status, Status::NotNeeded);
        assert_eq!(feature.detail, "claude not detected");
        let superpowers = rows.iter().find(|r| r.id == "superpowers").unwrap();
        assert_eq!(superpowers.status, Status::Missing);
        assert!(
            superpowers.detail.contains("codex"),
            "{}",
            superpowers.detail
        );
        assert_eq!(
            failed_required(&rows),
            ["superpowers: missing \u{2014} codex does not record it \u{2014} run `vibe install`"]
        );

        // A record this run added: installed, not missing.
        let installed: BTreeSet<&'static str> = ["superpowers"].into_iter().collect();
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Codex],
            Some(""),
            &exe,
            None,
            &installed,
        );
        assert_eq!(
            rows.iter().find(|r| r.id == "superpowers").unwrap().status,
            Status::Installed
        );
        assert!(failed_required(&rows).is_empty());

        // A narrowed set excludes it: not needed, with the reason.
        let set = SetChoice::Set(vec!["superpowers".to_string()]);
        let rows = evaluate(
            &state_with(Harness::Claude, &["feature-dev", "superpowers"]),
            &store,
            &[Harness::Claude],
            Some(""),
            &exe,
            Some(&set),
            &BTreeSet::new(),
        );
        let feature = rows.iter().find(|r| r.id == "feature-dev").unwrap();
        assert_eq!(feature.status, Status::NotNeeded);
        assert!(feature.detail.contains("--only"), "{}", feature.detail);

        // plugins.install without the id: the store's answer, named.
        let mut quiet = Store::empty();
        quiet.config.plugin_install = Some(Vec::new());
        let rows = evaluate(
            &State::default(),
            &quiet,
            &[Harness::Codex],
            Some(""),
            &exe,
            None,
            &BTreeSet::new(),
        );
        let superpowers = rows.iter().find(|r| r.id == "superpowers").unwrap();
        assert_eq!(superpowers.status, Status::NotNeeded);
        assert_eq!(superpowers.detail, "excluded by plugins.install");
    }

    #[test]
    fn on_path_rows_read_the_path_and_carry_the_hint() {
        let (_paths, home, _keep) = paths("tooling-onpath");
        let store = Store::empty();
        let exe = home.join("pkg").join("vibe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"x").unwrap();
        let dir = home.join("hostbin");
        fs::create_dir_all(&dir).unwrap();
        let jq = dir.join("jq");
        fs::write(&jq, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&jq, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path_var = dir.display().to_string();
        let rows = evaluate(
            &State::default(),
            &store,
            &[Harness::Claude],
            Some(&path_var),
            &exe,
            None,
            &BTreeSet::new(),
        );
        let jq = rows.iter().find(|r| r.id == "jq").unwrap();
        assert_eq!(jq.status, Status::Present);
        assert!(jq.detail.is_empty());
        let git = rows.iter().find(|r| r.id == "git").unwrap();
        assert_eq!(git.status, Status::Missing);
        assert_eq!(git.detail, "brew install git / apt-get install git");
        // Optional: reported, never a failure.
        assert!(
            failed_required(&rows)
                .iter()
                .all(|l| !l.starts_with("git:"))
        );

        // No selected harness at all: nothing is needed.
        let rows = evaluate(
            &State::default(),
            &store,
            &[],
            Some(&path_var),
            &exe,
            None,
            &BTreeSet::new(),
        );
        assert!(rows.iter().all(|r| r.status == Status::NotNeeded));
        assert!(
            rows.iter()
                .all(|r| r.detail.contains("not detected") && r.detail.contains("claude"))
        );
    }

    #[test]
    fn a_missing_required_item_names_itself_and_no_optional_one_does() {
        let rows = vec![
            ToolRow {
                id: "superpowers",
                mechanism: Mechanism::Marketplace,
                required: true,
                hosts: vec![Harness::Claude],
                status: Status::Missing,
                detail: "claude does not record it".to_string(),
            },
            ToolRow {
                id: "jq",
                mechanism: Mechanism::OnPath,
                required: false,
                hosts: vec![Harness::Claude],
                status: Status::Missing,
                detail: "brew install jq / apt-get install jq".to_string(),
            },
            ToolRow {
                id: "vibe-spec",
                mechanism: Mechanism::Shipped,
                required: true,
                hosts: vec![Harness::Claude],
                status: Status::NotNeeded,
                detail: "claude not detected".to_string(),
            },
        ];
        assert_eq!(
            failed_required(&rows),
            ["superpowers: missing \u{2014} claude does not record it"]
        );
    }

    #[test]
    fn a_narrowed_or_project_scoped_run_does_not_call_its_own_omissions_missing() {
        let make = |id: &'static str, mechanism: Mechanism| ToolRow {
            id,
            mechanism,
            required: true,
            hosts: vec![Harness::Claude],
            status: Status::Missing,
            detail: "absent".to_string(),
        };
        let mut rows = vec![
            make("vibe-spec", Mechanism::Shipped),
            make("superpowers", Mechanism::Marketplace),
            make("jq", Mechanism::OnPath),
        ];
        rows[2].required = false;
        only_not_needed(&mut rows, &["vibe-spec"]);
        assert_eq!(
            rows[0].status,
            Status::Missing,
            "the selected item is untouched"
        );
        assert_eq!(rows[1].status, Status::NotNeeded);
        assert!(rows[1].detail.contains("--only"), "{}", rows[1].detail);
        assert_eq!(
            rows[2].status,
            Status::Missing,
            "on-path is never planned, so --only says nothing about it"
        );

        let mut rows = vec![
            make("superpowers", Mechanism::Marketplace),
            make("jq", Mechanism::OnPath),
        ];
        // On-path items are optional in the manifest; the point here is that the marketplace
        // row stops failing the run.
        rows[1].required = false;
        user_scope_not_needed(&mut rows);
        assert_eq!(rows[0].status, Status::NotNeeded);
        assert!(rows[0].detail.contains("user scope"), "{}", rows[0].detail);
        assert_eq!(rows[1].status, Status::Missing, "on-path is machine-wide");
        assert!(failed_required(&rows).is_empty());
    }

    #[test]
    fn a_report_line_is_the_id_the_status_and_the_detail() {
        let plain = ToolRow {
            id: "vibe-spec",
            mechanism: Mechanism::Shipped,
            required: true,
            hosts: vec![Harness::Claude],
            status: Status::Present,
            detail: String::new(),
        };
        assert_eq!(plain.line(), "tooling vibe-spec present");
        let said = ToolRow {
            detail: "git not detected".to_string(),
            status: Status::NotNeeded,
            ..plain
        };
        assert_eq!(
            said.line(),
            "tooling vibe-spec not-needed \u{2014} git not detected"
        );
    }
}

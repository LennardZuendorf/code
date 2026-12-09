#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! `vibe doctor` end to end: broken-wiring fixtures first (each one must produce its own named
//! finding), then the clean tree. A check that examines nothing would pass every fixture's
//! clean twin, so the clean test also pins the exact set of informational findings.
mod cmd_support;
mod common;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use cmd_support::*;
use common::{Home, Out};
use vibe_core::json::{self, Value};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HOSTS: [&str; 6] = ["claude", "codex", "droid", "opencode", "hermes", "omp"];

fn assert_ok(out: &Out) {
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// A host CLI that logs its calls and answers `plugin list` with `<home>/<id>-list.txt`.
fn fake_listing(home: &Home, id: &str) {
    let dir = home.bin_dir();
    let script = format!(
        "#!/bin/sh\nprintf '%s\\037' \"$@\" >> '{log}'\nprintf '\\n' >> '{log}'\n\
         if [ \"$1\" = plugin ] && [ \"$2\" = marketplace ] && [ \"$3\" = list ]; then
\
           case '{id}' in droid) echo 'No marketplaces registered.';; omp) echo 'No marketplaces configured';; esac
\
           exit 0
\
         fi
\
         if [ \"$1\" = plugin ]; then case \"$2\" in list) cat '{list}' 2>/dev/null || :;; install|add) printf '%s\\n' \"$3\" >> '{list}';; esac; fi\nexit 0\n",
        log = home.path(&format!("{id}-argv.log")).display(),
        list = home.path(&format!("{id}-list.txt")).display(),
    );
    common::write_exec(&dir.join(id), &script);
}

/// Runs the copy `bin` of vibe in `home`, with the fake CLIs on `PATH`.
fn run_copy(home: &Home, bin: &Path, args: &[&str]) -> Out {
    // `bin` is a copy written moments ago, possibly with a writer still open in
    // another test thread. On Linux exec of such a file fails with ETXTBSY
    // (errno 26, `ExecutableFileBusy`) — a harness race, not a product failure —
    // which made `cmd_doctor` flake on the ubuntu legs. Retry briefly instead.
    let mut busy = 0;
    let o = loop {
        match Command::new(bin)
            .args(args)
            .current_dir(&home.dir)
            .env_clear()
            .env("HOME", &home.dir)
            .env("LC_ALL", "C")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", home.path("bin").display()),
            )
            .output()
        {
            Ok(o) => break o,
            Err(e) if e.raw_os_error() == Some(26) && busy < 20 => {
                busy += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => panic!("running {} failed: {e}", bin.display()),
        }
    };
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn listing(id: &str) -> String {
    listing_scoped(id, "user")
}

/// The official marketplace's plugins a healthy install leaves on `id`.
fn extras_listing(id: &str) -> &'static [&'static str] {
    match id {
        "claude" => &[
            "feature-dev@claude-plugins-official",
            "superpowers@claude-plugins-official",
        ],
        "codex" | "droid" | "omp" => &["superpowers@claude-plugins-official"],
        _ => &[],
    }
}

/// What the host's `plugin list` prints for vibe installed at `scope` (Claude's block shows
/// it as `Scope:`), with the marketplace's plugins when `extras` is set.
fn listing_text(id: &str, scope: &str, extras: bool) -> String {
    let vibe = match id {
        "claude" => format!(
            "Installed plugins:\n\n  \u{276f} vibe@vibe\n    Version: {VERSION}\n    Scope: {scope}\n    Status: \u{2714} enabled\n"
        ),
        "codex" => format!(
            "PLUGIN     STATUS              VERSION  SOURCE\nvibe@vibe  installed, enabled  {VERSION}  /x\n"
        ),
        "droid" => format!("Installed plugins:\nActive:\n  vibe@{VERSION}  [user]  abc\n"),
        _ => format!("Marketplace Plugins:\n\n  vibe@vibe ({VERSION}) (user)\n"),
    };
    if !extras {
        return vibe;
    }
    let mut text = vibe;
    for id in extras_listing(id) {
        text.push_str(&format!("  {id}\n"));
    }
    text
}

fn listing_scoped(id: &str, scope: &str) -> String {
    listing_text(id, scope, true)
}

/// The same listing with the marketplace plugins gone: the plugin a user removed by hand.
fn listing_bare(id: &str) -> String {
    listing_text(id, "user", false)
}

/// Only the marketplace plugins: vibe's own plugin is not listed.
fn listing_extras_only(id: &str) -> String {
    extras_listing(id)
        .iter()
        .map(|id| format!("  {id}\n"))
        .collect()
}

/// Puts `vibe` on the fixture's `PATH`, resolving to the recorded hook binary.
fn path_vibe(home: &Home, bin: &Path) {
    let link = home.bin_dir().join("vibe");
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(bin, link).unwrap();
}

struct Fx {
    home: Home,
    kit: PathBuf,
    /// The copy of vibe the install recorded; not inside the build directory, so the
    /// multicall links exist beside it.
    bin: PathBuf,
}

/// A home with all six hosts installed by a copy of vibe, fake CLIs that list the plugin, and
/// the Hermes hooks approved: the clean tree.
fn fixture(name: &str) -> Fx {
    let home = Home::with_store(name);
    for id in ["claude", "codex", "droid", "omp", "hermes"] {
        fake_listing(&home, id);
    }
    let kit = toolkit(&home);
    let bin = home.path("pkg/vibe");
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &bin);
    let fx = Fx { home, kit, bin };
    let out = fx.install(&[
        "--claude",
        "--codex",
        "--droid",
        "--opencode",
        "--hermes",
        "--omp",
    ]);
    assert_ok(&out);
    path_vibe(&fx.home, &fx.bin);
    for id in ["claude", "codex", "droid", "omp"] {
        fx.home.write(&format!("{id}-list.txt"), &listing(id));
    }
    fx.approve_hermes();
    fx
}

impl Fx {
    fn install(&self, extra: &[&str]) -> Out {
        let mut args = vec!["install", "--toolkit", self.kit.to_str().unwrap()];
        args.extend_from_slice(extra);
        run_copy(&self.home, &self.bin, &args)
    }

    fn approve_hermes(&self) {
        let cmds = vibe::adapters::hermes::hook_commands(&self.bin).unwrap();
        let items: Vec<String> = cmds
            .iter()
            .map(|c| {
                format!(
                    "{{\"event\":\"{}\",\"command\":{}}}",
                    c.event,
                    json::to_pretty(&Value::str(&c.command))
                )
            })
            .collect();
        self.home.write(
            ".hermes/shell-hooks-allowlist.json",
            &format!("{{\"approvals\":[{}]}}", items.join(",")),
        );
    }

    fn doctor(&self, args: &[&str]) -> Out {
        let mut all = vec!["doctor", "--json"];
        all.extend_from_slice(args);
        // A short limit keeps the fixtures that hang a host program fast.
        self.home.vibe(&all, &[("VIBE_DOCTOR_TIMEOUT_MS", "400")])
    }
}

type Finding = (String, String, Option<String>);

/// The findings of a `--json` run: name, severity, host.
fn findings(out: &Out) -> Vec<Finding> {
    let doc = json::parse(&out.text())
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}\n{}", out.text(), out.stderr));
    doc.path(&["findings"])
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|f| {
            let get = |k: &str| f.path(&[k]).and_then(Value::as_str).map(str::to_string);
            (get("name").unwrap(), get("severity").unwrap(), get("host"))
        })
        .collect()
}

/// The messages of the findings called `names`, joined.
fn findings_text(out: &Out, names: &[&str]) -> String {
    let doc = json::parse(&out.text()).unwrap();
    doc.path(&["findings"])
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter(|f| {
            f.path(&["name"])
                .and_then(Value::as_str)
                .is_some_and(|n| names.contains(&n))
        })
        .filter_map(|f| f.path(&["message"]).and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

fn names(out: &Out) -> BTreeSet<String> {
    findings(out).into_iter().map(|f| f.0).collect()
}

fn failures(out: &Out) -> BTreeSet<String> {
    findings(out)
        .into_iter()
        .filter(|f| f.1 == "failure")
        .map(|f| f.0)
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// What a clean six-host install reports: capability notes and warnings only.
fn clean_names() -> BTreeSet<String> {
    set(&[
        "apply-patch-guard-gap",
        "codex-hook-trust-required",
        "droid-matchers-unverified",
        "hermes-stop-after-edits-only",
        "hook-cwd-may-differ",
        "omp-duplicate-skills",
        "opencode-no-stop-continue",
        "plugin-installed",
        "plugin-scope",
        "plugin-unsupported",
    ])
}

fn edit_state(fx: &Fx, f: impl FnOnce(&mut Value)) {
    let path = state_path(&fx.home);
    let mut doc = json::parse(&fs::read_to_string(&path).unwrap()).unwrap();
    f(&mut doc);
    fs::write(path, json::to_pretty(&doc)).unwrap();
}

fn at<'a>(v: &'a mut Value, keys: &[&str]) -> &'a mut json::Object {
    let mut cur = v;
    for k in keys {
        cur = cur.as_object_mut().unwrap().get_mut(k).unwrap();
    }
    cur.as_object_mut().unwrap()
}

/// Replaces the vibe binary with a script that prints `version`.
fn fake_version(fx: &Fx, version: &str) {
    fs::remove_file(&fx.bin).unwrap();
    common::write_exec(&fx.bin, &format!("#!/bin/sh\necho 'vibe {version}'\n"));
}

fn version_parts() -> (u32, u32, u32) {
    let mut p = VERSION.split('.').map(|n| n.parse::<u32>().unwrap());
    (p.next().unwrap(), p.next().unwrap(), p.next().unwrap())
}

// --- broken wiring: each fixture has its own name ----------------------------------------

type Mutate = fn(&Fx);

fn broken_fixtures() -> Vec<(&'static str, Mutate, &'static [&'static str])> {
    vec![
        (
            "plugin not listed by the host CLI",
            |fx| {
                fx.home
                    .write("claude-list.txt", &listing_extras_only("claude"));
            },
            &["plugin-not-listed"],
        ),
        (
            "plugin disabled",
            |fx| {
                fx.home.write(
                    "codex-list.txt",
                    &format!(
                        "PLUGIN     STATUS\nvibe@vibe  installed, disabled\n  {}\n",
                        extras_listing("codex").join("\n  ")
                    ),
                );
            },
            &["plugin-disabled"],
        ),
        (
            "plugin recorded half-installed",
            |fx| {
                edit_state(fx, |d| {
                    at(d, &["owned", "plugin_actions", "omp"])
                        .insert("installed", Value::Bool(false));
                });
            },
            &["plugin-install-incomplete"],
        ),
        (
            "marketplace directory deleted",
            |fx| {
                fs::remove_dir_all(
                    fx.home
                        .path(&format!(".local/share/vibe/plugins/{VERSION}")),
                )
                .unwrap();
            },
            &["marketplace-dir-missing"],
        ),
        (
            "hooks file names another binary",
            |fx| {
                let path = fx.home.path(&format!(
                    ".local/share/vibe/plugins/{VERSION}/claude/hooks/hooks.json"
                ));
                let text = fs::read_to_string(&path).unwrap();
                fs::write(path, text.replace(fx.bin.to_str().unwrap(), "/gone/vibe")).unwrap();
            },
            &["hooks-not-registered"],
        ),
        (
            "hook binary moved",
            |fx| {
                fs::rename(&fx.bin, fx.home.path("pkg/moved")).unwrap();
            },
            &[
                "hook-binary-missing",
                "multicall-links-missing",
                "vibe-not-on-path",
            ],
        ),
        (
            "hook binary of another minor",
            |fx| {
                let (major, minor, _) = version_parts();
                fake_version(fx, &format!("{major}.{}.0", minor + 1));
            },
            &["hook-binary-version-mismatch"],
        ),
        (
            "store block edited by hand",
            |fx| {
                let path = fx.home.path(".claude/CLAUDE.md");
                let text = fs::read_to_string(&path).unwrap();
                fs::write(path, text.replace("Global rules", "Other rules")).unwrap();
            },
            &["store-not-projected"],
        ),
        (
            "multicall link deleted",
            |fx| {
                fs::remove_file(fx.home.path("pkg/vibe-spec")).unwrap();
            },
            &["multicall-links-missing"],
        ),
        (
            "hermes hooks not approved",
            |fx| {
                fs::remove_file(fx.home.path(".hermes/shell-hooks-allowlist.json")).unwrap();
            },
            &["hermes-hooks-not-approved"],
        ),
        (
            "hermes hooks removed from config.yaml",
            |fx| {
                fx.home.write(".hermes/config.yaml", "model: x\n");
            },
            &["hooks-not-registered"],
        ),
        (
            "hermes config with duplicate keys",
            |fx| {
                let path = fx.home.path(".hermes/config.yaml");
                let mut text = fs::read_to_string(&path).unwrap();
                text.push_str("hooks:\n  pre_tool_call: []\n");
                fs::write(path, text).unwrap();
            },
            &["hermes-duplicate-hook-keys"],
        ),
        (
            "hermes store instructions too long",
            |fx| {
                fx.home
                    .write(".config/vibe/AGENTS.md", &"word ".repeat(2100));
            },
            &["hermes-context-spill"],
        ),
        (
            "marketplace plugin removed by hand",
            |fx| {
                fx.home.write("claude-list.txt", &listing_bare("claude"));
            },
            &["plugin-missing", "tool-missing"],
        ),
        (
            "opencode plugin file replaced by the user's",
            |fx| {
                fx.home.write(
                    ".config/opencode/plugins/vibe.ts",
                    "export default {id:'mine'}\n",
                );
            },
            &["hooks-not-registered", "opencode-user-owned-plugin"],
        ),
    ]
}

/// Replaces the vibe binary with a script.
fn script_bin(fx: &Fx, body: &str) {
    fs::remove_file(&fx.bin).unwrap();
    common::write_exec(&fx.bin, &format!("#!/bin/sh\n{body}\n"));
}

/// A fixture, what it must add to the clean baseline, and a fragment its message must carry.
type Strict = (&'static str, Mutate, &'static [&'static str], &'static str);

/// The hook binary, the host listing and the inputs doctor reads, each broken its own way.
fn strict_fixtures() -> Vec<Strict> {
    vec![
        (
            "hook binary not executable",
            |fx| {
                use std::os::unix::fs::PermissionsExt;
                // Own copy: a mode change through the shared link would unexec the build.
                common::own_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &fx.bin);
                fs::set_permissions(&fx.bin, fs::Permissions::from_mode(0o644)).unwrap();
            },
            &["hook-binary-unrunnable", "vibe-not-on-path"],
            "--version",
        ),
        (
            "hook binary prints no version",
            |fx| script_bin(fx, "echo hello world"),
            &["hook-binary-unrunnable"],
            "printed no version",
        ),
        (
            "hook binary hangs",
            |fx| script_bin(fx, "exec sleep 30"),
            &["hook-binary-unrunnable"],
            "no answer",
        ),
        (
            "hook binary exits non-zero",
            |fx| script_bin(fx, "echo boom >&2; exit 3"),
            &["hook-binary-unrunnable"],
            "exit status: 3",
        ),
        (
            "hook binary fails without a word",
            |fx| script_bin(fx, "exit 4"),
            &["hook-binary-unrunnable"],
            "exit status: 4",
        ),
        (
            "plugin list fails",
            |fx| {
                fx.home.write_exec(
                    "bin/claude",
                    "#!/bin/sh\necho 'claude exploded' >&2\nexit 1\n",
                );
            },
            &["plugin-list-failed"],
            "exploded",
        ),
        (
            "plugin list hangs",
            |fx| {
                fx.home
                    .write_exec("bin/claude", "#!/bin/sh\nexec sleep 30\n");
            },
            &["plugin-list-failed"],
            "no answer",
        ),
        (
            "store.json invalid",
            |fx| fx.home.write(".config/vibe/store.json", "{ nope"),
            &["store-invalid"],
            "",
        ),
        (
            "state.json invalid",
            |fx| fx.home.write(".local/state/vibe/state.json", "{ nope"),
            &["state-invalid"],
            "",
        ),
        (
            "host CLI gone",
            |fx| fs::remove_file(fx.home.path("bin/codex")).unwrap(),
            &["host-cli-missing"],
            "codex",
        ),
        (
            "host lists another scope",
            |fx| {
                fx.home
                    .write("claude-list.txt", &listing_scoped("claude", "project"));
            },
            &["plugin-scope-mismatch"],
            "project",
        ),
    ]
}

#[test]
fn doctor_names_each_broken_wiring_fixture() {
    let base = {
        let fx = fixture("doctor-base");
        let out = fx.doctor(&[]);
        assert_ok(&out);
        names(&out)
    };
    assert_eq!(base, clean_names());
    let mut seen = BTreeSet::new();
    let all = broken_fixtures()
        .into_iter()
        .map(|(l, m, e)| (l, m, e, ""))
        .chain(strict_fixtures());
    for (label, mutate, expect, fragment) in all {
        let fx = fixture("doctor-broken");
        mutate(&fx);
        let out = fx.doctor(&[]);
        let got = names(&out);
        let added: BTreeSet<String> = got.difference(&base).cloned().collect();
        assert_eq!(added, set(expect), "{label}: {got:?}\n{}", out.text());
        // Every fixture except the warning-only ones fails the run.
        let fails = failures(&out);
        let said = findings_text(&out, expect);
        assert!(
            said.contains(fragment),
            "{label}: {fragment:?} not in {said:?}"
        );
        let warn_only = expect.iter().all(|n| {
            matches!(
                *n,
                "host-cli-missing"
                    | "plugin-missing"
                    | "hermes-hooks-not-approved"
                    | "hermes-duplicate-hook-keys"
                    | "hermes-context-spill"
                    | "opencode-user-owned-plugin"
            )
        });
        if warn_only {
            assert_eq!(out.code, 0, "{label}: {}", out.text());
        } else {
            assert_eq!(out.code, 1, "{label}: {}", out.text());
            assert!(!fails.is_empty(), "{label}: {}", out.text());
        }
        seen.extend(added);
    }
    // Every named broken-wiring finding has a fixture, and no fixture adds anything else.
    assert_eq!(
        seen,
        set(&[
            "hermes-context-spill",
            "hermes-duplicate-hook-keys",
            "hermes-hooks-not-approved",
            "hook-binary-missing",
            "hook-binary-unrunnable",
            "hook-binary-version-mismatch",
            "hooks-not-registered",
            "host-cli-missing",
            "marketplace-dir-missing",
            "multicall-links-missing",
            "opencode-user-owned-plugin",
            "plugin-disabled",
            "plugin-install-incomplete",
            "plugin-list-failed",
            "plugin-missing",
            "plugin-not-listed",
            "plugin-scope-mismatch",
            "state-invalid",
            "store-invalid",
            "store-not-projected",
            "tool-missing",
            "vibe-not-on-path",
        ])
    );
}

#[test]
fn doctor_reports_no_store_not_projected_after_the_inline_swap() {
    let fx = fixture("doctor-inline-swap");
    let path = fx.home.path(".claude/CLAUDE.md");
    let old = format!("@{}\n", fx.home.path(".config/vibe/AGENTS.md").display());
    let seeded =
        vibe_core::markers::upsert("", vibe_core::markers::Style::Html, "store", &old).unwrap();
    fs::write(&path, seeded).unwrap();
    assert!(failures(&fx.doctor(&[])).contains("store-not-projected"));
    assert_ok(&fx.install(&["--claude"]));
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.lines().all(|l| !l.starts_with('@')), "{text}");
    let out = fx.doctor(&[]);
    assert!(
        !names(&out).contains("store-not-projected"),
        "{}",
        out.text()
    );
}

#[test]
fn doctor_clean_tree_exits_0() {
    let fx = fixture("doctor-clean");
    let before = snapshot(&fx.home);
    let calls_before: Vec<_> = HOSTS
        .iter()
        .map(|id| fx.home.host_calls(id).len())
        .collect();
    let out = fx.doctor(&[]);
    assert_ok(&out);
    assert!(failures(&out).is_empty(), "{}", out.text());
    assert_eq!(names(&out), clean_names());
    // The text form agrees and never prints a problem line.
    let text = fx.home.vibe(&["doctor"], &[]);
    assert_ok(&text);
    assert!(!text.text().contains("problem"), "{}", text.text());
    assert!(
        text.text().lines().any(|l| l == "store ok"),
        "{}",
        text.text()
    );
    // Doctor reads; it changes nothing (no lock, no state write) and the only host calls it
    // makes are `plugin list`.
    assert_eq!(snapshot(&fx.home), before);
    for (id, n) in HOSTS.iter().zip(calls_before) {
        let calls = fx.home.host_calls(id);
        let expected = if ["claude", "codex", "droid", "omp"].contains(id) {
            2
        } else {
            0
        };
        assert_eq!(
            calls[n..].len(),
            expected,
            "{id}: two doctor runs should each observe once"
        );
        for call in &calls[n..] {
            assert_eq!(&call[..], ["plugin", "list"], "{id}: doctor ran {call:?}");
        }
    }
}

#[test]
fn doctor_minor_mismatch_is_finding_patch_is_note() {
    let (major, minor, patch) = version_parts();
    let fx = fixture("doctor-minor");
    fake_version(&fx, &format!("{major}.{}.0", minor + 1));
    let out = fx.doctor(&[]);
    assert_eq!(out.code, 1, "{}", out.text());
    let f = findings(&out);
    assert!(
        f.iter()
            .any(|f| f.0 == "hook-binary-version-mismatch" && f.1 == "failure"),
        "{f:?}"
    );
    assert!(!names(&out).contains("hook-binary-patch-differs"));

    let fx = fixture("doctor-patch");
    fake_version(&fx, &format!("{major}.{minor}.{}", patch + 1));
    let out = fx.doctor(&[]);
    assert_ok(&out);
    let f = findings(&out);
    assert!(
        f.iter()
            .any(|f| f.0 == "hook-binary-patch-differs" && f.1 == "note"),
        "{f:?}"
    );
    assert!(!names(&out).contains("hook-binary-version-mismatch"));
}

#[test]
fn doctor_without_records_says_nothing_is_installed() {
    let home = Home::with_store("doctor-nothing");
    let out = home.vibe(&["doctor", "--json"], &[]);
    // A clean machine before `vibe install` is not a failure (the release check runs
    // `vibe doctor` right after a dry run), but it says what it did not examine.
    assert_ok(&out);
    assert_eq!(names(&out), set(&["nothing-installed"]), "{}", out.text());
    // A host the user names has to be installed.
    let out = home.vibe(&["doctor", "--json", "--codex"], &[]);
    assert_eq!(out.code, 1, "{}", out.text());
    assert!(
        failures(&out).contains("plugin-not-installed"),
        "{}",
        out.text()
    );
}

#[test]
fn a_named_host_without_a_plugin_fails() {
    let fx = fixture("doctor-named");
    edit_state(&fx, |d| {
        at(d, &["owned", "plugin_actions"]).remove("claude");
    });
    // Not named: the host is merely not installed.
    let out = fx.doctor(&[]);
    assert!(
        findings(&out)
            .iter()
            .any(|f| f.0 == "plugin-not-installed" && f.1 == "note"),
        "{}",
        out.text()
    );
    // Named: the user expects it.
    let out = fx.doctor(&["--claude"]);
    assert_eq!(out.code, 1, "{}", out.text());
    assert!(failures(&out).contains("plugin-not-installed"));
}

#[test]
fn host_flags_select_the_hosts_doctor_examines() {
    let fx = fixture("doctor-select");
    let out = fx.doctor(&["--codex"]);
    assert_ok(&out);
    let f = findings(&out);
    assert!(
        f.iter()
            .all(|f| f.2.as_deref() == Some("codex") || f.2.is_none()),
        "{f:?}"
    );
    assert!(names(&out).contains("codex-hook-trust-required"));
    assert!(!names(&out).contains("opencode-no-stop-continue"));
    // An unreadable listing of the selected host fails only that selection.
    fx.home.write("codex-list.txt", "");
    assert_eq!(fx.doctor(&["--codex"]).code, 1);
    assert_eq!(fx.doctor(&["--omp"]).code, 0);
}

#[test]
fn doctor_json_shape() {
    let fx = fixture("doctor-json");
    let out = fx.doctor(&[]);
    let doc = json::parse(&out.text()).unwrap();
    assert_eq!(
        doc.path(&["v"]).and_then(|v| match v {
            Value::Number(n) => Some(n.as_str().to_string()),
            _ => None,
        }),
        Some("1".to_string())
    );
    assert_eq!(doc.path(&["ok"]), Some(&Value::Bool(true)));
    let list = doc.path(&["findings"]).and_then(Value::as_array).unwrap();
    assert!(!list.is_empty());
    for f in list {
        let sev = f.path(&["severity"]).and_then(Value::as_str).unwrap();
        assert!(["failure", "warning", "note"].contains(&sev), "{sev}");
        let name = f.path(&["name"]).and_then(Value::as_str).unwrap();
        assert!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
            "{name}"
        );
        assert!(f.path(&["message"]).and_then(Value::as_str).is_some());
        assert!(f.path(&["host"]).is_some());
    }
    // Stable names and severities.
    let sev = |name: &str| {
        findings(&out)
            .into_iter()
            .find(|f| f.0 == name)
            .map(|f| f.1)
            .unwrap()
    };
    assert_eq!(sev("opencode-no-stop-continue"), "note");
    assert_eq!(sev("hermes-stop-after-edits-only"), "note");
    assert_eq!(sev("codex-hook-trust-required"), "warning");
    // stdout is the JSON document alone.
    assert!(out.text().trim_start().starts_with('{'));
    // A failure flips `ok`.
    fx.home.write("claude-list.txt", "");
    let out = fx.doctor(&[]);
    let doc = json::parse(&out.text()).unwrap();
    assert_eq!(doc.path(&["ok"]), Some(&Value::Bool(false)));
}

// --- local scope and the user's own files ------------------------------------------------

fn local_fixture(name: &str) -> (Fx, PathBuf) {
    let home = Home::with_store(name);
    for id in ["claude", "codex", "droid", "omp", "hermes"] {
        fake_listing(&home, id);
    }
    let kit = toolkit(&home);
    let bin = home.path("pkg/vibe");
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &bin);
    let fx = Fx { home, kit, bin };
    let repo = fx.home.path("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let out = fx.install(&[
        "--claude",
        "--codex",
        "--opencode",
        "--hermes",
        "--local",
        repo.to_str().unwrap(),
    ]);
    assert_ok(&out);
    path_vibe(&fx.home, &fx.bin);
    fx.home
        .write("claude-list.txt", &listing_scoped("claude", "project"));
    fx.home.write("codex-list.txt", &listing("codex"));
    fx.approve_hermes();
    (fx, repo)
}

#[test]
fn local_doctor_names_the_scope_fallbacks() {
    let (fx, repo) = local_fixture("doctor-local");
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert_ok(&out);
    let n = names(&out);
    assert!(n.contains("codex-no-project-scope"), "{n:?}");
    assert!(n.contains("hermes-local-falls-back-to-global"), "{n:?}");
    assert!(failures(&out).is_empty(), "{}", out.text());
    // The repository's own plugin file is what OpenCode reads there.
    fs::remove_file(repo.join(".opencode/plugins/vibe.ts")).unwrap();
    let out = fx.doctor(&["--local", repo.to_str().unwrap(), "--opencode"]);
    assert_eq!(out.code, 1, "{}", out.text());
    assert!(
        failures(&out).contains("plugin-not-installed"),
        "{}",
        out.text()
    );
}

#[test]
fn doctor_reports_spec_less_as_supported() {
    let (fx, repo) = local_fixture("doctor-spec-less");
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    let spec: Vec<Finding> = findings(&out)
        .into_iter()
        .filter(|f| f.0 == "spec-less")
        .collect();
    assert_eq!(spec.len(), 1, "{:?}", findings(&out));
    assert_eq!(spec[0].1, "note");
    assert_eq!(spec[0].2, None);
    let message = findings_text(&out, &["spec-less"]);
    assert!(
        message.contains("setup")
            && message.contains("quick")
            && message.contains("vibe spec init"),
        "{message}"
    );
    // The text form is one line, and it does not fail the run.
    let out = fx.home.vibe(
        &["doctor", "--local", repo.to_str().unwrap()],
        &[("VIBE_DOCTOR_TIMEOUT_MS", "400")],
    );
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("note no spec root") && l.ends_with("[spec-less]")),
        "{}",
        out.text()
    );
    // A spec root ends the mode.
    fs::create_dir_all(repo.join("docs/spec")).unwrap();
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert!(!names(&out).contains("spec-less"), "{}", out.text());
}

#[test]
fn doctor_reports_a_broken_spec_config_as_a_failure() {
    let (fx, repo) = local_fixture("doctor-spec-broken");
    fs::write(repo.join(".vibe/spec.json"), "{ nope\n").unwrap();
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        failures(&out).contains("spec-root"),
        "a malformed config must fail the run: {}",
        out.text()
    );
    assert!(
        !names(&out).contains("spec-less"),
        "a broken config is not a healthy spec-less repo: {}",
        out.text()
    );
    assert!(
        findings_text(&out, &["spec-root"]).contains("not JSON"),
        "{}",
        out.text()
    );
}

#[test]
fn doctor_reports_a_config_root_that_names_nothing_as_a_failure() {
    let (fx, repo) = local_fixture("doctor-spec-missing-root");
    fs::write(repo.join(".vibe/spec.json"), "{\"root\": \"absent\"}\n").unwrap();
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        failures(&out).contains("spec-root"),
        "a config naming a missing root must fail the run: {}",
        out.text()
    );
    assert!(!names(&out).contains("spec-less"), "{}", out.text());
}

#[test]
fn a_stale_claude_marketplace_declaration_is_named() {
    let (fx, repo) = local_fixture("doctor-stale-decl");
    let gone = fx.home.path("plugins-gone");
    fx.home.write(
        "repo/.claude/settings.json",
        &format!(
            "{{\"extraKnownMarketplaces\":{{\"vibe\":{{\"source\":{{\"source\":\"directory\",\"path\":\"{}\"}}}}}}}}\n",
            gone.display()
        ),
    );
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert!(
        names(&out).contains("claude-stale-marketplace-declaration"),
        "{}",
        out.text()
    );
    // A declaration that points at a directory that exists is fine.
    fs::create_dir_all(&gone).unwrap();
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert!(!names(&out).contains("claude-stale-marketplace-declaration"));
}

#[test]
fn a_user_owned_opencode_plugin_is_named_and_never_counted_as_installed() {
    let home = Home::with_store("doctor-opencode-owned");
    let kit = toolkit(&home);
    home.write(
        ".config/opencode/plugins/vibe.ts",
        "export default { id: \"vibe-flow\" }\n",
    );
    let out = home.vibe(
        &["install", "--toolkit", kit.to_str().unwrap(), "--opencode"],
        &[],
    );
    // The installer refuses to overwrite a file that is not its own.
    assert!(out.text().contains("vibe.ts"), "{}", out.text());
    let out = home.vibe(&["doctor", "--json", "--opencode"], &[]);
    assert!(
        names(&out).contains("opencode-user-owned-plugin"),
        "{}",
        out.text()
    );
    assert_eq!(out.code, 1, "{}", out.text());
    assert!(failures(&out).contains("plugin-not-installed"));
}

#[test]
fn doctor_text_lines_carry_the_finding_name() {
    let fx = fixture("doctor-text");
    fx.home.write("claude-list.txt", "");
    let out = fx.home.vibe(&["doctor"], &[]);
    assert_eq!(out.code, 1, "{}", out.text());
    let line = out
        .text()
        .lines()
        .find(|l| l.contains("plugin-not-listed"))
        .map(str::to_string)
        .unwrap_or_default();
    assert!(line.starts_with("problem claude: "), "{}", out.text());
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("note ") && l.contains("opencode-no-stop-continue")),
        "{}",
        out.text()
    );
}

#[test]
fn the_unrecorded_multicall_links_beside_an_installed_binary_are_checked() {
    // A binary outside a build directory gets the links at install; one without them is
    // reported even when the state never recorded them.
    let fx = fixture("doctor-links-unrecorded");
    edit_state(&fx, |d| {
        at(d, &["owned"]).insert("links", Value::Array(Vec::new()));
    });
    fs::remove_file(fx.home.path("pkg/vibe-flow")).unwrap();
    let out = fx.doctor(&[]);
    assert!(
        names(&out).contains("multicall-links-missing"),
        "{}",
        out.text()
    );
}

// --- fix round 1 ----------------------------------------------------------------------

#[test]
fn a_droid_row_under_inactive_is_a_disabled_plugin() {
    // Verified against droid 0.228.0: a plugin whose `enabledPlugins` entry is false is listed
    // under an `Inactive:` heading with the words `not enabled` (never `disabled`).
    let fx = fixture("doctor-droid-inactive");
    fx.home.write(
        "droid-list.txt",
        &format!("Installed plugins:\nInactive:\n  vibe@{VERSION}  [user]  abc  not enabled\n"),
    );
    let out = fx.doctor(&["--droid"]);
    assert!(failures(&out).contains("plugin-disabled"), "{}", out.text());
}

#[test]
fn another_plugins_disabled_row_does_not_fail_vibe() {
    let fx = fixture("doctor-other-rows");
    // Codex: a table, one row per plugin, no blank lines.
    fx.home.write(
        "codex-list.txt",
        &format!(
            "PLUGIN     STATUS              VERSION  SOURCE\nvibe@vibe  installed, enabled  {VERSION}  /x\nother@m    installed, disabled 1.0  /y\nsuperpowers@claude-plugins-official\n"
        ),
    );
    // Droid: rows under a heading.
    fx.home.write(
        "droid-list.txt",
        &format!("Installed plugins:\nActive:\n  vibe@{VERSION}  [user]  abc\n  other@m  [user]  def (disabled)\n  superpowers@claude-plugins-official\n"),
    );
    // Claude: one block per plugin; the next block is the disabled one.
    fx.home.write(
        "claude-list.txt",
        &format!(
            "{}\n  \u{276f} other@m\n    Version: 1\n    Scope: user\n    Status: \u{2718} disabled\n",
            listing("claude")
        ),
    );
    let out = fx.doctor(&[]);
    assert_ok(&out);
    assert!(!names(&out).contains("plugin-disabled"), "{}", out.text());
    // Vibe's own block says disabled: that is a failure.
    fx.home.write(
        "claude-list.txt",
        &format!(
            "Installed plugins:\n\n  \u{276f} vibe@vibe\n    Version: {VERSION}\n    Scope: user\n    Status: \u{2718} disabled\n"
        ),
    );
    let out = fx.doctor(&["--claude"]);
    assert!(failures(&out).contains("plugin-disabled"), "{}", out.text());
}

#[test]
fn the_recorded_scope_is_said_where_the_listing_hides_it() {
    let fx = fixture("doctor-scope-note");
    let out = fx.doctor(&[]);
    let hosts: BTreeSet<String> = findings(&out)
        .into_iter()
        .filter(|f| f.0 == "plugin-scope")
        .map(|f| {
            assert_eq!(f.1, "note");
            f.2.unwrap()
        })
        .collect();
    // Claude, Droid and OMP print the scope and it matches; the others do not show it.
    assert_eq!(hosts, set(&["codex", "opencode", "hermes"]));
    assert!(findings_text(&out, &["plugin-scope"]).contains("user"));
    // Droid and OMP print the scope too: a listing that disagrees is a finding.
    fx.home.write(
        "droid-list.txt",
        &format!("Active:\n  vibe@{VERSION}  [project]  abc\n"),
    );
    fx.home.write(
        "omp-list.txt",
        &format!("  vibe@vibe ({VERSION}) (project)\n"),
    );
    let out = fx.doctor(&[]);
    let hosts: BTreeSet<String> = findings(&out)
        .into_iter()
        .filter(|f| f.0 == "plugin-scope-mismatch")
        .filter_map(|f| f.2)
        .collect();
    assert_eq!(hosts, set(&["droid", "omp"]), "{}", out.text());
}

#[test]
fn a_user_scope_listing_for_a_project_record_is_a_mismatch() {
    let (fx, repo) = local_fixture("doctor-scope-local");
    fx.home.write("claude-list.txt", &listing("claude"));
    let out = fx.doctor(&["--local", repo.to_str().unwrap()]);
    assert_eq!(out.code, 1, "{}", out.text());
    assert!(
        failures(&out).contains("plugin-scope-mismatch"),
        "{}",
        out.text()
    );
}

#[test]
fn programs_that_print_a_lot_still_answer() {
    let fx = fixture("doctor-big-output");
    // >300 KB on stdout would fill the pipe if nobody drained it until the child exited.
    script_bin(
        &fx,
        &format!("echo 'vibe {VERSION}'\nhead -c 400000 /dev/zero | tr '\\0' x\necho"),
    );
    fx.home.write(
        "claude-list.txt",
        &format!("{}{}", listing("claude"), "padding\n".repeat(50_000)),
    );
    let out = fx.doctor(&[]);
    assert_ok(&out);
    assert_eq!(names(&out), clean_names(), "{}", out.text());
}

#[test]
fn tooling_skill_reliability_6_reports_actual_duplicate_origins() {
    let fx = fixture("doctor-omp-dups");
    assert!(names(&fx.doctor(&[])).contains("omp-duplicate-skills"));
    let plugin = fx.home.path(&format!(
        ".local/share/vibe/plugins/{VERSION}/omp/skills/vibe"
    ));
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("SKILL.md"), "---\nname: vibe\n---\n").unwrap();
    // Ownership records are not proof of what OMP can actually see.
    edit_state(&fx, |d| {
        at(d, &["owned"]).insert("links", Value::Array(Vec::new()));
    });
    let out = fx.doctor(&["--omp"]);
    assert!(
        names(&out).contains("omp-duplicate-skills"),
        "{}",
        out.text()
    );
    assert!(out.text().contains("omp/skills/vibe/SKILL.md"));
    assert!(out.text().contains(".agents/skills/vibe/SKILL.md"));
}

#[test]
fn the_user_owned_opencode_plugin_is_described_by_its_own_id() {
    let home = Home::with_store("doctor-opencode-id");
    home.write(
        ".config/opencode/plugins/vibe.ts",
        "export default { id: \"other-id\", setup() {} }\n",
    );
    let out = home.vibe(&["doctor", "--json", "--opencode"], &[]);
    let said = findings_text(&out, &["opencode-user-owned-plugin"]);
    assert!(
        said.contains("other-id") && !said.contains("vibe-flow"),
        "{said}"
    );
    home.write(".config/opencode/plugins/vibe.ts", "export default {}\n");
    let out = home.vibe(&["doctor", "--json", "--opencode"], &[]);
    let said = findings_text(&out, &["opencode-user-owned-plugin"]);
    assert!(
        !said.is_empty() && !said.contains("vibe-flow") && !said.contains("id `"),
        "{said}"
    );
}

#[test]
fn codex_trust_is_a_warning_and_exits_0() {
    let fx = fixture("doctor-codex-trust");
    let out = fx.doctor(&["--codex"]);
    assert_ok(&out);
    assert!(
        findings(&out)
            .iter()
            .any(|f| f.0 == "codex-hook-trust-required" && f.1 == "warning"),
        "{}",
        out.text()
    );
}

/// `vibe doctor` misrouted-context check (#105): `CLAUDE_PROJECT_DIR` / `VIBE_ROOT` pointing at a
/// different git worktree than the one the command runs in; and the workspace-lock report of
/// `vibe task` (#44).
mod context {
    use std::fs;
    use std::path::{Path, PathBuf};

    use crate::common::git::{git, init_repo};
    use crate::common::ws::Fx;
    use crate::common::{Out, output};

    /// A main checkout `<base>/main/app` and a linked worktree `<base>/wt`.
    fn two_worktrees(fx: &Fx) -> (PathBuf, PathBuf) {
        let main = fx.base.join("main").join("app");
        init_repo(&main);
        let linked = fx.base.join("wt");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "other",
                linked.to_str().unwrap(),
            ],
        );
        (main, fs::canonicalize(linked).unwrap())
    }

    fn doctor(fx: &Fx, cwd: &Path, env: &[(&str, &Path)]) -> Out {
        let mut cmd = fx.command(cwd);
        cmd.args(["doctor"]);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let o = output(&mut cmd).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    fn misrouted(text: &str) -> Vec<&str> {
        text.lines()
            .filter(|l| l.contains("is a different worktree than"))
            .collect()
    }

    #[test]
    fn doctor_flags_claude_project_dir_in_other_worktree() {
        let fx = Fx::new("doctor-cpd");
        let (main, linked) = two_worktrees(&fx);
        let out = doctor(&fx, &main, &[("CLAUDE_PROJECT_DIR", &linked)]);
        assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
        let want = format!(
            "problem: CLAUDE_PROJECT_DIR={p} is a different worktree than {m} \u{2014} flow state will be read from {p}",
            p = linked.display(),
            m = fs::canonicalize(&main).unwrap().display(),
        );
        assert!(out.text().lines().any(|l| l == want), "{}", out.text());
    }

    #[test]
    fn doctor_flags_vibe_root() {
        let fx = Fx::new("doctor-vroot");
        let (main, linked) = two_worktrees(&fx);
        let out = doctor(&fx, &linked, &[("VIBE_ROOT", &main)]);
        assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
        let want = format!(
            "problem: VIBE_ROOT={p} is a different worktree than {m} \u{2014} flow state will be read from {p}",
            p = main.display(),
            m = linked.display(),
        );
        assert!(out.text().lines().any(|l| l == want), "{}", out.text());
    }

    #[test]
    fn doctor_silent_when_equal_or_unset() {
        let fx = Fx::new("doctor-quiet");
        let (main, linked) = two_worktrees(&fx);
        let sub = main.join("src");
        fs::create_dir_all(&sub).unwrap();
        let cases: Vec<(&Path, Vec<(&str, &Path)>)> = vec![
            (&main, vec![]),
            (&main, vec![("CLAUDE_PROJECT_DIR", &main)]),
            (&sub, vec![("CLAUDE_PROJECT_DIR", &main)]),
            (&main, vec![("CLAUDE_PROJECT_DIR", &sub)]),
            (&linked, vec![("VIBE_ROOT", &linked)]),
        ];
        for (cwd, env) in cases {
            let out = doctor(&fx, cwd, &env);
            assert_eq!(out.code, 0, "{env:?}\n{}\n{}", out.text(), out.stderr);
            assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
        }
    }

    #[test]
    fn doctor_silent_when_cwd_is_not_in_git_or_target_is_not_a_worktree() {
        let fx = Fx::new("doctor-nogit");
        let (main, linked) = two_worktrees(&fx);
        // cwd outside git: nothing to compare against.
        let out = doctor(&fx, &fx.plain_dir(), &[("CLAUDE_PROJECT_DIR", &linked)]);
        assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
        assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
        // target outside git (a task-workspace root is such a folder): not a different worktree.
        let out = doctor(&fx, &main, &[("CLAUDE_PROJECT_DIR", &fx.plain_dir())]);
        assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
        assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
    }

    fn lock_lines(text: &str) -> Vec<&str> {
        text.lines()
            .filter(|l| l.starts_with("workspace lock "))
            .collect()
    }

    #[test]
    fn doctor_lists_workspace_lock_files_with_their_age() {
        let fx = Fx::new("doctor-ws-locks");
        let store = fx.store();
        fs::create_dir_all(&store).unwrap();
        // A killed `task start` leaves its per-workspace lock; a killed registry writer, the registry's.
        fs::write(store.join("workspace-login-fix.lock"), "4242:1:0").unwrap();
        fs::write(store.join("workspaces.lock"), "4243:1:0").unwrap();
        let old = store.join("workspace-old-one.lock");
        fs::write(&old, "4244:1:0").unwrap();
        let hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(hours_ago)
            .unwrap();
        // Not a workspace lock: left out.
        fs::write(store.join("unrelated.lock"), "1:1:1").unwrap();

        let out = doctor(&fx, &fx.plain_dir(), &[]);
        assert_eq!(
            out.code,
            0,
            "a lock file is a report, not a problem: {}",
            out.text()
        );
        let text = out.text();
        let lines = lock_lines(&text);
        assert_eq!(lines.len(), 3, "{text}");
        let find = |name: &str| {
            lines
                .iter()
                .find(|l| l.contains(&store.join(name).display().to_string()))
                .copied()
                .unwrap_or_else(|| panic!("{name} is named: {text}"))
        };
        let fresh = find("workspace-login-fix.lock");
        assert!(
            fresh.contains("held by 4242") && fresh.contains("age "),
            "{fresh}"
        );
        assert!(find("workspaces.lock").contains("held by 4243"), "{text}");
        let stale = find("workspace-old-one.lock");
        assert!(
            stale.contains("old")
                && stale.contains("age 3h")
                && stale.contains("owner liveness unverified")
                && stale.contains("verify the holder stopped"),
            "{stale}"
        );
        assert!(!text.contains("unrelated.lock"), "{text}");
    }

    #[test]
    fn doctor_prints_no_workspace_lock_line_when_there_are_none() {
        let fx = Fx::new("doctor-ws-no-locks");
        let out = doctor(&fx, &fx.plain_dir(), &[]);
        assert_eq!(out.code, 0, "{}", out.text());
        assert!(lock_lines(&out.text()).is_empty(), "{}", out.text());
    }
}

// --- cloud-install/10: cloud checks --------------------------------------------------------

const CLOUD: [(&str, &str); 1] = [("CLAUDE_CODE_REMOTE", "true")];

fn severity_of(out: &Out, name: &str) -> Option<String> {
    findings(out).into_iter().find(|f| f.0 == name).map(|f| f.1)
}

fn doctor_env(fx: &Fx, cwd: &Path, env: &[(&str, &str)]) -> Out {
    let mut e = vec![("VIBE_DOCTOR_TIMEOUT_MS", "400")];
    e.extend_from_slice(env);
    fx.home.vibe_in(cwd, &["doctor", "--json"], &e)
}

const CLOUD_NAMES: [&str; 5] = [
    "vibe-not-on-path",
    "hook-binary-mismatch",
    "claude-plugin-scope",
    "repo-marketplace-dead",
    "cloud-install-hint",
];

fn cloud_names(out: &Out) -> BTreeSet<String> {
    names(out)
        .into_iter()
        .filter(|n| CLOUD_NAMES.contains(&n.as_str()))
        .collect()
}

#[test]
fn doctor_cloud_checks_ok_and_warn() {
    let fx = fixture("doctor-cloud");
    let home = fx.home.dir.clone();
    // Clean, in and out of cloud: nothing.
    assert!(cloud_names(&doctor_env(&fx, &home, &[])).is_empty());
    assert!(cloud_names(&doctor_env(&fx, &home, &CLOUD)).is_empty());

    // vibe is not on PATH.
    fs::remove_file(fx.home.bin_dir().join("vibe")).unwrap();
    let out = doctor_env(&fx, &home, &[]);
    assert_eq!(
        severity_of(&out, "vibe-not-on-path").as_deref(),
        Some("warning")
    );
    assert_eq!(out.code, 0, "{}", out.text());
    // PATH has another vibe than the one the hooks run, or the hooks' binary is gone.
    let other = fx.home.bin_dir().join("vibe");
    common::write_exec(&other, "#!/bin/sh\necho 'vibe 0.0.0'\n");
    let out = doctor_env(&fx, &home, &[]);
    assert_eq!(
        severity_of(&out, "hook-binary-mismatch").as_deref(),
        Some("warning")
    );
    assert!(!names(&out).contains("vibe-not-on-path"));
    path_vibe(&fx.home, &fx.bin);
    assert!(cloud_names(&doctor_env(&fx, &home, &[])).is_empty());

    // A project-scope plugin: a warning only when cloud is suspected; the hint follows it.
    fx.home
        .write("claude-list.txt", &listing_scoped("claude", "project"));
    let out = doctor_env(&fx, &home, &[]);
    assert!(cloud_names(&out).is_empty(), "{:?}", cloud_names(&out));
    let out = doctor_env(&fx, &home, &CLOUD);
    assert_eq!(
        severity_of(&out, "claude-plugin-scope").as_deref(),
        Some("warning")
    );
    assert_eq!(
        severity_of(&out, "cloud-install-hint").as_deref(),
        Some("warning")
    );
    assert!(
        findings_text(&out, &["cloud-install-hint"]).contains("vibe install --claude-cloud"),
        "{}",
        out.text()
    );
    // The variable present but not `true`, or empty, is not cloud.
    for v in ["false", ""] {
        let out = doctor_env(&fx, &home, &[("CLAUDE_CODE_REMOTE", v)]);
        assert!(cloud_names(&out).is_empty(), "{v:?}");
    }
    // Back at user scope: ok, and no hint in cloud.
    fx.home.write("claude-list.txt", &listing("claude"));
    assert!(cloud_names(&doctor_env(&fx, &home, &CLOUD)).is_empty());
}

fn dead_declaration(repo: &Path, gone: &Path) {
    fs::create_dir_all(repo.join(".claude")).unwrap();
    fs::write(
        repo.join(".claude/settings.json"),
        format!(
            "{{\"extraKnownMarketplaces\":{{\"vibe\":{{\"source\":{{\"source\":\"directory\",\"path\":\"{}\"}}}}}}}}\n",
            gone.display()
        ),
    )
    .unwrap();
}

#[test]
fn doctor_repo_marketplace_dead_is_its_own_finding() {
    let fx = fixture("doctor-repo-dead");
    let repo = fx.home.path("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let gone = fx.home.path("plugins-gone");
    dead_declaration(&repo, &gone);
    let out = doctor_env(&fx, &repo, &[]);
    assert_eq!(
        severity_of(&out, "repo-marketplace-dead").as_deref(),
        Some("warning"),
        "{}",
        out.text()
    );
    let msg = findings_text(&out, &["repo-marketplace-dead"]);
    assert!(msg.contains("extraKnownMarketplaces.vibe"), "{msg}");
    // Not the recorded-directory check, and not the recorded-repo declaration check.
    assert!(!names(&out).contains("marketplace-dir-missing"));
    assert!(!names(&out).contains("claude-stale-marketplace-declaration"));
    // A live directory is fine.
    fs::create_dir_all(&gone).unwrap();
    assert!(!names(&doctor_env(&fx, &repo, &[])).contains("repo-marketplace-dead"));
    // The HOME settings file is the user's, not a repo's.
    fs::remove_dir_all(&gone).unwrap();
    let home = fx.home.dir.clone();
    dead_declaration(&home, &gone);
    assert!(!names(&doctor_env(&fx, &home, &[])).contains("repo-marketplace-dead"));
}

#[test]
fn a_recorded_repo_keeps_the_stale_declaration_finding_only() {
    let (fx, repo) = local_fixture("doctor-repo-dead-recorded");
    dead_declaration(&repo, &fx.home.path("plugins-gone"));
    let out = doctor_env(&fx, &repo, &[]);
    assert!(
        names(&out).contains("claude-stale-marketplace-declaration"),
        "{}",
        out.text()
    );
    assert!(!names(&out).contains("repo-marketplace-dead"));
}

#[test]
fn doctor_names_a_user_plugin_that_claude_no_longer_lists() {
    // The recorded user-scope plugin that plugin sync dropped is `plugin-not-listed`
    // (an existing failure); in cloud the hint follows it.
    let fx = fixture("doctor-dropped");
    fx.home.write("claude-list.txt", "Installed plugins:\n");
    let home = fx.home.dir.clone();
    let out = doctor_env(&fx, &home, &CLOUD);
    let hit: Vec<_> = findings(&out)
        .into_iter()
        .filter(|f| f.0 == "plugin-not-listed" && f.2.as_deref() == Some("claude"))
        .collect();
    assert_eq!(hit.len(), 1, "{}", out.text());
    assert_eq!(hit[0].1, "failure");
    assert!(names(&out).contains("cloud-install-hint"), "{}", out.text());
}

#[test]
fn doctor_checks_do_not_read_the_process_env() {
    let checks = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/cmd/doctor/checks.rs"
    ))
    .unwrap();
    assert!(
        !checks.contains("CLAUDE_CODE_REMOTE"),
        "checks.rs names the variable"
    );
    assert!(!checks.contains("Env::from_process"));
    let edge =
        fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/cmd/doctor.rs")).unwrap();
    assert_eq!(
        edge.matches("CLAUDE_CODE_REMOTE").count(),
        1,
        "read once, at the edge"
    );
}

// --- cloud-install/11: do instructions reach Claude ---------------------------------------

const OPTION: &str = "{\"pluginConfigs\":{\"cc-plugin-agents-md@builtin\":{\"options\":{\"instructionFiles\":\"claude-md-and-agents-md\"}}}}\n";
const REACH: [&str; 3] = [
    "instructions-unreached",
    "instructions-double-load",
    "instruction-option-unknown",
];

fn reach(out: &Out) -> BTreeSet<String> {
    names(out)
        .into_iter()
        .filter(|n| REACH.contains(&n.as_str()))
        .collect()
}

fn reset_repo(fx: &Fx, repo: &Path) {
    let _ = fs::remove_dir_all(repo);
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(
        repo.join("AGENTS.md"),
        "# Guide\n<!-- vibe:instructions:start -->\nrules\n<!-- vibe:instructions:end -->\n",
    )
    .unwrap();
    let _ = fs::remove_file(fx.home.path(".claude/settings.json"));
}

#[test]
fn doctor_instruction_reach_classes() {
    let fx = fixture("doctor-reach");
    let repo = fx.home.path("repo");
    let run = |fx: &Fx| doctor_env(fx, &repo, &[]);
    let user = fx.home.path(".claude/settings.json");

    // No CLAUDE.md: ok.
    reset_repo(&fx, &repo);
    assert!(reach(&run(&fx)).is_empty());
    // A symlink to AGENTS.md: ok.
    std::os::unix::fs::symlink("AGENTS.md", repo.join("CLAUDE.md")).unwrap();
    assert!(reach(&run(&fx)).is_empty());
    // An @AGENTS.md import: ok.
    fs::remove_file(repo.join("CLAUDE.md")).unwrap();
    fs::write(repo.join("CLAUDE.md"), "# Mine\n@AGENTS.md\n").unwrap();
    assert!(reach(&run(&fx)).is_empty());
    // The option set in the repo or in user settings: ok.
    fs::write(repo.join("CLAUDE.md"), "# Mine\nplain\n").unwrap();
    fs::create_dir_all(repo.join(".claude")).unwrap();
    fs::write(repo.join(".claude/settings.json"), OPTION).unwrap();
    assert!(reach(&run(&fx)).is_empty());
    fs::remove_file(repo.join(".claude/settings.json")).unwrap();
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::write(&user, OPTION).unwrap();
    assert!(reach(&run(&fx)).is_empty());

    // Unreached: a plain CLAUDE.md and nothing set. Warn, with the fix.
    fs::remove_file(&user).unwrap();
    let out = run(&fx);
    assert_eq!(
        reach(&out),
        set(&["instructions-unreached"]),
        "{}",
        out.text()
    );
    assert_eq!(
        severity_of(&out, "instructions-unreached").as_deref(),
        Some("warning")
    );
    let msg = findings_text(&out, &["instructions-unreached"]);
    assert!(msg.contains("claude plugin configure"), "{msg}");
    assert!(msg.contains("@AGENTS.md"), "{msg}");

    // Import plus the option: loaded twice.
    fs::write(repo.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
    fs::write(&user, OPTION).unwrap();
    let out = run(&fx);
    assert_eq!(
        reach(&out),
        set(&["instructions-double-load"]),
        "{}",
        out.text()
    );
    assert_eq!(
        severity_of(&out, "instructions-double-load").as_deref(),
        Some("warning")
    );

    // A renamed built-in plugin, or a value this vibe does not know: never ok.
    fs::write(repo.join("CLAUDE.md"), "plain\n").unwrap();
    fs::write(
        &user,
        OPTION.replace("cc-plugin-agents-md@builtin", "cc-plugin-agents-md@core"),
    )
    .unwrap();
    let out = run(&fx);
    assert_eq!(
        reach(&out),
        set(&["instruction-option-unknown"]),
        "{}",
        out.text()
    );
    assert_eq!(
        severity_of(&out, "instruction-option-unknown").as_deref(),
        Some("warning")
    );
    fs::write(
        &user,
        OPTION.replace("claude-md-and-agents-md", "something-new"),
    )
    .unwrap();
    assert_eq!(reach(&run(&fx)), set(&["instruction-option-unknown"]));

    // Not a vibe repo: nothing to say.
    fs::write(repo.join("AGENTS.md"), "# no block\n").unwrap();
    fs::remove_file(&user).unwrap();
    assert!(reach(&run(&fx)).is_empty());
}

// cloud-install/11 review nit: the documented option values are known, never "unknown".
#[test]
fn doctor_knows_every_documented_instruction_files_value() {
    let fx = fixture("doctor-reach-values");
    let repo = fx.home.path("repo");
    let user = fx.home.path(".claude/settings.json");
    for value in [
        "claude-md-or-agents-md",
        "claude-md",
        "agents-fallback",
        "managed-only",
    ] {
        reset_repo(&fx, &repo);
        fs::create_dir_all(user.parent().unwrap()).unwrap();
        fs::write(&user, OPTION.replace("claude-md-and-agents-md", value)).unwrap();
        // A CLAUDE.md that does not reach AGENTS.md: unreached, by the value's meaning.
        fs::write(repo.join("CLAUDE.md"), "plain\n").unwrap();
        let out = doctor_env(&fx, &repo, &[]);
        assert_eq!(
            reach(&out),
            set(&["instructions-unreached"]),
            "{value}: {}",
            out.text()
        );
        // An import already reaches it, and none of these loads it a second time.
        fs::write(repo.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
        let out = doctor_env(&fx, &repo, &[]);
        assert!(reach(&out).is_empty(), "{value}: {}", out.text());
    }
}

// cloud-install/21: check 3 at a checkout parent (D-6, one level up only).
fn parent_block(parent: &Path, body: &str) {
    let text = vibe_core::markers::upsert(
        "# Parent notes\n",
        vibe_core::markers::Style::Html,
        "store",
        body,
    )
    .unwrap();
    fs::write(parent.join("CLAUDE.md"), text).unwrap();
}

#[test]
fn doctor_instruction_reach_via_checkout_parent_block() {
    let fx = fixture("doctor-reach-parent");
    let parent = fx.home.path("work");
    let repo = parent.join("repo");
    reset_repo(&fx, &repo);
    fs::write(repo.join("CLAUDE.md"), "# Mine\nplain\n").unwrap();
    let run = |fx: &Fx| doctor_env(fx, &repo, &[]);

    // No parent block: the plain CLAUDE.md does not reach AGENTS.md.
    assert_eq!(reach(&run(&fx)), set(&["instructions-unreached"]));

    // The parent's vibe block imports this repo: ok.
    parent_block(&parent, "@other/AGENTS.md\n@repo/AGENTS.md\n");
    let out = run(&fx);
    assert!(reach(&out).is_empty(), "{}", out.text());

    // A block that omits this repo: unreached, with the fix.
    parent_block(&parent, "@other/AGENTS.md\n@another/AGENTS.md\n");
    let out = run(&fx);
    assert_eq!(
        reach(&out),
        set(&["instructions-unreached"]),
        "{}",
        out.text()
    );
    assert_eq!(
        severity_of(&out, "instructions-unreached").as_deref(),
        Some("warning")
    );
    let msg = findings_text(&out, &["instructions-unreached"]);
    assert!(msg.contains("vibe install --claude-cloud"), "{msg}");

    // A parent that is itself a repository is not a checkout parent.
    parent_block(&parent, "@repo/AGENTS.md\n");
    fs::create_dir_all(parent.join(".git")).unwrap();
    assert_eq!(reach(&run(&fx)), set(&["instructions-unreached"]));
}

#[test]
fn doctor_flags_double_load_under_a_parent_block_with_instruction_files() {
    let fx = fixture("doctor-reach-parent-double");
    let parent = fx.home.path("work");
    let repo = parent.join("repo");
    reset_repo(&fx, &repo);
    fs::write(repo.join("CLAUDE.md"), "# Mine\nplain\n").unwrap();
    parent_block(&parent, "@repo/AGENTS.md\n");
    let user = fx.home.path(".claude/settings.json");
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::write(&user, OPTION).unwrap();
    let out = doctor_env(&fx, &repo, &[]);
    assert_eq!(
        reach(&out),
        set(&["instructions-double-load"]),
        "{}",
        out.text()
    );
    assert_eq!(
        severity_of(&out, "instructions-double-load").as_deref(),
        Some("warning")
    );
}

// tooling-skill-reliability/3: ownership is not proof of a live plugin.
#[test]
fn doctor_tooling_uses_exact_live_plugin_identity() {
    let fx = fixture("doctor-extra-live");
    fx.home.write(
        "claude-list.txt",
        &format!(
            "{}  superpowers@claude-plugins-official-lookalike\n",
            listing_bare("claude")
        ),
    );
    let out = fx.doctor(&["--claude"]);
    let doc = json::parse(&out.text()).unwrap();
    let rows = doc.path(&["tooling"]).and_then(Value::as_array).unwrap();
    let row = rows
        .iter()
        .find(|r| r.path(&["id"]).and_then(Value::as_str) == Some("superpowers"))
        .unwrap();
    assert_eq!(
        row.path(&["status"]).and_then(Value::as_str),
        Some("missing"),
        "{}",
        out.text()
    );
}

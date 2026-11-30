#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `remove` and `archive` do their slow work (git worktree removal, file moves) under the
//! per-workspace lock only. The registry lock is taken briefly: to read the entry, and again to
//! apply the final change. Other writers give up on the registry lock after about two seconds,
//! so a long hold would fail a concurrent `task start` at its "set ready" write.
//!
//! The commands run in process. Their `out` writer is the seam: the first line they print comes
//! after the slow work and before the final registry write, so the hook runs exactly there.
mod common;
use std::cell::RefCell;
use std::fs;
use std::io::Write;

use common::ws::{Fx, put};
use vibe::paths::Paths;
use vibe::workspace::registry;
use vibe::workspace::{archive, remove};
use vibe_core::dirs::Env;

const ID: &str = "login-fix";

/// A writer that runs `hook` once, on its first write.
struct Hook<'a> {
    hook: Option<Box<dyn FnOnce() + 'a>>,
}

impl Write for Hook<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(hook) = self.hook.take() {
            hook();
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn env_of(fx: &Fx) -> (Env, Paths) {
    let var = |k: &str, v: String| (k.to_string(), v);
    let env = Env::new(
        [
            var("PATH", std::env::var("PATH").unwrap_or_default()),
            var("HOME", fx.base.display().to_string()),
            var("VIBE_STORE", fx.store().display().to_string()),
            var("VIBE_WORKSPACES", fx.ws_root().display().to_string()),
        ],
        false,
    );
    let paths = Paths::from_env(&env).unwrap();
    (env, paths)
}

fn workspace(name: &str) -> Fx {
    let fx = Fx::new(name);
    fx.registered("api", "api", true);
    fx.start(ID, &["--repo", "api"]);
    fx
}

type Command = fn(&Env, &Paths, &str, &mut dyn Write, &mut dyn Write) -> u8;

const COMMANDS: [(&str, Command); 2] = [("remove", remove::run), ("archive", archive::run)];

#[test]
fn the_registry_lock_is_free_while_the_slow_work_runs() {
    for (name, run) in COMMANDS {
        let fx = workspace(&format!("tl-free-{name}"));
        let (env, paths) = env_of(&fx);
        let probe = RefCell::new(None);
        let mut out = Hook {
            hook: Some(Box::new(|| {
                // What a concurrent `task start other` does at its "set ready" step.
                *probe.borrow_mut() = Some(registry::update(&paths, |_| Ok(())));
            })),
        };
        let mut err = Vec::new();
        let code = run(&env, &paths, ID, &mut out, &mut err);
        let err = String::from_utf8_lossy(&err);
        assert_eq!(code, 0, "{name}: {err}");
        let probed = probe.borrow_mut().take().expect("the hook ran");
        assert_eq!(
            probed,
            Ok(()),
            "{name}: another writer got the registry lock while the workspace was being removed"
        );
        assert!(!fx.has_entry(ID), "{name}: the entry is dropped at the end");
    }
}

#[test]
fn an_entry_that_changed_during_the_slow_work_is_not_dropped() {
    for (name, run) in COMMANDS {
        let fx = workspace(&format!("tl-changed-{name}"));
        let (env, paths) = env_of(&fx);
        let mut out = Hook {
            hook: Some(Box::new(|| {
                registry::update(&paths, |reg| {
                    reg.find_mut(ID).unwrap().branch = "task/changed".to_string();
                    Ok(())
                })
                .unwrap();
            })),
        };
        let mut err = Vec::new();
        let code = run(&env, &paths, ID, &mut out, &mut err);
        let err = String::from_utf8_lossy(&err).into_owned();
        assert_eq!(code, 1, "{name}: {err}");
        assert!(
            err.starts_with("vibe: ")
                && err.contains(&format!("{ID} changed in the registry while it was being")),
            "{name}: {err}"
        );
        assert_eq!(
            fx.registry()["workspaces"][0]["branch"],
            "task/changed",
            "{name}: the concurrent edit is kept, not overwritten"
        );
    }
}

#[test]
fn the_cursors_are_still_read_before_the_first_delete() {
    // Guards the order the lock change must keep: a cursor written after the entry was read
    // but before git removes anything still refuses, and nothing is deleted.
    for (name, run) in COMMANDS {
        let fx = workspace(&format!("tl-cursor-{name}"));
        let (env, paths) = env_of(&fx);
        put(
            &fx.ws(ID).join("spec/docs/superpowers/specs/x-login-fix.md"),
            "x\n",
        );
        common::ws::write_cursor(&fx.ws(ID), "feature", "impl", ID);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(&env, &paths, ID, &mut out, &mut err);
        assert_eq!(code, 1, "{name}: {}", String::from_utf8_lossy(&err));
        assert!(fx.ws(ID).join("api").is_dir(), "{name}");
        assert!(fx.has_entry(ID), "{name}");
        assert_eq!(
            fs::read_to_string(fx.ws(ID).join("spec/docs/superpowers/specs/x-login-fix.md"))
                .unwrap(),
            "x\n"
        );
    }
}

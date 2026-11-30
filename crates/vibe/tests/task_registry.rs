#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The workspace registry under concurrent writers and a held lock.
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::thread;

use vibe::paths::Paths;
use vibe::workspace::registry::{self, Entry, State};
use vibe_core::dirs::Env;
use vibe_core::lock::{Acquired, Lock, STALE};
use vibe_core::testscratch::scratch;

fn paths(root: &std::path::Path) -> Paths {
    let env = Env::new(
        [
            ("HOME".to_string(), root.display().to_string()),
            (
                "VIBE_STORE".to_string(),
                root.join("store").display().to_string(),
            ),
        ],
        false,
    );
    Paths::from_env(&env).unwrap()
}

fn entry(id: &str) -> Entry {
    Entry {
        id: id.to_string(),
        root: PathBuf::from(format!("/w/{id}")),
        branch: format!("task/{id}"),
        created: "2026-11-29T10:00:00Z".to_string(),
        state: State::Creating,
        repos: vec![],
    }
}

#[test]
fn update_is_exclusive() {
    let dir = scratch("vibe", "reg-exclusive");
    let p = Arc::new(paths(&dir));
    let ids = ["t0", "t1", "t2", "t3"];
    let gate = Arc::new(Barrier::new(ids.len()));
    let handles: Vec<_> = ids
        .iter()
        .map(|id| {
            let (p, gate, id) = (Arc::clone(&p), Arc::clone(&gate), (*id).to_string());
            thread::spawn(move || {
                gate.wait();
                registry::update(&p, |r| {
                    r.workspaces.push(entry(&id));
                    Ok(())
                })
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap().unwrap();
    }
    let reg = registry::load(&p).unwrap();
    assert_eq!(reg.workspaces.len(), ids.len(), "no lost update");
    for id in ids {
        assert!(reg.find(id).is_some(), "{id} missing");
    }
}

#[test]
fn update_fails_when_the_lock_stays_busy() {
    let dir = scratch("vibe", "reg-busy");
    let p = paths(&dir);
    let Acquired::Got(_held) = Lock::acquire(&registry::lock_file(&p), STALE).unwrap() else {
        panic!("lock should be free");
    };
    let mut ran = false;
    let err = registry::update(&p, |_| {
        ran = true;
        Ok(())
    })
    .unwrap_err();
    assert!(err.contains("locked"), "{err}");
    assert!(!ran);
    assert!(!registry::file(&p).exists());
}

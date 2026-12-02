//! Exclusively reserved scratch space, reclaimed by the caller's scope.
//!
//! Keep the returned [`Scratch`] alive while any derived path is in use. Its private
//! container and ownership marker stay outside the visible workspace. Drop removes
//! only that container after checking its identity, workspace and marker. It never
//! scans siblings: age, a PID or a `vibe-*` name cannot prove ownership or inactivity.
//! Cleanup assumes a stable filesystem during its final path checks and removal.
//! Windows handles deny replacement while held, then close immediately before
//! removal; this is not a defense against a hostile actor racing that final step.
//!
//! Drop does not run when a process is killed, and killed runs are normal here
//! (card timeouts, OOM, a full disk). A scope therefore records what it owns
//! *before* it is used: `<root>/.live/<pid>-<started-ms>-<n>.json` names the
//! container, the marker, the owning PID and the container's device and inode.
//! A clean exit retires that record. A later reservation in the same root may
//! then reclaim a container only when every part of the record still proves it:
//!
//! 1. the OS says the recorded PID is gone,
//! 2. the container is a real directory directly under this root,
//! 3. its device and inode are the recorded ones (a replacement is not ours),
//! 4. its marker is byte-for-byte the recorded one, and
//! 5. the record is claimed by rename first, so exactly one reclaimer acts.
//!
//! Anything short of all five leaves the data alone. PID liveness needs a
//! race-free proof, which this crate can only take from `/proc`: on a platform
//! without it (or with `/proc` unmounted) reclaim is disabled and cleanup stays
//! scope-bound. A false "gone" would delete a live run's workspace; a false
//! "alive" only defers cleanup, so every uncertain answer means "leave it".
use std::fs;
use std::io::{self, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const MARKER: &str = ".scratch-owner";
/// Holds one record per live or aborted scope of this root. Never a container.
const LIVE: &str = ".live";
const RECORD_V: u32 = 1;

/// Owns one scratch workspace. Derived `PathBuf`s do not retain this owner.
#[derive(Debug)]
#[must_use = "keep the scratch owner alive while using its paths"]
pub struct Scratch {
    path: PathBuf,
    container: PathBuf,
    container_meta: fs::Metadata,
    workspace_meta: fs::Metadata,
    marker: String,
    /// This scope's record, while the scope is alive. `None` when the root cannot
    /// hold records, which only costs abort reclaim, never correctness.
    live: Option<PathBuf>,
    // Keep the original inode allocated even if its name is removed or replaced.
    #[cfg(unix)]
    _container_handle: fs::File,
    #[cfg(unix)]
    _workspace_handle: fs::File,
    #[cfg(windows)]
    directory_handles: Option<(fs::File, fs::File)>,
}

impl Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.remove_owned_container();
        // A clean exit retires the record whatever the container check decided: the
        // record exists to speak for runs that never reach this code.
        if let Some(live) = self.live.take() {
            let _ = fs::remove_file(&live);
            // The record directory is a fixture artefact, not part of the root: when the
            // last scope in a root retires, the root is exactly what it was before.
            if let Some(dir) = live.parent() {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}

impl Scratch {
    /// Removes this scope's container only while every ownership check still holds.
    fn remove_owned_container(&mut self) {
        #[cfg(windows)]
        if self.directory_handles.is_none() {
            return;
        }
        let unchanged = |path: &Path, original: &fs::Metadata| {
            fs::symlink_metadata(path)
                .is_ok_and(|meta| meta.is_dir() && same_directory(&meta, original))
        };
        if !self
            .container
            .parent()
            .is_some_and(|parent| fs::canonicalize(parent).is_ok_and(|real| plain(real) == parent))
        {
            return;
        }
        let workspace_owned_or_gone = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta.is_dir() && same_directory(&meta, &self.workspace_meta),
            Err(err) => err.kind() == io::ErrorKind::NotFound,
        };
        if !unchanged(&self.container, &self.container_meta) || !workspace_owned_or_gone {
            return;
        }
        if marker_matches(&self.container, &self.marker) {
            // Windows cannot delete the directories while these handles deny delete.
            #[cfg(windows)]
            drop(self.directory_handles.take());
            let _ = fs::remove_dir_all(&self.container);
        }
    }
}

/// Whether `container` carries exactly `expected` as a regular file of its own.
fn marker_matches(container: &Path, expected: &str) -> bool {
    let path = container.join(MARKER);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected.len() as u64 {
        return false;
    }
    fs::read_to_string(path).is_ok_and(|text| text == expected)
}

fn same_directory(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(windows)]
    {
        // The original directories cannot be replaced while our handles deny delete.
        let _ = (a, b);
        true
    }
    #[cfg(not(any(unix, windows)))]
    {
        // No supported directory identity primitive: never authorize deletion.
        let _ = (a, b);
        false
    }
}

#[cfg(windows)]
fn hold_directory(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Request data-read access so Windows tracks the sharing hold. Metadata-only
    // access_mode(0) allowed the empty workspace to be renamed in Windows CI.
    // OpenOptionsExt (stable since 1.10) passes these through to CreateFileW.
    // https://doc.rust-lang.org/std/os/windows/fs/trait.OpenOptionsExt.html
    // https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Reserves a fresh `<prefix>-<name>-<pid>-<n>/work` directory under system temp.
/// Existing paths (including files and symlinks) are never removed or reused.
/// Names must be nonempty ASCII filename fragments without separators or colons.
pub fn scratch(prefix: &str, name: &str) -> Scratch {
    try_scratch(prefix, name).unwrap_or_else(|err| panic!("create test scratch: {err}"))
}

/// Fallible scratch reservation for command-line callers that report I/O errors.
pub fn try_scratch(prefix: &str, name: &str) -> io::Result<Scratch> {
    reserve(&std::env::temp_dir(), prefix, name, &NEXT)
}

fn reserve(root: &Path, prefix: &str, name: &str, next: &AtomicUsize) -> io::Result<Scratch> {
    for fragment in [prefix, name] {
        if fragment.is_empty()
            || !fragment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid scratch name",
            ));
        }
    }
    let root = plain(fs::canonicalize(root)?);
    loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        let container = root.join(format!("{prefix}-{name}-{}-{n}", std::process::id()));
        match private_dir().create(&container) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
            Ok(()) => {}
        }
        let container_meta = fs::symlink_metadata(&container)?;
        // Setup failures leak only this new reservation, never remove an uncertain path.
        let marker = format!(
            "scratch-v1:{}:{n}:{:?}\n",
            std::process::id(),
            SystemTime::now()
        );
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(container.join(MARKER))?
            .write_all(marker.as_bytes())?;
        // The record is written before the container holds anything, so a kill from
        // here on leaves a reclaimable intent rather than an anonymous directory.
        let live = record(&root, &container, &marker, &container_meta, n);
        let path = container.join("work");
        fs::create_dir(&path)?;
        reclaim(&root);
        return Ok(Scratch {
            container_meta,
            workspace_meta: fs::symlink_metadata(&path)?,
            #[cfg(unix)]
            _container_handle: fs::File::open(&container)?,
            #[cfg(unix)]
            _workspace_handle: fs::File::open(&path)?,
            #[cfg(windows)]
            directory_handles: Some((hold_directory(&container)?, hold_directory(&path)?)),
            container,
            path,
            marker,
            live,
        });
    }
}

/// A directory owner-only to this user, where the platform has the concept.
fn private_dir() -> fs::DirBuilder {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    }
    #[cfg(not(unix))]
    fs::DirBuilder::new()
}

/// One scope's claim on its container, as written under `<root>/.live/`.
///
/// Everything a later run needs to prove this container is the one this scope made:
/// the name (never a path, so a record cannot point outside its root), the marker
/// bytes, and the container's device and inode.
#[derive(serde::Serialize, serde::Deserialize)]
struct LiveRecord {
    v: u32,
    pid: u32,
    container: String,
    marker: String,
    #[serde(default)]
    dev: u64,
    #[serde(default)]
    ino: u64,
}

/// Records this scope's intent before its container is used.
///
/// A root that cannot hold records (no write permission, a foreign `.live`) costs
/// abort reclaim only: the reservation still succeeds and cleanup stays scope-bound.
fn record(
    root: &Path,
    container: &Path,
    marker: &str,
    meta: &fs::Metadata,
    n: usize,
) -> Option<PathBuf> {
    let live = root.join(LIVE);
    if private_dir().create(&live).is_err() && !record_dir_usable(&live, meta) {
        return None;
    }
    if !record_dir_usable(&live, meta) {
        return None;
    }
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let entry = live.join(format!("{}-{started}-{n}.json", std::process::id()));
    let (dev, ino) = identity(meta);
    let body = serde_json::to_string(&LiveRecord {
        v: RECORD_V,
        pid: std::process::id(),
        container: container.file_name()?.to_str()?.to_owned(),
        marker: marker.to_owned(),
        dev,
        ino,
    })
    .ok()?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&entry)
        .ok()?;
    file.write_all(body.as_bytes()).ok()?;
    file.write_all(b"\n").ok()?;
    Some(entry)
}

/// Whether `path` is a real directory of this user's, not a link and not a stranger's.
fn record_dir_usable(path: &Path, like: &fs::Metadata) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && same_user(&meta, like))
}

/// Reclaims containers whose recorded owner is provably gone.
///
/// Best effort by design: every uncertain answer leaves the data for a later run.
fn reclaim(root: &Path) {
    let Ok(entries) = fs::read_dir(root.join(LIVE)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(record) = serde_json::from_str::<LiveRecord>(&text) else {
            continue;
        };
        if record.v != RECORD_V || record.pid == 0 || !plain_name(&record.container) {
            continue;
        }
        if !owner_is_gone(record.pid) {
            continue;
        }
        // The rename is the claim: of two reclaimers, only one can win it.
        let claim = path.with_extension(format!("claim-{}", std::process::id()));
        if fs::rename(&path, &claim).is_err() {
            continue;
        }
        match fs::symlink_metadata(root.join(&record.container)) {
            // The container is already gone: the record was all that was left.
            Err(_) => {}
            Ok(meta) => {
                let container = root.join(&record.container);
                if meta.is_dir()
                    && same_identity(&meta, record.dev, record.ino)
                    && marker_matches(&container, &record.marker)
                {
                    let _ = fs::remove_dir_all(&container);
                }
            }
        }
        let _ = fs::remove_file(&claim);
    }
}

/// Whether the OS can prove `pid` is gone.
///
/// `/proc` is the only race-free answer this crate may take: a signal needs unsafe
/// code (`unsafe_code = "forbid"`), a lock needs a newer `std`, and spawning a
/// helper would make every reservation fork. Where `/proc` is absent the answer is
/// "unknown", which never authorizes deletion.
fn owner_is_gone(pid: u32) -> bool {
    if !reclaim_available() {
        return false;
    }
    !Path::new("/proc").join(pid.to_string()).exists()
}

/// Whether this host exposes the liveness proof [`owner_is_gone`] needs.
fn reclaim_available() -> bool {
    Path::new("/proc/self").exists()
}

/// Whether `name` may name a container directly inside a root.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != LIVE
        && !name.contains(['/', '\\', ':', '\0'])
}

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn identity(_: &fs::Metadata) -> (u64, u64) {
    // No portable directory identity: records cannot prove reclaim here.
    (0, 0)
}

#[cfg(unix)]
fn same_identity(meta: &fs::Metadata, dev: u64, ino: u64) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.dev() == dev && meta.ino() == ino
}

#[cfg(not(unix))]
fn same_identity(_: &fs::Metadata, _: u64, _: u64) -> bool {
    false
}

#[cfg(unix)]
fn same_user(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.uid() == b.uid()
}

#[cfg(not(unix))]
fn same_user(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    true
}

/// Match CLI paths on Windows, where canonicalize adds a verbatim prefix.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use std::time::Duration;

    // Every destructive test is nested in a separately owned dedicated root.
    fn root(name: &str) -> Scratch {
        scratch("vibe-testscratch-unit", name)
    }

    fn local(root: &Path, next: &AtomicUsize) -> Scratch {
        reserve(root, "vibe-case", "owned", next).unwrap()
    }

    /// Directories a scope could own: everything in the root but the record dir.
    fn containers(root: &Path) -> usize {
        fs::read_dir(root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name() != LIVE)
            .filter(|entry| entry.path().is_dir())
            .count()
    }

    /// Writes the record a scope would have left for `name` in its root.
    fn write_record(live: &Path, name: &str, probe: &Path, marker: &str, pid: u32, n: usize) {
        let (dev, ino) = identity(&fs::symlink_metadata(probe).unwrap());
        let record = LiveRecord {
            v: RECORD_V,
            pid,
            container: name.to_owned(),
            marker: marker.to_owned(),
            dev,
            ino,
        };
        let entry = live.join(format!("{pid}-{n}.json"));
        fs::write(entry, serde_json::to_string(&record).unwrap()).unwrap();
    }

    /// A container's name inside its root.
    fn name_of(path: &Path) -> &str {
        path.file_name().unwrap().to_str().unwrap()
    }

    /// A PID that has already exited: its child is reaped before this returns.
    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "testscratch::tests::noop_child", "--ignored"])
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(child.wait().unwrap().success());
        pid
    }

    #[test]
    #[ignore = "subprocess fixture for the dead pid helper"]
    fn noop_child() {}

    // PR66: exclusive allocation must leave colliding data unchanged.
    #[test]
    fn regression_allocation_preserves_a_collision() {
        let root = root("collision");
        let collision = root.join(format!("vibe-case-owned-{}-0", std::process::id()));
        fs::create_dir(&collision).unwrap();
        fs::write(collision.join("keep"), "foreign").unwrap();
        let file_collision = root.join(format!("vibe-case-owned-{}-1", std::process::id()));
        fs::write(&file_collision, "foreign file").unwrap();
        let allocated = local(&root, &AtomicUsize::new(0));
        assert_ne!(
            allocated.container, collision,
            "must retry an existing directory"
        );
        drop(allocated);
        assert_eq!(fs::read_to_string(file_collision).unwrap(), "foreign file");
        assert_eq!(
            fs::read_to_string(collision.join("keep")).unwrap(),
            "foreign"
        );
    }

    // PR66: a completed scope reclaims its own data without a later process.
    #[test]
    fn regression_completed_scope_reclaims_owned_scratch() {
        let root = root("scope");
        let allocated = local(&root, &AtomicUsize::new(0));
        let path = allocated.container.clone();
        fs::write(allocated.join("data"), "owned").unwrap();
        drop(allocated);
        assert!(
            !path.exists(),
            "owned scratch must be removed at scope exit"
        );
    }

    // PR66: no global scan means foreign entries are untouched at every age.
    #[test]
    fn regression_age_never_authorizes_foreign_deletion() {
        let root = root("foreign");
        let names = [
            "vibe-release-backup",
            "vibe-parity-999999",
            "vibe-test-live-42-0",
        ];
        for name in names {
            fs::create_dir(root.join(name)).unwrap();
        }
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
        let future = SystemTime::now() + Duration::from_secs(24 * 3600);
        for (name, modified) in [("vibe-release-file", old), ("vibe-future-file", future)] {
            let file = fs::File::create(root.join(name)).unwrap();
            file.set_modified(modified).unwrap();
        }
        fs::write(
            root.join("vibe-parity-999999").join(MARKER),
            "scratch-v1:999999:0\n",
        )
        .unwrap();
        #[cfg(unix)]
        for name in names {
            let path = root.join(name);
            fs::File::open(&path).unwrap().set_modified(old).unwrap();
            assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), old);
        }
        drop(local(&root, &AtomicUsize::new(0)));
        for name in names {
            assert!(root.join(name).is_dir());
        }
        for name in ["vibe-release-file", "vibe-future-file"] {
            assert!(root.join(name).is_file());
        }
    }

    #[test]
    fn current_and_foreign_live_owners_survive_other_scope_cleanup() {
        let root = root("live");
        let current = local(&root, &AtomicUsize::new(0));
        // Spawn this test binary in a separate process, without invoking a host CLI.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "testscratch::tests::foreign_owner_process",
                "--ignored",
            ])
            .env("VIBE_SCRATCH_TEST_ROOT", &*root)
            .spawn()
            .unwrap();
        let ready = root.join("ready");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "child failed to start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let foreign = PathBuf::from(fs::read_to_string(&ready).unwrap());
        #[cfg(unix)]
        for container in [&current.container, foreign.parent().unwrap()] {
            fs::File::open(container)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
                .unwrap();
        }
        drop(local(&root, &AtomicUsize::new(10)));
        assert!(current.is_dir());
        assert!(foreign.is_dir());
        fs::write(root.join("finish"), "").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(!foreign.exists(), "foreign owner cleans its own scope");
        assert!(current.is_dir());
    }

    #[test]
    #[ignore = "subprocess fixture for the live owner test"]
    fn foreign_owner_process() {
        let root = PathBuf::from(std::env::var_os("VIBE_SCRATCH_TEST_ROOT").unwrap());
        let owned = local(&root, &AtomicUsize::new(0));
        fs::write(root.join("ready"), owned.to_string_lossy().as_bytes()).unwrap();
        if std::env::var_os("VIBE_SCRATCH_TEST_ABANDON").is_some() {
            std::mem::forget(owned);
            return;
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !root.join("finish").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "parent failed to finish"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Holds a reservation until it is killed. No `Drop` runs, which is the state a
    /// cancelled card, an OOM kill and a full disk all leave behind.
    #[test]
    #[ignore = "subprocess fixture for the killed owner test"]
    fn killed_owner_process() {
        let root = PathBuf::from(std::env::var_os("VIBE_SCRATCH_TEST_ROOT").unwrap());
        let owned = local(&root, &AtomicUsize::new(0));
        fs::write(root.join("ready"), owned.to_string_lossy().as_bytes()).unwrap();
        // The parent SIGKILLs us here; outliving it is a fixture failure, not a leak.
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn unwinding_reclaims_owned_data() {
        let root = root("unwind");
        let mut container = PathBuf::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let owned = local(&root, &AtomicUsize::new(0));
            container = owned.container.clone();
            panic!("exercise scope unwind");
        }));
        assert!(!container.exists());
    }

    #[cfg(unix)]
    #[test]
    fn replaced_directory_with_copied_marker_is_preserved() {
        let root = root("replacement");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        let moved = root.join("moved");
        fs::rename(&container, &moved).unwrap();
        fs::create_dir(&container).unwrap();
        fs::create_dir(container.join("work")).unwrap();
        fs::write(container.join(MARKER), &owned.marker).unwrap();
        drop(owned);
        assert!(container.is_dir());
        assert!(moved.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn changed_workspace_is_preserved() {
        let root = root("workspace-replacement");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        fs::rename(&*owned, root.join("moved-work")).unwrap();
        fs::create_dir(&*owned).unwrap();
        drop(owned);
        assert!(container.is_dir());
    }

    #[test]
    fn missing_malformed_and_unreadable_markers_are_preserved() {
        let root = root("marker");
        for variant in ["missing", "foreign", "directory", "invalid-utf8"] {
            let owned = reserve(&root, "vibe-marker", variant, &AtomicUsize::new(0)).unwrap();
            let container = owned.container.clone();
            let marker = container.join(MARKER);
            fs::remove_file(&marker).unwrap();
            match variant {
                "missing" => {}
                "directory" => fs::create_dir(marker).unwrap(),
                "foreign" => fs::write(marker, "foreign owner").unwrap(),
                _ => fs::write(marker, vec![0xff; owned.marker.len()]).unwrap(),
            }
            drop(owned);
            assert!(container.exists(), "{variant}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_collisions_and_replaced_leaves_are_preserved() {
        use std::os::unix::fs::symlink;
        let root = root("symlink");
        let foreign = root.join("foreign");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("keep"), "foreign").unwrap();
        let collision = root.join(format!("vibe-case-owned-{}-0", std::process::id()));
        symlink(&foreign, &collision).unwrap();
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        fs::rename(&container, root.join("moved")).unwrap();
        symlink(&foreign, &container).unwrap();
        drop(owned);
        assert!(
            fs::symlink_metadata(&container)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            fs::symlink_metadata(&collision)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(foreign.join("keep")).unwrap(), "foreign");
    }

    #[test]
    fn rejects_names_that_can_leave_the_root() {
        let root = root("names");
        for invalid in [
            "",
            "../outside",
            "/absolute",
            r"..\outside",
            "C:outside",
            "a/b",
        ] {
            for (prefix, name) in [(invalid, "safe"), ("safe", invalid)] {
                assert_eq!(
                    reserve(&root, prefix, name, &AtomicUsize::new(0))
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::InvalidInput
                );
            }
        }
        assert_eq!(fs::read_dir(&*root).unwrap().count(), 0);
    }

    #[test]
    fn abandoned_foreign_ownership_is_not_a_cleanup_grant() {
        let root = root("abandoned");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "testscratch::tests::foreign_owner_process",
                "--ignored",
            ])
            .env("VIBE_SCRATCH_TEST_ROOT", &*root)
            .env("VIBE_SCRATCH_TEST_ABANDON", "1")
            .status()
            .unwrap();
        assert!(status.success());
        let abandoned = PathBuf::from(fs::read_to_string(root.join("ready")).unwrap());
        assert!(
            abandoned.is_dir(),
            "the abandoned owner leaves its container"
        );
        #[cfg(unix)]
        fs::File::open(&abandoned)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
        // The 2026-11-02 rule ("a dead owner still grants nothing") is revised here:
        // the dead scope left a record, and the record — not age, not the name — is
        // the proof a later run may act on.
        let owned = local(&root, &AtomicUsize::new(20));
        if reclaim_available() {
            assert!(
                !abandoned.exists(),
                "a recorded owner that is gone is reclaimed by the next scope"
            );
        } else {
            assert!(
                abandoned.is_dir(),
                "without a liveness proof nothing is reclaimed"
            );
        }
        drop(owned);
    }

    // PR66/liveness: a record alone is never enough. Every one of these keeps its
    // data because some part of the proof is missing.
    #[test]
    fn unproven_records_are_never_reclaimed() {
        let root = root("unproven");
        let dead = dead_pid();
        let live = root.join(LIVE);
        fs::create_dir(&live).unwrap();
        let mut kept = Vec::new();
        // (a) no record at all: a container, a matching marker, an old mtime.
        let unrecorded = root.join(format!("vibe-case-owned-{dead}-0"));
        fs::create_dir(&unrecorded).unwrap();
        let marker = format!("scratch-v1:{dead}:0\n");
        fs::write(unrecorded.join(MARKER), &marker).unwrap();
        // (b) a record whose marker is not the container's.
        let other_marker = root.join(format!("vibe-case-owned-{dead}-1"));
        fs::create_dir(&other_marker).unwrap();
        fs::write(other_marker.join(MARKER), "another owner").unwrap();
        write_record(
            &live,
            name_of(&other_marker),
            &other_marker,
            &marker,
            dead,
            1,
        );
        // (c) a record pointing outside its root, at a real container it could delete.
        let outside = root.join("..").join("escape");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join(MARKER), &marker).unwrap();
        write_record(&live, "../escape", &outside, &marker, dead, 2);
        // (d) a matching record whose container is a symlink.
        let real = root.join("real-container");
        fs::create_dir(&real).unwrap();
        fs::write(real.join(MARKER), &marker).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let linked = root.join(format!("vibe-case-owned-{dead}-3"));
            symlink(&real, &linked).unwrap();
            write_record(&live, name_of(&linked), &linked, &marker, dead, 3);
            kept.push(linked);
            kept.push(real.clone());
        }
        // (e) the name is right and the marker matches, but the container at it is
        // not the inode the record named: a replacement is not ours.
        let replaced = root.join(format!("vibe-case-owned-{dead}-4"));
        let donor = root.join("inode-donor");
        fs::create_dir(&donor).unwrap();
        write_record(&live, name_of(&replaced), &donor, &marker, dead, 4);
        fs::create_dir(&replaced).unwrap();
        fs::write(replaced.join(MARKER), &marker).unwrap();
        kept.push(replaced);
        kept.extend([unrecorded, other_marker, outside]);
        for path in &kept {
            #[cfg(unix)]
            fs::File::open(path)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
                .unwrap();
        }
        drop(local(&root, &AtomicUsize::new(0)));
        for path in &kept {
            assert!(path.exists(), "{} must survive", path.display());
        }
    }

    /// The card's acceptance: kill a run mid-flight, start the next one, and the
    /// container count stays flat instead of growing by one fixture.
    #[test]
    fn a_killed_run_is_reclaimed_by_the_next_one() {
        let root = root("killed");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "testscratch::tests::killed_owner_process",
                "--ignored",
            ])
            .env("VIBE_SCRATCH_TEST_ROOT", &*root)
            .spawn()
            .unwrap();
        let ready = root.join("ready");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "child failed to start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let container = PathBuf::from(fs::read_to_string(&ready).unwrap());
        assert!(container.is_dir(), "the killed run owns one container");
        let before = containers(&root);
        child.kill().unwrap();
        let status = child.wait().unwrap();
        // A signal leaves no exit code on unix; a Windows harness terminates with one.
        #[cfg(unix)]
        assert!(status.code().is_none(), "SIGKILL, not exit");
        #[cfg(not(unix))]
        let _ = status;
        let owned = local(&root, &AtomicUsize::new(1));
        if reclaim_available() {
            assert!(
                !container.exists(),
                "the second run reclaims the first one's container"
            );
            assert_eq!(
                containers(&root),
                before,
                "scratch usage stays flat instead of growing by one fixture"
            );
        } else {
            assert!(container.is_dir(), "no liveness proof: the container stays");
        }
        drop(owned);
    }

    #[test]
    fn a_scope_records_its_container_and_retires_the_record() {
        let root = root("record");
        let owned = local(&root, &AtomicUsize::new(0));
        let record = owned.live.clone().expect("a writable root holds a record");
        let written: LiveRecord =
            serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
        assert_eq!(written.v, RECORD_V);
        assert_eq!(written.pid, std::process::id());
        assert_eq!(
            written.container,
            owned.container.file_name().unwrap().to_str().unwrap()
        );
        assert_eq!(written.marker, owned.marker);
        assert!(record.starts_with(root.join(LIVE)));
        drop(owned);
        assert!(!record.exists(), "a clean exit retires its record");
    }

    #[test]
    fn a_root_that_cannot_hold_records_still_reserves() {
        let root = root("no-record");
        fs::write(root.join(LIVE), "not a directory").unwrap();
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        assert!(
            owned.live.is_none(),
            "an unusable record directory costs no reservation"
        );
        assert!(owned.is_dir());
        drop(owned);
        assert!(!container.exists(), "cleanup stays scope-bound");
    }

    #[test]
    fn owned_scratch_is_reclaimed_even_with_a_future_mtime() {
        let root = root("future-owned");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        #[cfg(unix)]
        fs::File::open(&container)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(24 * 3600))
            .unwrap();
        drop(owned);
        assert!(!container.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_marker_is_preserved() {
        use std::os::unix::fs::PermissionsExt;
        let root = root("unreadable");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        let marker = container.join(MARKER);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o0)).unwrap();
        assert!(
            fs::read(&marker).is_err(),
            "fixture requires unprivileged execution"
        );
        drop(owned);
        assert!(container.exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_ancestor_and_marker_are_preserved() {
        use std::os::unix::fs::symlink;
        let root = root("symlink-ancestor");
        let anchor = root.join("anchor");
        fs::create_dir(&anchor).unwrap();
        let owned = local(&anchor, &AtomicUsize::new(0));
        let moved = root.join("moved-anchor");
        fs::rename(&anchor, &moved).unwrap();
        symlink(&moved, &anchor).unwrap();
        let container_name = owned.container.file_name().unwrap().to_os_string();
        drop(owned);
        assert!(moved.join(container_name).is_dir());
        let owned = local(&root, &AtomicUsize::new(10));
        let container = owned.container.clone();
        let foreign_marker = root.join("foreign-marker");
        fs::write(&foreign_marker, &owned.marker).unwrap();
        fs::remove_file(container.join(MARKER)).unwrap();
        symlink(&foreign_marker, container.join(MARKER)).unwrap();
        drop(owned);
        assert!(container.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn deleting_owned_tree_does_not_follow_nested_symlinks() {
        use std::os::unix::fs::symlink;
        let root = root("nested-link");
        let foreign = root.join("foreign");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("keep"), "foreign").unwrap();
        let owned = local(&root, &AtomicUsize::new(0));
        symlink(&foreign, owned.join("link")).unwrap();
        drop(owned);
        assert_eq!(fs::read_to_string(foreign.join("keep")).unwrap(), "foreign");
    }

    #[cfg(unix)]
    #[test]
    fn already_removed_workspace_does_not_leak_its_container() {
        let root = root("removed-work");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        fs::remove_dir_all(&*owned).unwrap();
        drop(owned);
        assert!(!container.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_workspace_metadata_is_preserved() {
        use std::os::unix::fs::PermissionsExt;
        let root = root("unreadable-meta");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        fs::set_permissions(&container, fs::Permissions::from_mode(0o0)).unwrap();
        assert!(
            fs::symlink_metadata(&*owned).is_err(),
            "fixture requires unprivileged execution"
        );
        drop(owned);
        assert!(container.exists());
        fs::set_permissions(&container, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_handles_deny_replacement_until_owned_cleanup() {
        let root = root("windows-handles");
        let owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        assert!(fs::rename(&container, root.join("moved-container")).is_err());
        assert!(fs::rename(&*owned, root.join("moved-workspace")).is_err());
        assert!(fs::remove_dir(&*owned).is_err());
        fs::write(owned.join("data"), "owned").unwrap();
        drop(owned);
        assert!(
            !container.exists(),
            "drop releases handles before removing owned data"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_directory_hold_pins_an_empty_directory_until_closed() {
        let root = root("windows-empty-hold");
        let original = root.join("original");
        let moved = root.join("moved");
        fs::create_dir(&original).unwrap();
        let hold = hold_directory(&original).unwrap();
        assert!(fs::rename(&original, &moved).is_err());
        assert!(original.is_dir());
        assert!(!moved.exists());
        drop(hold);
        fs::rename(&original, &moved).unwrap();
        assert!(moved.is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn windows_missing_directory_holds_preserve_replaced_workspace() {
        let root = root("windows-missing-hold");
        let mut owned = local(&root, &AtomicUsize::new(0));
        let container = owned.container.clone();
        drop(owned.directory_handles.take());
        fs::rename(&*owned, root.join("original-workspace")).unwrap();
        fs::create_dir(&*owned).unwrap();
        fs::write(owned.join("keep"), "foreign").unwrap();
        drop(owned);
        assert_eq!(
            fs::read_to_string(container.join("work/keep")).unwrap(),
            "foreign"
        );
    }
}

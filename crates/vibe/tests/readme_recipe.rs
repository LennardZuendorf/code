#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The README "Claude Code on the web" recipe and the Install wording
//! (cloud-install/12, cloud-install/16).
//!
//! The recipe is deliberately three commands: fetch `install.sh`, run it, then
//! `vibe install --claude-cloud`. It pins no version — a container start gets the
//! current release — so nothing here may assume `VIBE_VERSION` exists. What the
//! tests below do hold is the promise that matters in a container: every failure
//! path exits 0 and says why, because a setup script that fails takes the
//! session with it.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

// The README is main's product-page layout, which headings its sections at h3.
const HEADING: &str = "### Claude Code on the web";

fn readme() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    fs::read_to_string(p).expect("README.md readable")
}

fn recipe() -> String {
    let text = readme();
    let at = text
        .find(HEADING)
        .unwrap_or_else(|| panic!("README has no `{HEADING}` heading"));
    let rest = &text[at..];
    let start = rest
        .find("```bash\n")
        .expect("recipe fence under the heading")
        + "```bash\n".len();
    let body = &rest[start..];
    let end = body.find("\n```").expect("recipe fence closes");
    format!("{}\n", &body[..end])
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vibe-recipe-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn tool(name: &str) -> PathBuf {
    for dir in ["/usr/bin", "/bin", "/usr/local/bin"] {
        let p = Path::new(dir).join(name);
        if p.exists() {
            return p;
        }
    }
    panic!("{name} not found");
}

/// A fake `install.sh`: whatever the test wants the installer to do, plus the
/// `$HOME/.local/bin/vibe` the recipe then calls, which logs its argv to
/// `$HOME/calls`.
fn fake_installer(has_cloud: bool, vibe_body: &str) -> String {
    let help = if has_cloud {
        "usage: vibe install [--claude] [--claude-cloud]"
    } else {
        "usage: vibe install [--claude] [--local]"
    };
    format!(
        "cat > \"$4\" <<'INSTALLER'\n\
mkdir -p \"$HOME/.local/bin\"\n\
cat > \"$HOME/.local/bin/vibe\" <<'VIBE'\n\
#!/bin/sh\n\
echo \"$*\" >> \"$HOME/calls\"\n\
if [ \"$*\" = \"install --help\" ]; then echo '{help}'; exit 0; fi\n\
{vibe_body}\n\
VIBE\n\
chmod +x \"$HOME/.local/bin/vibe\"\n\
INSTALLER\n"
    )
}

/// Run the recipe with a clean env: PATH holds a few coreutils and a fake `curl`
/// whose behaviour is `curl_body`. Returns exit code, stderr, the `vibe` calls
/// the fake binary logged, and the recipe text that ran.
fn run_recipe(name: &str, curl_body: &str) -> (i32, String, String, String) {
    let dir = scratch(name);
    let bin = dir.join("bin");
    let home = dir.join("home");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&home).unwrap();
    for t in ["rm", "sh", "grep", "chmod", "mkdir", "cat", "mktemp"] {
        std::os::unix::fs::symlink(tool(t), bin.join(t)).unwrap();
    }
    let curl = bin.join("curl");
    fs::write(&curl, format!("#!/bin/sh\n{curl_body}\n")).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    let script = dir.join("recipe.sh");
    let text = recipe();
    fs::write(&script, &text).unwrap();
    let out = Command::new(tool("bash"))
        .arg(&script)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", &bin)
        .output()
        .unwrap();
    let calls = fs::read_to_string(home.join("calls")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        calls,
        text,
    )
}

#[test]
fn recipe_is_shellcheck_clean() {
    let Ok(sc) = Command::new("shellcheck").arg("--version").output() else {
        eprintln!("SKIPPED recipe_is_shellcheck_clean: shellcheck is not installed (NOT a pass)");
        return;
    };
    assert!(sc.status.success());
    let dir = scratch("lint");
    let script = dir.join("recipe.sh");
    fs::write(&script, recipe()).unwrap();
    let out = Command::new("shellcheck").arg(&script).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = fs::remove_dir_all(&dir);
    assert!(out.status.success(), "shellcheck:\n{text}");
}

#[test]
fn recipe_pins_no_version() {
    let (_, _, _, text) = run_recipe("nopin", "exit 0");
    assert!(
        !text.contains("VIBE_VERSION"),
        "the recipe must not pin a version — a container start tracks the current release:\n{text}"
    );
    assert!(text.contains("install.sh"), "{text}");
    assert!(
        text.contains("install --claude-cloud"),
        "the recipe must register the cloud plugin:\n{text}"
    );
    assert!(
        text.trim_end().ends_with("exit 0"),
        "a setup script must end with exit 0:\n{text}"
    );
}

#[test]
fn recipe_exits_zero_when_the_download_fails() {
    // The unreachable host: curl fails, nothing is installed.
    let (code, err, calls, _) = run_recipe("nonet", "exit 6");
    assert_eq!(
        code, 0,
        "a failed download must not fail the session: {err}"
    );
    assert!(err.contains("vibe: install failed"), "{err}");
    assert!(calls.is_empty(), "{calls}");
}

#[test]
fn recipe_exits_zero_when_the_installer_fails() {
    // Download works, the installer exits non-zero.
    let (code, err, calls, _) = run_recipe("badinstall", "echo 'exit 1' > \"$4\"");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("vibe: install failed"), "{err}");
    assert!(calls.is_empty(), "{calls}");
}

#[test]
fn recipe_runs_the_cloud_install() {
    let (code, err, calls, _) = run_recipe("ok", &fake_installer(true, "exit 0"));
    assert_eq!(code, 0, "{err}");
    assert!(
        calls.contains("install --claude-cloud"),
        "the plugin step must run: {calls:?} / {err}"
    );
    assert!(!err.contains("install failed"), "{err}");
}

#[test]
fn recipe_skips_a_version_that_predates_cloud() {
    // The capability check, not a version compare: an older release answers
    // `install --help` without the flag, and the session must still start.
    let (code, err, calls, _) = run_recipe("predates", &fake_installer(false, "exit 0"));
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains("predates --claude-cloud; plugin skipped"),
        "{err}"
    );
    assert!(!calls.contains("install --claude-cloud"), "{calls:?}");
}

#[test]
fn recipe_exits_zero_when_the_plugin_step_fails() {
    let (code, err, calls, _) = run_recipe("pluginfail", &fake_installer(true, "exit 1"));
    assert_eq!(code, 0, "{err}");
    assert!(calls.contains("install --claude-cloud"), "{calls:?}");
    assert!(err.contains("vibe: plugin step failed"), "{err}");
}

#[test]
fn readme_does_not_claim_no_release() {
    let text = readme();
    for s in [
        "No release has been published",
        "returns 404",
        "has nothing to download",
        "starts working the day",
    ] {
        assert!(!text.contains(s), "README still says {s:?}");
    }
    let install = &text[text.find("## Install").expect("Install section")..];
    let curl = install.find("curl -fsSL").expect("two-line install");
    let src = install.find("--from-source").expect("from-source fallback");
    assert!(
        curl < src,
        "two-line install must come before --from-source"
    );
}

#[test]
fn readme_lists_the_github_hosts() {
    let text = readme();
    let section = &text[text.find(HEADING).expect("recipe heading")..];
    let section = &section[..section
        .find("\n**Hosts and scope.**")
        .unwrap_or(section.len())];
    for h in [
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
        "raw.githubusercontent.com",
    ] {
        assert!(section.contains(h), "recipe section lacks {h:?}");
    }
}

// tooling-skill-reliability/4: custom target directories are builds; copied binaries are installs.
#[test]
fn build_detection_uses_actual_profile_location() {
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_vibe"));
    assert!(vibe::cmd::common::in_build_dir(exe), "{}", exe.display());
    assert!(vibe::cmd::common::in_build_dir(
        &exe.canonicalize().unwrap()
    ));
    assert!(!vibe::cmd::common::in_build_dir(std::path::Path::new(
        "/tmp/target/installed/vibe"
    )));
}

// tooling-skill-reliability/4: the extended version identifies a source build.
#[test]
fn long_version_reports_revision_when_available() {
    let output = Command::new(env!("CARGO_BIN_EXE_vibe"))
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("revision"), "{text}");
}

// tooling-skill-reliability/4: the pinned bootstrap command names ONE release in
// all three places it can name one — the tag the script is fetched from, the
// `--version` it is asked to install, and the sentence that says which release
// this command installs. A release that moves one copy and not the others still
// reads fine and installs something else, so the copies are pinned to each other.
// The version itself is deliberately not spelled here: a literal (what this test
// used to hold) goes stale on the next bump and reddens a correct release.
#[test]
fn release_recipe_pins_one_consistent_release() {
    let text = readme();
    let command = text
        .lines()
        .find(|line| line.contains("install.sh | sh -s -- --version"))
        .unwrap_or_else(|| panic!("README has no pinned install command"));
    let prose = text
        .lines()
        .find(|line| line.contains("This pinned command installs release "))
        .unwrap_or_else(|| {
            panic!("README's pinned install command has no sentence naming the release it installs")
        });

    // The version token right after `needle`: digits, dots and any `-`/`+`
    // suffix (a prerelease pin must be compared whole, not truncated to its
    // numeric part), with the sentence's own trailing punctuation trimmed.
    fn after<'a>(line: &'a str, needle: &str, what: &str) -> &'a str {
        let at = line
            .find(needle)
            .unwrap_or_else(|| panic!("{what} is missing from: {line}"));
        let rest = &line[at + needle.len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(rest.len());
        rest[..end].trim_end_matches(['.', '-', '+'])
    }

    // The URL's last path segment before `/install.sh` is the tag, `v<version>`.
    let path = &command[..command
        .find("/install.sh")
        .unwrap_or_else(|| panic!("the pinned command does not fetch install.sh: {command}"))];
    let tag = path
        .rsplit('/')
        .next()
        .and_then(|segment| segment.strip_prefix('v'))
        .unwrap_or_else(|| {
            panic!("the install URL has no `v<version>` tag before /install.sh: {command}")
        });
    let installed = after(command, "--version ", "the command's --version");
    let named = after(prose, "installs release ", "the release the sentence names");

    // A parse that found nothing is not agreement.
    assert!(
        tag.contains('.') && installed.contains('.') && named.contains('.'),
        "the pinned command's release could not be read: tag={tag:?} --version={installed:?} \
         prose={named:?}"
    );

    assert_eq!(
        tag, installed,
        "the script is fetched from tag v{tag} but --version asks it to install \
         {installed}: {command}"
    );
    assert_eq!(
        tag, named,
        "the command installs v{tag} but the sentence above it says release \
         {named}: {prose}"
    );
}

#[path = "../build_path.rs"]
mod build_path;

// tooling-skill-reliability/4: both Cargo layouts and split roots map to artifacts.
#[test]
fn cargo_build_layout_maps_to_artifact_profile() {
    use std::path::Path;
    assert_eq!(
        build_path::profile_dir(Path::new("/cargo/target/debug/build/vibe-hash/out")).as_deref(),
        Some(Path::new("/cargo/target/debug"))
    );
    assert_eq!(
        build_path::profile_dir(Path::new("/cargo/intermediates/debug/build/vibe/hash/out"))
            .as_deref(),
        Some(Path::new("/cargo/intermediates/debug"))
    );
    assert_eq!(
        build_path::profile_dir(Path::new(
            "/cargo/intermediates/aarch64-linux/release/build/vibe/hash/out"
        ))
        .as_deref(),
        Some(Path::new("/cargo/intermediates/aarch64-linux/release"))
    );
    assert!(build_path::profile_dir(Path::new("/wrong/out")).is_none());
}

// tooling-skill-reliability/4: only Cargo's profile marker, not a directory name, proves a split build.
#[test]
fn cargo_artifact_marker_is_scoped_to_its_profile() {
    let root = scratch("artifact-profile");
    let target = root.join("target");
    let profile = target.join("debug");
    let deps = profile.join("deps");
    let relocated = root.join("installed");
    fs::create_dir_all(&deps).unwrap();
    fs::create_dir_all(&relocated).unwrap();
    assert!(!vibe::cmd::common::in_build_dir(&target.join("vibe")));
    assert!(!vibe::cmd::common::in_build_dir(&relocated.join("vibe")));
    fs::write(profile.join(".cargo-artifact-lock"), "").unwrap();
    assert!(vibe::cmd::common::in_build_dir(&profile.join("vibe")));
    assert!(vibe::cmd::common::in_build_dir(&deps.join("vibe")));
    assert!(!vibe::cmd::common::in_build_dir(&target.join("vibe")));
    assert!(!vibe::cmd::common::in_build_dir(&relocated.join("vibe")));
}

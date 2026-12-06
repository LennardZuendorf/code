#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The README "Claude Code on the web" recipe and the Install wording
//! (cloud-install/12, cloud-install/16).
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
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

/// The recipe's `claude` probe looks under `/opt/*/bin`, which on a host with a real `claude`
/// finds it. The harness points that glob at an empty directory instead; the recipe users run
/// is untouched. Fails when the recipe no longer holds the probe, so the swap cannot go stale.
fn hermetic(recipe: &str, opt: &Path) -> String {
    const PROBE: &str = "/opt/*/bin";
    assert!(recipe.contains(PROBE), "recipe lost its {PROBE} probe");
    fs::create_dir_all(opt).unwrap();
    recipe.replace(PROBE, &format!("{}/*/bin", opt.display()))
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

/// Run the recipe with a clean env: PATH holds a few coreutils and a fake curl, plus a fake
/// `claude` when `claude` is set. Returns the exit code and stderr; the fake `vibe` the installer
/// leaves logs its `install` calls to `$HOME/calls`, read back as the third value.
fn run_recipe_with(name: &str, curl_body: &str, claude: bool) -> (i32, String, String) {
    let (code, err, calls, _) = run_recipe_full(name, curl_body, claude, false);
    (code, err, calls)
}

/// As [`run_recipe_with`], with an optional fake `cargo` that logs its argv to `$HOME/cargo-calls`
/// (read back as the fourth value).
fn run_recipe_full(
    name: &str,
    curl_body: &str,
    claude: bool,
    cargo: bool,
) -> (i32, String, String, String) {
    let dir = scratch(name);
    let bin = dir.join("bin");
    let home = dir.join("home");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&home).unwrap();
    for t in ["mktemp", "rm", "sh", "grep", "chmod", "mkdir", "cat"] {
        symlink(tool(t), bin.join(t)).unwrap();
    }
    let curl = bin.join("curl");
    fs::write(&curl, format!("#!/bin/sh\n{curl_body}\n")).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    if claude {
        let fake = bin.join("claude");
        fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    }
    if cargo {
        let fake = bin.join("cargo");
        fs::write(&fake, "#!/bin/sh\necho \"$*\" >> \"$HOME/cargo-calls\"\n").unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let script = dir.join("recipe.sh");
    fs::write(&script, hermetic(&recipe(), &dir.join("opt"))).unwrap();
    let out = Command::new(tool("bash"))
        .arg(&script)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", &bin)
        .env("VIBE_RELEASE_BASE", "http://127.0.0.1:9/unreachable")
        .output()
        .unwrap();
    let calls = fs::read_to_string(home.join("calls")).unwrap_or_default();
    let cargo_calls = fs::read_to_string(home.join("cargo-calls")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        calls,
        cargo_calls,
    )
}

fn run_recipe(name: &str, curl_body: &str) -> (i32, String) {
    let (code, err, _) = run_recipe_with(name, curl_body, false);
    (code, err)
}

/// A fake download whose installer leaves a `vibe` whose `install --help` does (or does not)
/// mention `--claude-cloud`, and which logs every other call.
fn fake_installer(has_cloud: bool) -> String {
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
if [ \"$*\" = \"install --help\" ]; then echo '{help}'; exit 0; fi\n\
echo \"$*\" >> \"$HOME/calls\"\n\
VIBE\n\
chmod +x \"$HOME/.local/bin/vibe\"\n\
INSTALLER"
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
fn recipe_exits_zero_without_claude_and_without_network() {
    // Download fails: the unreachable host.
    let (code, err) = run_recipe("nonet", "exit 6");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("vibe: release download failed"), "{err}");

    // Download works but the installer fails.
    let (code, err) = run_recipe("badinstall", "echo 'exit 1' > \"$4\"");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("vibe: release download failed"), "{err}");

    // Installer works, no `claude` on PATH: plugin step is skipped.
    let (code, err) = run_recipe("noclaude", "echo 'exit 0' > \"$4\"");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("vibe: claude CLI not on PATH"), "{err}");
}

// cloud-install/12 review B1: the pinned release may predate `--claude-cloud`.
#[test]
fn recipe_skips_a_vibe_that_predates_cloud() {
    let (code, err, calls) = run_recipe_with("nocloud", &fake_installer(false), true);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("predates --claude-cloud; skipped"), "{err}");
    assert!(!calls.contains("install --claude-cloud"), "{calls}");

    let (code, err, calls) = run_recipe_with("hascloud", &fake_installer(true), true);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("predates"), "{err}");
    assert!(calls.contains("install --claude-cloud"), "{calls}");
}

#[test]
fn recipe_pins_the_workspace_version() {
    let r = recipe();
    let want = format!("VIBE_VERSION={}\n", env!("CARGO_PKG_VERSION"));
    assert!(r.contains(&want), "recipe must pin {want:?}:\n{r}");
    assert!(r.contains("vibe install --claude-cloud"), "{r}");
    assert!(!r.contains("--global"), "{r}");
    assert!(r.trim_end().ends_with("exit 0"), "{r}");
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

// cloud-install/17 (T11): V4 failed, so a failed release download falls back to a git build.
#[test]
fn recipe_falls_back_to_a_git_build_when_the_release_fails() {
    let (code, err, _, cargo) = run_recipe_full("gitfallback", "exit 22", false, true);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("trying a git build"), "{err}");
    let want = format!(
        "install --locked --git https://github.com/LennardZuendorf/vibe --tag v{} --root ",
        env!("CARGO_PKG_VERSION")
    );
    let line = cargo.lines().next().unwrap_or_default();
    assert!(line.starts_with(&want), "{cargo:?}");
    assert!(line.ends_with("/home/.local vibe"), "{cargo:?}");
    assert_eq!(cargo.lines().count(), 1, "{cargo:?}");
}

#[test]
fn recipe_without_cargo_exits_zero_with_a_note() {
    let (code, err, _, cargo) = run_recipe_full("nocargo", "exit 22", false, false);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("session continues without vibe"), "{err}");
    assert!(cargo.is_empty(), "{cargo:?}");
}

#[test]
fn recipe_skips_the_git_build_when_the_release_works() {
    let (code, err, _, cargo) = run_recipe_full("relok", "echo 'exit 0' > \"$4\"", false, true);
    assert_eq!(code, 0, "{err}");
    assert!(cargo.is_empty(), "{cargo:?}");
    assert!(!err.contains("git build"), "{err}");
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
        "package registries",
    ] {
        assert!(section.contains(h), "recipe section lacks {h:?}");
    }
}

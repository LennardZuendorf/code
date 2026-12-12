# Unified Homebrew Publishing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every stable release of vibe, shards or proxy lands in `LennardZuendorf/homebrew-tap` automatically, through one tap-owned reconciler that runs each product's tag-pinned renderer.

**Architecture:** A product publishes its GitHub release, then sends a required `repository_dispatch` to the tap. The tap's `publish.yml` reconciles every project:
- A token-free `render` job checks out `<project>@v<version>`, downloads the release assets and runs `packaging/homebrew/render <release-dir> <out-dir>`, then validates the output.
- A `pr` job, holding the PAT, pushes `publish/<repo>`, opens the PR and enables squash auto-merge.
- The aggregate `verify` check gates the merge.

**Tech Stack:** GitHub Actions; Node ≥ 20 ESM scripts with no dependencies (`node --test`) in the tap. Each product keeps its own renderer: bash/awk for vibe, Node for shards, Python for proxy.

**Spec:** `docs/superpowers/specs/2026-12-12-unified-homebrew-publishing-design.md` (vibe repo, rev 3)

## Global Constraints

- Branch in every repo: `claude/clever-gauss-h43wu9`. Never push to `main`. Open no PRs unless asked.
- Entry point contract: `packaging/homebrew/render <release-dir> <out-dir>`.
  - It is executable, uses no network and reads no token.
  - It writes only `Formula/<token>.rb` / `Casks/<token>.rb` under `<out-dir>`.
  - It exits non-zero on any error.
- Tap secret: `HOMEBREW_TAP_TOKEN`, a fine-grained PAT on the tap only, with `Contents: read and write` and `Pull requests: read and write`. The same secret name is used in all four repos.
  - Only the tap's `pr` job and each product's notify step read it.
  - The `render` job has no secrets: `permissions: contents: read`, `persist-credentials: false`.
- Notify step:
  - It runs after the release is public.
  - A missing token or a failed call means `::error::` and exit 1.
  - The payload is `event_type=release`, `client_payload[project]=<owner/repo>`.
- Every reconciler run covers **all** projects. The payload is only a log label.
- Formula version is read from its URL (`/releases/download/v<ver>/`), never from a `version` stanza, because `brew audit --strict` rejects a redundant stanza. Cask version is read from `version "<ver>"`.
- Stable only (`releases/latest`), and the tap never moves to an older version.
- shards-cli and the shards cask share one PR, `publish/shards`.
- Commits: `type(scope): subject`, ≤ 50 chars, lowercase. Run `actionlint` after every workflow edit. Use step names, not line numbers, when editing workflows.

## Review Focus

- Two projects merge close together. Each merge's `push` run (PAT-merged, so it triggers) rebuilds the other branch on the new `main`. Covered by Task 1 (proves it) and Task 4 (`push` trigger).
- Three dispatches arrive while a run is in progress, so pending runs get replaced. The surviving run still reconciles all three. Covered by Task 4 (`planAll` ignores the payload).
- The release tag has no `packaging/homebrew/render`, or the renderer fails. The run fails, naming the project and stderr. Covered by Task 4.
- The renderer emits a URL for another repo or version, or a sha not in `SHA256SUMS`. Validation fails the run. Covered by Task 3.
- A rerun with nothing new pushes nothing and re-triggers no checks, but a branch left behind by another merge is rebuilt. Covered by Task 4 (`upToDate`).

---

### Task 1: Spike — prove PAT → PR → checks → auto-merge → push on the real tap

**Files:** none kept. Throwaway branch `spike/publish` on the tap.

- [ ] **Step 1:** Owner prerequisites: tap "Allow auto-merge" on, and `HOMEBREW_TAP_TOKEN` stored in the tap.
- [ ] **Step 2:** Push `spike/publish` carrying `.github/workflows/spike.yml` (`on: push: branches [spike/publish]`). The workflow uses the PAT to:
  - commit a README whitespace change on branch `spike/pr`;
  - open a PR to `main`;
  - run `gh pr merge --auto --squash`.
- [ ] **Step 3:** Expected:
  - `Verify tap` runs on the PR (a `pull_request` event);
  - the required check passes;
  - the PR auto-merges;
  - `Verify tap` then runs on `push` to `main`.

  If the ruleset flag `require_extra_approval_for_unattributed_changes` blocks the merge, stop and report it to the owner. The fix is to remove the flag or use a GitHub App token.
- [ ] **Step 3b:** In the spike workflow, also run `brew fetch --force --cask --os=all --arch=all LennardZuendorf/tap/shards` and `--os=macos`, and record which form works for Task 5.
- [ ] **Step 4:** Revert the README change in a second spike PR, delete the spike branches and record the result in the design's Risk section.

### Task 2: Render entry point in each product

Each product adds `packaging/homebrew/render`, a POSIX `sh` script with `set -eu`, and its test. No product deletes anything in this task.

Every entry point resolves its own checkout, `root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)`, and calls its renderer as `"$root/scripts/…"`. It also makes `$1`/`$2` absolute before use. Every test runs the entry point **from a different directory** (`cd "$tmp"`) with relative arguments.

**Files and behaviour:**
- **vibe:** `packaging/homebrew/render` runs `mkdir -p "$2/Formula"` and then `sh "$root/scripts/release/homebrew.sh" "$1" "$2" --dry-run > "$2/Formula/vibe-kit.rb"`. Dry-run mode prints the formula on stdout and skips the tap-checkout checks (`homebrew.sh` exits before its `.git`/`Formula` checks). Remove a partial file on failure. Test: add a case to `tests/release-homebrew.sh` that runs `render` on the existing fixture dist and asserts that exactly `Formula/vibe-kit.rb` exists and that its url+sha lines match the fixture `SHA256SUMS`.
- **shards:** `packaging/homebrew/render` runs `node "$root/scripts/release/homebrew.mjs" "$1" "$2" stable`. Test in `homebrew.test.mjs`: running `render` on the existing test manifest fixture writes `Formula/shards-cli.rb` and `Casks/shards.rb`, including the daemon install line.
- **proxy:** add a `render VERSION SHA256SUMS OUT_DIR` mode to `scripts/update-homebrew.py` that writes only `OUT_DIR/Formula/rproxy.rb` from `formula()`, without reading any registry. `packaging/homebrew/render` reads the version from the `rproxy-<v>-` names in `$1/SHA256SUMS` and calls that mode. Test in `scripts/test_update_homebrew.py`: `render` writes exactly the formula `formula(version, sums)` returns.

- [ ] **Step 1:** Write each failing test. **Step 2:** Run it and see it fail (`bash tests/release-homebrew.sh`; `node --test scripts/release/homebrew.test.mjs`; `python3 -m unittest scripts/test_update_homebrew.py`).
- [ ] **Step 3:** Add the scripts with `chmod +x`. **Step 4:** Tests pass. **Step 5:** Commit in each repo: `feat(release): add homebrew render entry point`.

### Task 3: Tap validation library

**Files:** Create `scripts/release-files.mjs` and `scripts/release-files.test.mjs`. Rename `scripts/check-rproxy-version{,.test}.mjs` to `scripts/check-release-order{,.test}.mjs`. Modify `scripts/check-tap.mjs` and `scripts/check-tap.test.mjs`.

**Interfaces (produced):**
- `parseSums(text): Map<filename, sha256>`.
- `fileVersion(type: 'formula'|'cask', text): string` throws when it cannot read a version.
  - For a formula, every `url` must carry the same `/releases/download/v<ver>/`.
  - For a cask, it reads `version "<ver>"`.
- `urlShaPairs(type, text): Array<{url, sha256}>`.
  - For a cask, it expands `#{version}` and `#{arch}` using the `arch arm:/intel:` values, and the matching `sha256 arm:/intel:`.
- `validateRendered({project, version, files: [{path, text}], sums, packages}): void`. It throws when:
  - a path is not registered to `project`, or a registered package of `project` is missing;
  - `fileVersion` ≠ `version`;
  - a url does not start with `https://github.com/<project>/releases/download/v<version>/`;
  - a sha does not equal `sums.get(basename(url))`.
- `checkRelease(pkg, baseText|null, candidateText|null)` throws on removal, on an older version, or on same-version url/sha drift. It reuses `fileVersion` and `urlShaPairs`.
- `check-tap.mjs check` runs `checkRelease` for **every** registered package. The base is the PR base SHA on `pull_request`, else `git merge-base HEAD origin/main` (fetch `main` with `--depth=50` if needed).

- [ ] **Step 1: Failing tests.**
  - Copy the real `SHA256SUMS` of shards v0.5.1, vibe v0.5.0 and v0.6.1, and proxy v0.1.0 to `scripts/fixtures/sums/<project>-<version>.txt`.
  - `validateRendered` accepts today's `Formula/rproxy.rb`, `Formula/shards-cli.rb` with `Casks/shards.rb`, and `Formula/vibe-kit.rb` at their own versions.
  - It rejects a changed sha (`/sha256 mismatch/`), a url to `LennardZuendorf/vibe` under project proxy (`/foreign url/`), a missing cask in a shards set (`/missing Casks\/shards.rb/`), and a version ≠ tag (`/version/`).
  - `checkRelease` rejects removal, an older version and same-version drift for vibe-kit and the shards cask, and the existing rproxy cases pass unchanged.
  - `fileVersion('formula', …)` throws when two urls disagree.
  - `urlShaPairs('cask', <the unmodified committed Casks/shards.rb>)` returns exactly the two `Shards-0.5.1-<triple>.dmg` urls with the shas from the shards v0.5.1 sums. This covers the two-line `sha256 arm:/intel:` layout and `#{version}`/`#{arch}` expansion.
  - A cask whose `sha256` keys differ from its `arch` keys → throws `/arch keys/`.
- [ ] **Step 2:** Run `node --test scripts/*.test.mjs` and see the new tests fail. **Step 3:** Implement. **Step 4:** Tests pass. **Step 5:** Commit `feat(tap): validate release files for every package`.

### Task 4: Reconciler

**Files:** Create `scripts/publish.mjs`, `scripts/publish.test.mjs` and `.github/workflows/publish.yml`.

**Interfaces:**
- Consumes `validateRendered`, `fileVersion` and `parseSums` (Task 3).
- Produces the pure function `planAll({packages, latest: Map<project, release|null>, current: Map<token, version>}): Array<{project, action: 'render'|'close'|'none'|'error', version?, reason?}>`. It groups packages by `project`; a project's current version is its packages' versions, which must all agree, otherwise `error`.
  - `latest` missing or not `v<MAJOR.MINOR.PATCH>` → `error`.
  - newer → `render`; equal → `close`; older → `none`, with reason `tap is newer`.
- Produces `branchFor(project) = 'publish/' + repoName`.
- Produces `exitCodeFor(results)`, which is 1 if any result is `error`.
- Produces `upToDate(branchRef, mainRef, candidateTree): boolean`. It is true only when the remote branch exists, its tree equals `candidateTree` (the tree of `origin/main` plus the rendered files, via `git write-tree`), **and** its parent commit is `mainRef`. A branch that is byte-identical in the files but based on an older `main` is not up to date.
- CLI subcommands:
  - `node scripts/publish.mjs plan`: reads `releases/latest` per project through `gh api` using the job's read-only `GITHUB_TOKEN`, reads current versions from the checkout, and prints the JSON plan to `$GITHUB_OUTPUT` as `matrix` (the `render` entries) and as `close`.
  - `node scripts/publish.mjs validate <project> <version> <out-dir> <SHA256SUMS>`. It throws on any file in `<out-dir>` that is not a path registered to `<project>`, then calls `validateRendered`.
  - `node scripts/publish.mjs pr <project> <version> <out-dir>`. It runs `git checkout -B <branch> origin/main` and copies the files. If `upToDate` it makes no push, otherwise it commits `chore: release <repo> <version>` and runs `git push --force`. It then opens the PR if missing (`gh api POST /pulls`), then `gh pr merge --auto --squash`.
  - `node scripts/publish.mjs close <project>`: closes an open `publish/<repo>` PR with a comment. It also closes open PRs from the legacy product writers, whose heads match `release/<repo>-*`.

**`publish.yml` jobs:**
- **Triggers:** `repository_dispatch: types [release]`, `workflow_dispatch` and `push: branches [main]`. `concurrency: {group: publish, cancel-in-progress: false}`. Top-level `permissions: contents: read`.
- `plan`: runs on ubuntu-latest with `GH_TOKEN: ${{ github.token }}` (read-only; public repos). Checks out the tap and runs `plan`. Outputs `matrix` and `close`.
- `render`: `if: needs.plan.outputs.matrix != '[]'`, matrix over `plan.matrix`, `fail-fast: false`, `permissions: contents: read`. It never sees the PAT.
  - checks out `${{ matrix.project }}` at ref `v${{ matrix.version }}` into `src/` with `persist-credentials: false`;
  - a download step (`GH_TOKEN: ${{ github.token }}`, read-only, set on this step only) fetches every asset of the release into `$PWD/rel` through `browser_download_url`;
  - checks that `src/packaging/homebrew/render` exists. If it does not, `::error::<project> v<version> has no packaging/homebrew/render` and the leg fails;
  - runs `src/packaging/homebrew/render "$PWD/rel" "$PWD/out"` with no token in the environment;
  - uploads `out/` as artifact `rendered-<repo>`.

  Product code runs only in this job, so nothing produced here is trusted.
- `pr`: `needs: [plan, render]`, `if: always() && needs.plan.outputs.matrix != '[]'`, matrix over `plan.matrix`, `fail-fast: false`. `HOMEBREW_TAP_TOKEN` is used as `GH_TOKEN` and as the checkout token. It runs no product code. Steps:
  - download `rendered-<repo>`, with `continue-on-error`. If it is missing, the leg prints a notice and stops: that project's render leg already failed and reported it. Other projects proceed, because `needs` on a matrix reports the legs together;
  - download `SHA256SUMS` itself (`browser_download_url`);
  - run `publish.mjs validate`, which allows only the paths registered to that project, rejects any other file in the artifact, and runs `validateRendered`;
  - run `publish.mjs pr`.
- `result`: `needs: [render, pr, close]`, `if: always()`. It fails only when a needed job's result is `failure` or `cancelled`, never on `skipped`. So the run is red for a broken project while the others still merge, and a run with nothing to do is green.
- `close`: a single job, not a matrix, `if: needs.plan.outputs.close != '[]'`. One step loops over `plan.close` and runs `publish.mjs close` per project (PAT).

- [ ] **Step 1: Failing tests for `planAll`:**
  - vibe 0.6.1 vs 0.5.0 → `render`;
  - shards equal → `close`;
  - shards with cli 0.5.1 and cask 0.5.0 → `error` with `/disagree/`;
  - a missing release → `error`;
  - a `v1.0.0-rc.1` latest → `error`;
  - an older release → `none`;
  - the same inputs plus a dispatch label give the same plan.

  Also test `exitCodeFor`, `branchFor('LennardZuendorf/shards') === 'publish/shards'`, and `upToDate` on temp git repos. Cover three cases: same files with the same parent → true; same files with an older parent → false, the stale-branch case; different files → false.
- [ ] **Step 2:** Tests fail. **Step 3:** Implement. **Step 4:** Tests pass. Run `actionlint .github/workflows/publish.yml` and see it clean.
- [ ] **Step 5:** Run `node scripts/publish.mjs plan` locally. Expected: vibe `render 0.6.1` if PR #10 is unmerged, otherwise `close` or `none` for all.
- [ ] **Step 6:** Commit `feat(tap): reconcile releases into auto-merge prs`.

### Task 5: Gate, post-merge proof, docs (tap)

**Files:** Modify `.github/workflows/verify.yml` and `README.md`.

- [ ] **Step 1: `verify.yml` changes.**
  - Add job `fetch`, runs on macos-15, `HOMEBREW_NO_AUTO_UPDATE=1`. It uses the same local-tap step as the other jobs (`brew tap --custom-remote LennardZuendorf/tap "$GITHUB_WORKSPACE"`, then `brew trust` when available). For each formula it runs `brew fetch --force --os=all --arch=all LennardZuendorf/tap/<token>`. For each cask it runs `brew fetch --force --cask --os=macos --arch=all …`, or `--os=all` if Task 1 shows Linux is accepted for a macOS-only cask.
  - Add job `verify`: `needs: [registry, load, audit, install, fetch]`, `if: always()`. It fails unless every `needs.*.result == 'success'`.
  - Add job `public-install`, `if: github.event_name == 'push'`, with checkout `fetch-depth: 2`. It lists the changed `Formula/*.rb` and `Casks/*.rb` in `HEAD^..HEAD`, then for each runs `brew tap LennardZuendorf/tap` (from GitHub), `brew trust` where available, `brew install` and `brew test`. Formulae run on ubuntu-24.04 and macos-15; the cask runs on macos-15 and is installed and then uninstalled.
- [ ] **Step 2:** `actionlint` clean. Then `node scripts/check-tap.mjs check` and `node --test scripts/*.test.mjs` both pass.
- [ ] **Step 3: README.**
  - Replace "Release ordering protection" with "How releases arrive". It covers the render contract, the notification, the `publish.yml` jobs, manual recovery with `gh workflow run publish.yml`, and owner settings: auto-merge, the PAT in four repos, and the required check `verify`.
  - Fix the shards-cli note: Linux x86_64 and arm64.
  - Add rproxy package notes.
- [ ] **Step 4:** Commit `ci(tap): gate merges on full verification`.

### Task 6: vibe — notify instead of push

**Files:**
- `.github/workflows/release.yml`, publish job: replace every step from "Check the tap token" through the tap push loop with one step, "Notify the Homebrew tap" (snippet below).
- `.github/workflows/brew-install.yml`: remove the `release:` trigger and keep `workflow_dispatch`.
- `scripts/release/homebrew.sh` stays, because `render` uses it.
- `tests/release-homebrew.sh`: replace the assertions on the `homebrew.sh dist tap` workflow step (case `wf-render` and its siblings) with assertions that the notify step exists and fails without the token.
- `.gitignore`: add `.vibe/last-inject`.
- `docs/spec/tech/rust/rust-homebrew-tap.md` and `rust-distribution-ci.md`, edited through the spec skill.
- `CHANGELOG.md`.

Do **not** change `SUITE_NAMES`, `ci.yml` or the `homebrew`/`brew-install` suites. They still run.

```yaml
- name: Notify the Homebrew tap
  if: env.PRERELEASE != 'true'
  env: { GH_TOKEN: "${{ secrets.HOMEBREW_TAP_TOKEN }}" }
  run: |
    if [ -z "$GH_TOKEN" ]; then echo "::error::HOMEBREW_TAP_TOKEN is not set; the release is public but the tap was not notified. Add the secret and re-run this job."; exit 1; fi
    gh api repos/LennardZuendorf/homebrew-tap/dispatches -f event_type=release -f 'client_payload[project]=LennardZuendorf/vibe' \
      || { echo "::error::tap dispatch failed; the release is public but the tap was not notified. Re-run this job."; exit 1; }
```
- [ ] **Step 1:** Edits. **Step 2:** `bash tests/run.sh`, the ci.yml shard `VIBE_SUITES='spec oracles contracts literals skills bootstrap release homebrew brew-install' bash tests/run.sh`, `actionlint` and `vibe-spec validate --strict` all green. **Step 3:** Commit `ci(release): notify the tap instead of pushing`.

### Task 7: shards — notify instead of push

Land this immediately after the tap changes (Tasks 3–5). Until then, shards' old writer opens `release/shards-*` PRs, and the reconciler closes them (Task 4 `close`).

**Files:**
- `scripts/release/publish.mjs`:
  - delete `registeredFor`, `publishTap`, `protectedDefaultBranch`, `tapReleaseBranch`, `tapPullRequestBody`, `handOffTapPullRequest`, `pushTapCommit`, `publishTapAttempt` and the `tap` subcommand;
  - keep `tapVersion` and `stableMayAdvance` only if non-tap code still calls them, otherwise delete them and their tests in `publish.test.mjs:69-77` and `homebrew.test.mjs:26-32`;
  - add the subcommand `notify` with the Task 6 semantics and project `LennardZuendorf/shards`.
- `scripts/release/publish.test.mjs`: test `notify` without a token (exit 1, `/HOMEBREW_TAP_TOKEN/`), a failed dispatch (exit 1) and a success (the `gh api` args contain `event_type=release` and `client_payload[project]=LennardZuendorf/shards`). Inject a runner stub, as the existing tests do.
- `.github/workflows/publish.yml`: rename step "Update stable Homebrew tap" to "Notify the Homebrew tap" and make it run `node scripts/release/publish.mjs notify`. The `tap-token` input stays (still `HOMEBREW_TAP_TOKEN`).
- `docs/releases.md`: rewrite the tap sections (token scope, the PR-only model, the re-run instructions) for notify-only, with token scopes as in Global Constraints.
- Spec, through shards' `spec` skill: the release-pipeline feature notes, plus a lesson that the protected tap merges through the tap's own reconciler and products only notify.
- `brew-smoke.mjs`, `homebrew.mjs` and `packaging/homebrew/` are unchanged.

- [ ] **Step 1:** Tests first. **Step 2:** Implement. **Step 3:** `node --test scripts/release/*.test.mjs`, `actionlint` and `vibe-spec validate` all green. **Step 4:** Commit `ci(release): notify the tap instead of pushing`.

### Task 8: proxy — notify instead of PR

**Files:**
- `.github/workflows/release.yml`:
  - delete job `tap`;
  - add a final job `notify` (`needs: [publish, brew-linux-arm]`, push events only) running the Task 6 step with project `LennardZuendorf/proxy`. It notifies after the smoke test, as the old `tap` job did;
  - keep job `brew-linux-arm` unchanged (it still uses `update-homebrew.py update` against a tap checkout).
- Delete `scripts/open-homebrew-pr.sh`.
- `README.md`, the "Release for Homebrew" section: notify-only, with token scopes as in Global Constraints.

- [ ] **Step 1:** Edits. **Step 2:** `python3 -m unittest scripts/test_update_homebrew.py` (as invoked in `release.yml`'s build job), the `ci.yml` test commands and `actionlint` all green; `vibe-spec validate` → 0. **Step 3:** Commit `ci(release): notify the tap instead of a pr`.

### Task 9: End-to-end acceptance (after the owner settings)

- [ ] **Step 1:** With PR #10 merged, run `gh workflow run publish.yml -R LennardZuendorf/homebrew-tap`. Expected: all projects `close`/`none`; `render`, `pr` and `close` are skipped; `result` is green; no PR (idempotent no-op).
- [ ] **Step 2:** Dry-render each product at its branch head from a local tap checkout (`packaging/homebrew/render <downloaded latest release assets> out`), then run `publish.mjs validate`. Expected: valid for the current versions.
- [ ] **Step 3:** At the next real release of any product, the chain is notify → `publish/<repo>` PR → `verify` → auto-merge → `public-install`, with no human step. Record the run links in that product's release notes or PR.

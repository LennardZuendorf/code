# Unified Homebrew Publishing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Any stable release of vibe, shards or proxy lands in `LennardZuendorf/homebrew-tap` automatically through one tap-owned reconciler.

**Architecture:** Products publish a GitHub release (`SHA256SUMS` + `<prefix>-<version>-<target>.<ext>`) and notify the tap with a `repository_dispatch`. A tap workflow renders each file from a tap-owned template, opens one PR per project with squash auto-merge, and dispatches `verify.yml`. An aggregate `verify` check gates the merge.

**Tech Stack:** GitHub Actions, Node ≥ 20 ESM scripts with no dependencies (`node --test`), Homebrew Ruby DSL, `gh api` (REST).

**Spec:** `docs/superpowers/specs/2026-12-12-unified-homebrew-publishing-design.md` (vibe repo)

## Global Constraints

- Branch in every repo: `claude/clever-gauss-h43wu9`. Never push to `main`. Open no PRs unless asked.
- Tap scripts: Node ESM `.mjs`, no npm dependencies, tests via `node --test scripts/*.test.mjs`.
- Tap workflows use `GITHUB_TOKEN` only, with permissions `contents: write`, `pull-requests: write`, `actions: write` (the reconciler only).
- A missing `HOMEBREW_TAP_TOKEN` or a failed dispatch fails the product's notify step (`::error::`, exit 1). The step runs after the release is public, so a rerun of that step recovers. The tap does no polling.
- Stable only: the source is `releases/latest`. The tap never moves to an older version.
- Same-project packages share one PR (`shards-cli` + cask `shards`).
- Commit format per repo: `type(scope): subject`, ≤ 50 chars, lowercase.
- Repo rules apply: shards spec changes go through its `spec` skill and `actionlint` runs after workflow edits; proxy and vibe keep their suites green.

## Review Focus

- A release exists but `SHA256SUMS` is missing or lacks a target → the reconciler opens no PR and its run fails, naming the project and the missing file. With no polling, a quiet skip would leave the tap stale unseen (tests in Task 3 and Task 4 Step 1).
- Two projects release within one run → two independent PRs, and the second rebuilds on `main` after the first merges (Task 4: `push` trigger plus force-rebuild).
- The tap file is already newer than `releases/latest` (a yanked release) → no PR, no downgrade (Task 3).
- `{{…}}` is left in rendered output or a template key is unknown → render throws (Task 2).
- A human edits a tap file by hand at the same version with different shas → `check-release-order` fails (Task 5).

---

### Task 1: Spike — prove the token model on the real tap

**Files:** none committed; throwaway branch `spike/publish-token` on the tap, deleted afterwards.

- [ ] **Step 1:** Ask the owner to apply settings 1–2 from the design (auto-merge, Actions may create PRs).
- [ ] **Step 2:** Push a temporary `.github/workflows/spike.yml` on the spike branch (`workflow_dispatch`) that commits a whitespace-only README change to `spike/pr`, opens a PR with `GITHUB_TOKEN`, runs `gh pr merge --auto --squash`, and runs `gh workflow run verify.yml --ref spike/pr`. `verify.yml` needs `workflow_dispatch` on that branch first.
- [ ] **Step 3:** Confirm the `registry, layout and syntax` check from the dispatched run shows on the PR as satisfied, and that auto-merge merges it.
  Expected: merged. If the ruleset's `require_extra_approval_for_unattributed_changes` blocks the merge, stop and ask the owner for a GitHub App (`APP_ID`/`APP_PRIVATE_KEY` secrets). Task 4 then uses `actions/create-github-app-token@v2` in place of `GITHUB_TOKEN`.
- [ ] **Step 4:** Revert the README change with a normal PR and delete the spike branches. Record the outcome in the design doc's Risks section.

### Task 2: Registry v2 + templates + renderer (tap)

**Files:**
- Modify: `packages.json`, `scripts/check-tap.mjs`, `scripts/check-tap.test.mjs`
- Create: `templates/{rproxy,shards-cli,vibe-kit,shards}.rb.in`, `scripts/render.mjs`, `scripts/render.test.mjs`
- Modify: `Formula/*.rb`, `Casks/shards.rb` (re-rendered: `version` stanza, `#{version}` URLs, `livecheck`)

**Interfaces:**
- Produces: `parseSums(text: string): Map<filename, sha256>`; `render(template: string, pkg: Package, version: string, sums: Map, opts?: {assetBase?: string}): string`; CLI `node scripts/render.mjs <token> <version> <SHA256SUMS path> [--asset-base file:///dir] > out.rb`.
- `Package` = `{token, type, project, platforms, asset, ext, targets, app?}`; `schema_version: 2`.

Registry values (exact):
`rproxy`: asset `rproxy`, ext `tar.gz`, targets `aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu`.
`shards-cli`: asset `shards-cli`, ext `tar.gz`, same four gnu/darwin targets.
`shards`: asset `Shards`, ext `dmg`, targets `aarch64-apple-darwin x86_64-apple-darwin`.
`vibe-kit`: asset `vibe`, ext `tar.gz`, targets darwin ×2 + `aarch64-unknown-linux-musl x86_64-unknown-linux-musl`.

- [ ] **Step 1: Failing tests** in `render.test.mjs`:
  - `render` of each template with the v0.5.1/v0.6.1/v0.1.0 `SHA256SUMS` fixtures (copy the real files into `scripts/fixtures/sums/`) produces files whose url+sha pairs equal today's committed `Formula/*.rb`/`Casks/shards.rb` values for those versions;
  - an unknown placeholder → throws `/unfilled placeholder/`;
  - a target missing from the sums → throws `/missing SHA256SUMS entry for vibe-0.6.1-x86_64-apple-darwin.tar.gz/`;
  - `assetBase: 'file:///tmp/d'` → every url starts with `file:///tmp/d/`.
  - `check-tap.test.mjs`: schema v2 rejects a package without `asset`/`ext`/`targets`, and rejects a missing template for a registered token.
- [ ] **Step 2:** `node --test scripts/*.test.mjs` → the new tests FAIL.
- [ ] **Step 3:** Write the templates from the current files. Keep each file's install/test/caveats/`conflicts_with`/`depends_on` byte-for-byte, add `version "{{VERSION}}"`, write URLs as `.../download/v#{version}/<asset>-#{version}-<target>.<ext>`, use `sha256 "{{SHA256_<target>}}"`, and add `livecheck do url :stable; strategy :github_latest end`. The cask template keeps its existing `arch`/`#{arch}` form with `{{SHA256_aarch64-apple-darwin}}`/`{{SHA256_x86_64-apple-darwin}}`. Implement `render.mjs` and the v2 checks.
- [ ] **Step 4:** Re-render the four committed files at their current versions and commit them. Tests pass. Run `ruby -c` on each file.
- [ ] **Step 5:** Commit `feat(tap): add templates and shared renderer`.

### Task 3: Release resolution (tap, pure logic)

**Files:** Create `scripts/resolve.mjs`, `scripts/resolve.test.mjs`

**Interfaces:**
- Consumes: Task 2 `render`, `parseSums`.
- Produces: `planProject({project, packages, latest, sumsText, current}): {action: 'publish'|'close'|'none'|'skip', version?, files?: [{path, content}], reason?}`, where `latest` = the release JSON (`tag_name`, `draft`, `prerelease`), `current` = `Map<token, version>` read from `main`; `currentVersion(fileText): string`.

- [ ] **Step 1: Failing tests:**
  - latest `v0.6.1` vs current `0.5.0` → `publish` with one file `Formula/vibe-kit.rb`;
  - shards: one plan with both `Formula/shards-cli.rb` and `Casks/shards.rb`;
  - equal → `close`;
  - latest older than current → `none` with reason `/tap is newer/`;
  - `prerelease: true` or a tag that is not `v<semver>` → `skip`;
  - `sumsText` null → `skip` with reason `/no SHA256SUMS/`;
  - sums missing one target → `skip` (renderer error surfaced as reason);
  - `currentVersion` reads `version "0.5.1"`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement with a numeric semver comparison (reuse the BigInt compare from `check-rproxy-version.mjs`). **Step 4:** PASS. **Step 5:** Commit `feat(tap): plan releases per project`.

### Task 4: Reconciler workflow + IO (tap)

**Files:** Create `scripts/publish.mjs` (IO shell around `planProject`), `.github/workflows/publish.yml`; Modify `scripts/check-tap.mjs` (`TAP_OWNED` allowlist: `templates`).

**Interfaces:**
- Consumes: Task 3 `planProject`, `currentVersion`.
- `node scripts/publish.mjs [--project owner/repo] [--dry-run]`. For each project: `gh api repos/<p>/releases/latest`, then fetch `SHA256SUMS` from the release `assets[].browser_download_url`, then plan. On `publish`: `git checkout -B publish/<repo-name> origin/main`, write files, commit `chore: release <repo-name> <version>` as `github-actions[bot]`, `git push --force origin publish/<repo-name>`, open the PR (`gh api repos/:tap/pulls` POST) if none is open, then `gh pr merge --auto --squash`, then `gh workflow run verify.yml --ref publish/<repo-name>`. On `close`: close the open `publish/<repo-name>` PR with a comment. A failure or a `skip` on one project prints `::error::` with the project and reason; the loop continues, and the exit is non-zero at the end.
- Workflow triggers: `repository_dispatch: types [release]` (payload `project` → `--project`), `workflow_dispatch` (input `project`, optional; manual recovery), `push: branches [main]` (rebuilds open `publish/*` branches that fell behind). No `schedule`. `concurrency: {group: publish, cancel-in-progress: false}`.

- [ ] **Step 1:** Add tests to `resolve.test.mjs`: `branchFor('LennardZuendorf/shards') === 'publish/shards'`; `exitCodeFor([{action:'none'},{action:'skip'}]) === 1`; `exitCodeFor([{action:'publish'},{action:'close'}]) === 0`. Run → FAIL, then implement → PASS.
- [ ] **Step 2:** `node scripts/publish.mjs --dry-run` locally with `GH_TOKEN` → prints `vibe: publish 0.6.1` if PR #10 is still unmerged, otherwise `none` for all three.
- [ ] **Step 3:** `actionlint .github/workflows/publish.yml` → clean.
- [ ] **Step 4:** Commit `feat(tap): reconcile releases into auto-merge PRs`.

### Task 5: Generic release-order guard + aggregate gate (tap)

**Files:** Rename `scripts/check-rproxy-version{,.test}.mjs` → `scripts/check-release-order{,.test}.mjs`; Modify `scripts/check-tap.mjs`, `.github/workflows/verify.yml`, `README.md`.

**Interfaces:** `checkRelease(pkg: Package, base: string|null, candidate: string|null)`; `checkTap(root, env)` iterates over all registry packages. Base = the PR base SHA on `pull_request`, else `git merge-base HEAD origin/main` (fetch `main` if absent).

- [ ] **Step 1: Failing tests:** for `vibe-kit` and the `shards` cask: removal → throws; older version → throws; same version with a changed sha → throws `/same-version .* drift/`; newer version → ok; a new package with base null → ok. Port the existing rproxy cases unchanged.
- [ ] **Step 2:** FAIL → implement (derive the url+sha set by rendering the URL pattern from `Package`, not a hardcoded rproxy regex) → PASS.
- [ ] **Step 3:** `verify.yml`: add `workflow_dispatch:`; add job `verify` (`needs: [registry, load, audit, install]`, `if: always()`, which fails unless every need is `success`); add job `public-install` on `push` to `main` that taps `LennardZuendorf/tap` from GitHub, not the workspace, and runs install + test for the files changed in `HEAD^..HEAD` (formulae on ubuntu-24.04 + macos-15; the cask on macos-15). `actionlint` clean.
- [ ] **Step 4:** README: replace "Release ordering protection" with "How releases arrive" (contract, dispatch, manual `workflow_dispatch` recovery, owner settings 1–3 including the required check `verify`); fix the stale shards-cli Linux note; add rproxy notes.
- [ ] **Step 5:** Commit `feat(tap): guard release order for every package`.

### Task 6: vibe — stop writing the tap

**Files:** Modify `.github/workflows/release.yml` (replace the publish-job steps "Check the tap token" through the push loop, lines ~248-335, with one dispatch step), `.github/workflows/brew-install.yml` (drop the `release:` trigger and keep `workflow_dispatch`), `scripts/release/homebrew.sh` (remove `tap` mode and keep `render` only if `tests/release-homebrew.sh` still needs it, otherwise delete both and drop `homebrew` from `tests/run.sh` `SUITE_NAMES`), `packaging/homebrew/` (delete; the template now lives in the tap), `docs/spec/tech/rust/rust-homebrew-tap.md` and `rust-distribution-ci.md` (through the spec skill, Strategy row), `CHANGELOG.md`.

Dispatch step (exact behaviour):
```yaml
- name: Notify the Homebrew tap
  if: env.PRERELEASE != 'true'
  env: { GH_TOKEN: "${{ secrets.HOMEBREW_TAP_TOKEN }}" }
  run: |
    if [ -z "$GH_TOKEN" ]; then echo "::error::HOMEBREW_TAP_TOKEN is not set; the release is public but the tap was not notified. Add the secret and re-run this job."; exit 1; fi
    gh api repos/LennardZuendorf/homebrew-tap/dispatches -f event_type=release -f 'client_payload[project]=LennardZuendorf/vibe' \
      || { echo "::error::tap dispatch failed; the release is public but the tap was not notified. Re-run this job."; exit 1; }
```
- [ ] **Step 1:** Make the edits. **Step 2:** `bash tests/run.sh` → green; `actionlint` clean; `vibe-spec validate --strict` → 0. **Step 3:** Commit `ci(release): hand homebrew publishing to the tap`.

### Task 7: shards — stop writing the tap

**Files:** Modify `scripts/release/publish.mjs` (delete `registeredFor`, `publishTap`, `protectedDefaultBranch`, `tapReleaseBranch`, `tapPullRequestBody`, `handOffTapPullRequest`, `pushTapCommit`, `publishTapAttempt`, `tapVersion` and the `tap` subcommand; add a `notify` subcommand with the Task 6 dispatch semantics), `scripts/release/publish.test.mjs`, `.github/workflows/publish.yml:92-97` (step → `node scripts/release/publish.mjs notify`), `scripts/release/homebrew.mjs` + `homebrew.test.mjs` + `brew-smoke.mjs` (render through a checkout of the tap at `main`: `node <tap>/scripts/render.mjs <token> <version> <sums> --asset-base file://<dist>`; delete `packaging/homebrew/`), `.github/workflows/release.yml` brew job (add a tap checkout), `docs/releases.md`, and the spec via shards' `spec` skill (release-pipeline feature notes plus a lesson about the PR-only tap).

- [ ] **Step 1:** Tests first: `publish.test.mjs` — `notify` with no token exits 1 naming `HOMEBREW_TAP_TOKEN`; a dispatch failure exits 1; a successful dispatch sends `event_type=release` and `client_payload[project]=LennardZuendorf/shards`; delete the tests for the removed functions. `homebrew.test.mjs` — the smoke render calls the tap renderer with `--asset-base`.
- [ ] **Step 2:** Implement. **Step 3:** `node --test scripts/release/*.test.mjs` green; `actionlint` clean; `vibe-spec validate` → 0. **Step 4:** Commit `ci(release): hand homebrew publishing to the tap`.

### Task 8: proxy — stop writing the tap

**Files:** Modify `.github/workflows/release.yml` (job `tap` lines ~233-265 → a dispatch step at the end of `publish`, Task 6 semantics with project `LennardZuendorf/proxy`; job `brew-linux-arm` replaces `update-homebrew.py` with `node tap/scripts/render.mjs rproxy "$VERSION" dist/SHA256SUMS --asset-base file://$PWD/dist > tap/Formula/rproxy.rb`), delete `scripts/open-homebrew-pr.sh`, `scripts/update-homebrew.py` and `scripts/test_update_homebrew.py` (and their CI invocations), `README.md:173-181` (token scope: Contents only, dispatch-only).

- [ ] **Step 1:** Edits. **Step 2:** the repo's test command (from `ci.yml`) green; `actionlint` clean; `vibe-spec validate` → 0. **Step 3:** Commit `ci(release): hand homebrew publishing to the tap`.

### Task 9: End-to-end acceptance (after the owner applies settings 1–4)

- [ ] **Step 1:** Merge tap PR #10 by hand, or let the reconciler supersede it: close #10 and run `gh workflow run publish.yml` on the tap. Expected: PR `publish/vibe` opens, `verify` goes green, the PR auto-merges, and `brew install LennardZuendorf/tap/vibe-kit` gives `vibe 0.6.1`.
- [ ] **Step 2:** Run `publish.yml` again → no PR, logs show `none` for all three (idempotent).
- [ ] **Step 3:** At the next real product release, confirm that dispatch → PR → merge → `public-install` happens with no human step. Record the evidence in the PR body of each product's change.

# Unified Homebrew publishing — design

Status: rev 4, after adversarial review (5 must_fix accepted; rendering runs the product's tag-pinned renderer). Cross-repo:
`LennardZuendorf/homebrew-tap` (spec-less; owns the publishing path), `vibe`, `shards`,
`proxy`. Recorded here because the tap has no spec root. Each product's own spec is updated
during implementation.

## Problem

There are three publishers, three write modes and one protected tap:

| Product | Publisher today | Write mode | Outcome |
|---|---|---|---|
| vibe | `release.yml` + `scripts/release/homebrew.sh` | direct push to `main` | always rejected by the ruleset; v0.6.1 public, tap 0.5.0 |
| shards | `publish.yml` + `publish.mjs` | push, then PR on GH013, then the job fails on purpose | a human merges, then reruns |
| proxy | `release.yml` + `open-homebrew-pr.sh` | PR | a human merges |

The tap ruleset "Main Protection" requires a PR, squash merges only, 0 approvals, the required
check `registry, layout and syntax` (app 15368), up-to-date branches (`strict`), and no
bypass actors. Auto-merge is off. Only rproxy has a version-regression guard.

Requirement (owner, 2026-12-12): every stable release reaches the tap automatically, with
no manual step. The product's notification is the only trigger (no polling). A missing or
failed notification fails a step in the product's release workflow.

## Decision: products render and notify, the tap verifies and merges

1. **Products own rendering; the tap runs it.** Install lines change with the product:
   shards `main` already added `shards-daemon` after 0.5.1, and shards' smoke test also
   renders the previous release to test the upgrade. So each product keeps its template and
   renderer:
   - vibe: `packaging/homebrew` + `homebrew.sh`;
   - shards: `packaging/homebrew` + `homebrew.mjs`;
   - proxy: `update-homebrew.py`.

   Each product adds one entry point at a fixed path:
   **`packaging/homebrew/render <release-dir> <out-dir>`** (executable).
   - Input: `<release-dir>` holds every asset of the release.
   - Output: it writes `Formula/<token>.rb` and/or `Casks/<token>.rb` into `<out-dir>`.
   - Constraints: no network, no token, and a non-zero exit on any error.

   The tap runs it from a checkout of the product **at the release tag**, so every version
   renders with its own template. Release assets are unchanged, and so are the products'
   asset-set guards.
2. **Products never write the tap.** All push and PR code goes away.
3. **Notification (required).** After the release is public, with its assets uploaded, the
   product sends `repository_dispatch` (`event_type: release`) to the tap using
   `HOMEBREW_TAP_TOKEN`. A missing token or a failed call fails that step (`::error::`).
   The release stays public, and re-running the step is the recovery.
4. **Reconciler (tap, `publish.yml`).**
   - **Triggers:** `repository_dispatch`, `workflow_dispatch` and `push` to `main`.
   - **Scope of a run:** every run reconciles **all** projects. The dispatch payload is
     only a log label. GitHub keeps only one pending run per concurrency group, so a
     project-scoped run could be dropped silently.
   - **Per project in `packages.json`:**
     - desired = `releases/latest`, which excludes drafts and prereleases;
     - current = the version in the tap files on `main`;
     - if desired > current: a `render` job with **no secret** checks out
       `<project>@v<version>` (`persist-credentials: false`), downloads the release's assets
       with the read-only `GITHUB_TOKEN`, runs `packaging/homebrew/render`, and uploads
       the output as an artifact. A separate `pr` job holds the PAT and runs no product
       code. It accepts only that project's registered paths and validates them against a
       `SHA256SUMS` it downloads itself. A failed project does not block the others. Recreate `publish/<repo>` from `main` with those files. Push unless the
       remote branch already has that exact tree **on the current `main`**, because a
       stale base blocks the strict ruleset. Open the PR if missing, then
       enable squash auto-merge;
     - if desired ≤ current: close any open `publish/<repo>` PR.
   - **Failures:** a missing `render` entry point, a renderer error or a failed validation makes the run fail, naming the
     project. Without polling, a quiet skip would leave the tap stale with nobody seeing
     it.
   - **Rebuild:** the `push` trigger runs after every merge, which rebuilds the other
     open `publish/*` branches that fell behind.
   - **Concurrency:** `concurrency: publish`, `cancel-in-progress: false`.
5. **Token: one fine-grained PAT** (`HOMEBREW_TAP_TOKEN`, repository `homebrew-tap` only,
   `Contents: read and write`, `Pull requests: read and write`), stored in all four repos.
   - The tap reconciler uses it rather than `GITHUB_TOKEN`. Events made with
     `GITHUB_TOKEN` start no workflows, so the PR's `pull_request` checks and the post-merge
     `push` runs would never fire.
   - A GitHub App token is an equivalent drop-in, if the owner prefers one.
6. **Validation (tap).** It runs in the reconciler's trusted `pr` job, never in the job that ran product code. `verify.yml` runs the release-order part (`check-release-order.mjs`), and its `fetch` job proves every sha. For each changed file:
   - it is registered to that project;
   - its version equals the release tag;
   - every url is `https://github.com/<project>/releases/download/v<version>/…`;
   - every url's sha256 equals the release's `SHA256SUMS` entry.

   Validation also rejects removal, an older version, and url/sha drift at the same version
   (`check-release-order.mjs`, generalized from rproxy). A formula's version is read from its
   urls, because a redundant `version` stanza fails `brew audit --strict`. A cask's version is
   read from its `version` stanza.
7. **Gate.** `verify.yml` adds the aggregate job `verify`, which needs registry, load,
   audit, install and the new `fetch` job. `fetch` runs `brew fetch --force --os=all
   --arch=all`, which proves every platform's url and sha, including Linux arm64, which has
   no runner. The owner makes `verify` the required check.
8. **Post-merge proof.** On `push` to `main` (`fetch-depth: 2`), install and test the
   changed packages from the public tap. vibe's `brew-install.yml` drops its racing
   `release:` trigger and keeps `workflow_dispatch`.

### Rejected
- Tap-owned templates (rev 1): a product change to install lines must land in the tap
  first, and one template cannot render both old and new versions. That breaks shards'
  upgrade smoke test.
- Rendered files as release assets (rev 2): this breaks shards' strict manifest asset set
  and proxy's asset-set check, and it adds one more artifact to keep in step.
- Rendered files in the dispatch payload: a run that reconciles every project would have no
  content for the projects that did not dispatch.
- Per-product PRs with auto-merge: the publishing logic stays in three places.
- cargo-dist: it pushes directly, which the ruleset refuses, and it does not cover the cask.
- Scheduled polling (owner).
- `GITHUB_TOKEN` in the tap: its events do not start workflows (see item 5).

### Owner one-time settings
1. Tap: "Allow auto-merge" on.
2. The PAT from item 5, as `HOMEBREW_TAP_TOKEN` in homebrew-tap, vibe, shards and proxy.
3. After the tap change merges: the ruleset's required check becomes `verify`.

### Risk retired first (plan Task 1 spike)
Ruleset flag `require_extra_approval_for_unattributed_changes: true` might block auto-merge
of PAT-made commits. The spike proves the whole PR → checks → auto-merge → `push` chain on the
real tap. If it is blocked, the owner removes that flag or uses a GitHub App.

## Out of scope
indexed (owner: dropped); cask notarization (follow-up); livecheck; musl/gnu normalization.

## Migration
Merge tap PR #10 (vibe-kit 0.6.1) once by hand. Existing release tags have no
`packaging/homebrew/render`, and that is fine: the tap is current, so the reconciler never
renders them. Land the
tap first, then each product (no ordering between products).

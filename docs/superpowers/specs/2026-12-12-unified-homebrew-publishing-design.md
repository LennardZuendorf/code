# Unified Homebrew publishing — design

Status: draft, awaiting approval. Cross-repo: `LennardZuendorf/homebrew-tap` (owner of
the new contract, spec-less), `vibe`, `shards`, `proxy`. Recorded here because the tap has
no spec root; each product's own spec is updated during implementation.

## Problem

There are three publishers, three renderers and three write modes, all aimed at one protected tap:

| Product | Publisher today | Write mode | Outcome |
|---|---|---|---|
| vibe | `release.yml` + `scripts/release/homebrew.sh` (awk) | direct push to `main` | always rejected by the tap ruleset; v0.6.1 public, tap still 0.5.0 |
| shards | `publish.yml` + `publish.mjs`/`homebrew.mjs` (Node) | push, then on GH013 a PR, then the job fails on purpose | a human merges, then reruns the job |
| proxy | `release.yml` + `open-homebrew-pr.sh`/`update-homebrew.py` | PR | a human merges |

The tap ruleset "Main Protection" requires a PR, squash merges only, 0 approvals, the required
check `registry, layout and syntax` (GitHub Actions app 15368), up-to-date branches, and no
bypass actors. Auto-merge is off. Only rproxy has a version-regression guard. No package has
`livecheck`.

Requirement (owner, 2026-12-12): a stable release of any product must become installable
from the tap automatically, with no manual step.

## Decision: products release, the tap publishes

1. **Release contract (products).** A stable, non-draft GitHub release that carries
   `SHA256SUMS` and assets named `<prefix>-<version>-<target>.<ext>`. All three products
   already satisfy this, so it needs no product build change. Products keep their own build
   and pre-publish tests. Products **never write the tap**.
2. **Notification (products, required).** After the release is public, a product sends a
   `repository_dispatch` (`event_type: release`, `client_payload: {project}`) to the tap,
   using `HOMEBREW_TAP_TOKEN`. A missing token or a failed dispatch **fails that step** of
   the release workflow (owner, 2026-12-12). The release itself stays public, and
   re-running the failed step is the recovery. The tap has no polling.
3. **Reconciler (tap, `publish.yml`).** Triggers: `repository_dispatch` (the
   normal path), `workflow_dispatch` (manual recovery), and `push` to `main` (to rebuild branches that
   fell behind). For each package in `packages.json`:
   - desired = `GET /repos/<project>/releases/latest` (excludes drafts and prereleases);
   - current = the version in the tap file on `main`;
   - if desired > current: download `SHA256SUMS`, render the file from the tap template,
     force-push branch `publish/<token>` based on current `main`, open or update the PR,
     enable squash auto-merge, then start `verify.yml` on that branch with
     `workflow_dispatch`;
   - if desired == current: close any stale `publish/<token>` PR;
   - if desired < current: do nothing.

   Packages that share a project (shards-cli + the shards cask) go in one PR, so the
   cask's `depends_on` the formula never lands half-way. `concurrency: publish`,
   `cancel-in-progress: false`. The run is idempotent: re-running with nothing new is a
   no-op.
4. **One renderer, tap-owned templates.** `templates/<token>.rb.in` with `{{VERSION}}` and
   `{{SHA256_<target>}}` placeholders; an unknown or unfilled key throws. URLs use
   `#{version}`, so a bump changes only `version` and the sha lines. Every template gets a
   `livecheck` block (`strategy :github_latest`). The renderer also takes `--asset-base`
   (a `file://` dir) so product pre-publish smoke tests (shards `brew-smoke.mjs`, proxy
   `brew-linux-arm`) render from the same template instead of keeping a copy.
5. **Registry v2 (`packages.json`).** Each entry adds `asset` (prefix), `ext`
   (`tar.gz`|`dmg`) and `targets` (list of triples). The `project` value is also the
   release repo. Packages that share a project are listed together, and the reconciler
   groups them by `project`.
6. **Gate.** `verify.yml` gains `workflow_dispatch` and one aggregate job, `verify`, that
   `needs` registry, load, audit and install. The owner switches the ruleset's required
   check to `verify`, so auto-merge waits for a real install. `check-rproxy-version.mjs`
   becomes `check-release-order.mjs`: for every registered file it rejects removal, an
   older version, and URL/sha drift at the same version. The base is the PR base SHA, or
   `origin/main` under `workflow_dispatch`.
7. **Post-merge proof (tap).** On `push` to `main`, run `brew install`/`brew test` of the
   changed packages from the public tap URL. This replaces vibe's `brew-install.yml` race,
   where the release event fired before the tap was bumped.

### Why this and not the alternatives
- Per-product PRs with auto-merge: they keep three renderers and three secrets, and they
  need a write token in every repo. Rejected.
- cargo-dist: it pushes directly (refused by the ruleset), it covers neither the cask, and
  vibe rejected its archive format. Rejected.
- Scheduled polling: it removes the product secret, but it lags and hides a broken
  notification. Rejected (owner): the notification is the trigger, and a failed
  notification fails loudly in the product.

### Token model
- The tap uses only `GITHUB_TOKEN` (`contents: write`, `pull-requests: write`,
  `actions: write`). A PR opened with `GITHUB_TOKEN` does not trigger `pull_request`
  workflows, which is why the reconciler starts `verify.yml` explicitly. `workflow_dispatch`
  is exempt from that rule, and its check runs land on the branch head SHA under the same
  check names.
- Products: required `HOMEBREW_TAP_TOKEN`, a fine-grained PAT on the tap only with
  `Contents: read and write`, which the dispatch API requires. It no longer needs
  `Pull requests`.

### Owner one-time settings (cannot be done from code)
1. Tap: enable "Allow auto-merge".
2. Tap: Actions → "Allow GitHub Actions to create and approve pull requests".
3. Tap ruleset: change the required check from `registry, layout and syntax` to `verify`.
4. vibe: add `HOMEBREW_TAP_TOKEN` (required; the vibe release step fails without it). Shards and proxy reuse theirs, narrowed to `Contents: read and write` on the tap.

### Risks to retire first (plan task 1 spike)
- Ruleset flag `require_extra_approval_for_unattributed_changes: true` may block merging
  commits authored by `github-actions[bot]`. If it does, fall back to a GitHub App token
  for the reconciler (owner creates the app). The rest of the design is unchanged.
- A `workflow_dispatch` run must satisfy the required check on the PR. Prove it on a
  throwaway PR before building on it.

## Out of scope
- indexed (owner: dropped).
- Cask signing and notarization. Homebrew 5/6 deprecated casks that fail Gatekeeper and
  announced disabling for Sept 2026. Whether that applies to third-party taps is unverified,
  so it is tracked as a follow-up.
- Normalizing vibe's musl vs gnu Linux targets: each template lists its own targets.

## Migration
Merge open tap PR #10 (vibe-kit 0.6.1) by hand once, so the reconciler starts from
current state. Land the tap changes first; the reconciler then picks up every product with
no product change. Then strip each product's tap writer in its own PR (no ordering between
products).

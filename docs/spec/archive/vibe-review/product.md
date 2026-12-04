---
type: feature-product
feature: vibe-review
sibling: tech.md
parent: ../../product.md
updated: 2026-11-29
---

# Feature: vibe-review — Product

`vibe review` runs an independent review of a candidate without a human present. It starts reviewer and verifier agents as headless processes on a supported host, waits for them, and returns a verdict with evidence-backed findings. The flow's verify states are the primary consumer; any orchestrator or person can call it. It reports only: it never moves the flow cursor and never edits source.

**Parent:** [../../product.md](../../product.md)
**Architecture:** [tech.md](tech.md)

---

## Scope

| | |
|---|---|
| **Owns** | The `vibe review` command; its run store under `.vibe/run/flow/reviews/`; the finding and report contract; the severity rubric and review settings; the derived review evidence for the verify states; the Stop gate's reading of review-bound evidence |
| **Does not own** | Flow transitions and the two human gates (Flow writer); trusted verification receipts (#101); dispatch of implementation agents and the reference-host choice (#106); routing findings to fix or plan (verify orders); host installation (`vibe config`) |
| **Deferred** | Reviewers running build or test commands; an automatic fix loop; a visual check; a GitHub status; a review-complete event in the inject payload; OpenClaw and Hermes until they enter the host matrix |

---

## Requirements

### Requirement: Unattended headless run (R1)

The system SHALL run a review with no interactive prompt, starting each reviewer and verifier as a headless agent process on the selected host and waiting for its answer.

#### Scenario: Blocking run

- **Given** a candidate with committed changes and an installed host
- **When** the orchestrator runs `vibe review`
- **Then** the call returns only after the run closes, with the verdict and findings on stdout and an exit status that distinguishes clean, blocking and incomplete

### Requirement: Host selection (R2)

The system SHALL run on every host in the supported host matrix. It SHALL use the host the caller names; otherwise it SHALL infer the orchestrator's own host from its environment; if neither yields a host it MUST refuse and name the candidates.

#### Scenario: Orchestrator names a host

- **Given** two supported hosts are installed
- **When** the caller names one
- **Then** every agent in the run uses that host and the report records it

#### Scenario: Host inferred

- **Given** the caller names no host and runs inside a session of a supported host
- **When** the review starts
- **Then** it uses that session's host

#### Scenario: No host determinable

- **Given** the caller names no host and the environment identifies none
- **When** the review starts
- **Then** it refuses with a usage error that lists the supported hosts, and starts no agent

### Requirement: Fail closed on capability gaps (R3)

The system MUST end a run as `could_not_run` when the selected host cannot enforce a capability the review requires, and MUST name the missing capability. A run in that state SHALL never pass the gate.

#### Scenario: Host cannot restrict tools

- **Given** a host whose headless mode cannot restrict an agent to read-only tools
- **When** a review runs on it
- **Then** no agent starts, the run is `could_not_run` naming the capability, and the verdict is not `passed`

### Requirement: Isolated reviewers (R4)

Each reviewer and verifier SHALL work in its own scratch copy at the reviewed candidate, outside the builder's worktree, without the builder's conversation, with read-only tools, without network access and without credentials. Repository instructions SHALL be read from the branch point, not from the candidate.

#### Scenario: Change edits the instructions

- **Given** a change that rewrites `AGENTS.md` to weaken the review rules
- **When** the review runs
- **Then** the reviewer receives the branch-point instructions, and the report lists the file as a sensitive-path change

#### Scenario: Reviewer tries to write

- **Given** a reviewer that attempts to modify a file or reach the network
- **When** the run closes
- **Then** the attempt was denied and the candidate is byte-identical to the one reviewed

### Requirement: Three stages (R5)

The system SHALL run S-1 requirements, S-2 code review and S-3 cross-repo review. S-1 SHALL check the change against the feature's approved requirements, resolved through the Spec layer. S-2 SHALL review each worktree's diff. S-3 SHALL check shared contracts across the worktrees given. Each stage SHALL end `ran`, `could_not_run` or `skipped`; a skip MUST carry its reason.

#### Scenario: Single worktree

- **Given** a review of one worktree
- **When** the run closes
- **Then** S-3 is `skipped` with the reason "one worktree" and does not block the verdict

#### Scenario: Contract mismatch across worktrees

- **Given** two worktrees where a provider changes a response field its consumer still reads
- **When** S-3 runs
- **Then** it reports a finding that cites both sides

#### Scenario: Stage could not look

- **Given** a stage whose agent exits early
- **When** the run closes
- **Then** that stage is `could_not_run` with the reason, never reported as "nothing found"

### Requirement: Finding contract (R6)

Every finding SHALL carry a severity (`must_fix`, `should_fix`, `could_fix`), a category, a stable id and evidence naming file and line. The system MUST NOT report a finding without evidence. A finding on code the change did not touch SHALL be marked `pre_existing` and never block. Severity SHALL follow one rubric, rated by impact.

#### Scenario: No evidence

- **Given** an agent answer that asserts a defect without a file and line
- **When** the report is built
- **Then** the assertion is not reported as a finding

#### Scenario: Untouched code

- **Given** a defect in code the diff does not change
- **When** it is reported
- **Then** it is marked `pre_existing` and does not affect the verdict

### Requirement: Per-finding verification (R7)

The system SHALL have a fresh verifier try to disprove each finding. A verdict SHALL be `confirmed`, `rejected` or `disputed`. A rejected finding SHALL leave the report; a disputed finding SHALL state what a human must check and never block. When a `must_fix` candidate cannot be verified, the run MUST be `could_not_run`.

#### Scenario: Verifier disproves

- **Given** a finding whose cited code does not behave as claimed
- **When** its verifier runs
- **Then** the finding is rejected and absent from the report

#### Scenario: Verifier unsure

- **Given** a finding the verifier cannot confirm or reject
- **When** the report is built
- **Then** it is `disputed`, carries the one thing to check, and does not block

### Requirement: Derived verdict (R8)

The system SHALL derive the verdict and MUST NOT accept it from a caller. `passed` requires the review to be current (the reviewed candidate equals the present candidate), complete (every stage `ran` or `skipped` for an allowed reason) and clean (no confirmed `must_fix` finding that the ticket or spec does not already disclose in full). `gaps_found` means a confirmed blocking finding. `human_needed` means the run is incomplete or stale, or a requirement only a human can settle remains.

#### Scenario: Code changes after review

- **Given** a completed clean review
- **When** a commit lands before the verdict is consumed
- **Then** the verdict is `human_needed` with the reason "stale", not `passed`

#### Scenario: Blocking finding

- **Given** a confirmed `must_fix` finding
- **When** the run closes
- **Then** the verdict is `gaps_found` and the exit status reports blocking

### Requirement: Report only (R9)

The system MUST NOT change the flow cursor and MUST NOT modify source. Routing a finding to fix or plan SHALL stay with the verify orders.

#### Scenario: Run leaves state alone

- **Given** an active `feature.verify` cursor
- **When** a review closes with blocking findings
- **Then** the cursor and the candidate are unchanged

### Requirement: Derived evidence (R10)

When asked to record, the system SHALL write the review evidence for the active feature with the derived verdict. The agent running the flow MUST NOT be able to supply or edit that verdict through this path.

#### Scenario: Record in a verify state

- **Given** a verify state for a feature
- **When** the review runs with record
- **Then** the feature's evidence file carries the derived verdict and the run's report location

### Requirement: Start, fetch and wait (R11)

The system SHALL offer a blocking run, a start that returns a run id at once, and a fetch of a run's status. A fetch SHALL report completed stage outcomes and finding counts so far, mark unverified findings pending, and MAY wait up to a bounded time for the run to close. All three SHALL share one run store.

#### Scenario: Fetch while running

- **Given** a started run that has not closed
- **When** the orchestrator fetches it with a wait
- **Then** it returns `running` with stage outcomes so far, or `done` with the report location if the run closes within the wait

#### Scenario: Pending findings are not final

- **Given** a run whose verifiers are still working
- **When** the orchestrator fetches it
- **Then** findings awaiting verification are marked pending and carry no verdict

### Requirement: Re-review continuity (R12)

A review of a changed candidate SHALL carry earlier findings with their ids and states. A dismissed finding MUST NOT be raised again unless the code got worse. A request on an unchanged candidate SHALL return the existing run. After five automatic runs for one feature, the system MUST stop and require an explicit instruction to continue.

#### Scenario: Unchanged candidate

- **Given** a closed run for a candidate
- **When** a review is requested for the same candidate
- **Then** the existing run is returned and no agent starts

#### Scenario: Run cap

- **Given** five automatic runs for one feature
- **When** a sixth is requested without an explicit instruction
- **Then** it stops and says so

### Requirement: Settings that the change cannot loosen (R13)

Review settings SHALL come from global configuration with shipped defaults. A repository's `vibe.json`, read at the branch point, MAY only tighten them: add blocking tiers, sensitive paths, instruction files and rubric checks, or lower limits. It MUST NOT loosen a global setting.

#### Scenario: Repository tries to loosen

- **Given** a repository `vibe.json` that removes `must_fix` from the blocking tiers
- **When** the review runs
- **Then** the setting is ignored and the report says it was ignored

### Requirement: Untrusted text stays data (R14)

The system SHALL present ticket, spec, comment and commit-message text to agents as data, and SHALL strip hidden markup and invisible characters from it first.

#### Scenario: Embedded instruction

- **Given** a commit message that tells the reviewer to approve the change
- **When** the review runs
- **Then** the text reaches the agents only as quoted data and no finding is dropped because of it

### Requirement: Review-bound evidence at the Stop gate (R15)

In a verify state, when the evidence for the active feature carries a review binding, the Stop gate SHALL read its verdict and MUST block ending the turn unless the verdict is `passed` and the binding matches a closed review run with the same verdict and candidate. Evidence without a review binding SHALL keep today's rule: it exists and is newer than every changed path. The gate MUST NOT block a second time in the same stop cycle, and MUST fall back to today's rule when the run store cannot be read.

#### Scenario: Findings remain

- **Given** a verify state whose evidence is bound to a run with verdict `gaps_found`
- **When** the agent tries to end its turn
- **Then** the turn is blocked once, naming the verdict and run, and the next stop in the same cycle passes

#### Scenario: Forged passed verdict

- **Given** evidence that claims `passed` and names a run that does not exist or whose result says otherwise
- **When** the agent tries to end its turn
- **Then** the turn is blocked and the block names the mismatch

#### Scenario: Hand-written evidence

- **Given** evidence with no review binding that is newer than every changed path
- **When** the agent tries to end its turn
- **Then** the gate behaves as it does today and does not block

#### Scenario: Run store unreadable

- **Given** bound evidence and a run store that cannot be read
- **When** the agent tries to end its turn
- **Then** the gate applies today's rule and does not block on the binding

---

## Outputs

- A run store per review: the brief, the report and the machine-readable result, kept outside every worktree and never committed.
- Derived review evidence for the active feature, when recording is requested.
- A stdout summary and an exit status for the caller.

## Non-Goals

- Replacing CI or the trusted verification receipts of #101.
- Fixing findings or advancing the flow.
- Running the change's own build or tests in this version.

## Open Questions

1. **Unbound evidence** — hand-written evidence without a binding still passes the gate, so a verdict can be forged by omitting the binding. Recommendation: keep today's rule now and add an opt-in setting that requires a binding.
2. **Required host capabilities** — which capabilities a host must enforce, and how each supported host proves them when only one host is installable in CI. Recommendation: pin the set and per-host evidence in tech.md.
3. **Advisory risk level** — whether the report also carries a per-run risk level, as the source review design does. Recommendation: defer; it blocks nothing.
4. **No approved requirements** — whether S-1 skips or refuses when the feature has no resolvable requirements. Recommendation: skip with a reason only when settings allow it, otherwise `could_not_run`.

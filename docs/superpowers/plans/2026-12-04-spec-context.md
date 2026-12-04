# spec-context — implementation plan

**Spec:** [design](../specs/2026-12-04-spec-context-design.md)

**Goal:** enforce D56 in the flow machinery: three gates, conformance orders, strategy-owned rules, branch-local tension notes, a no-spec mode.

### Task 1: machine gate and strategy reads

- [ ] Add `strategy.brainstorm>strategy.spec` to `gates` in `flow/state-machine.json`; widen `strategy.brainstorm.reads`; trim `feature.compound.writes`.
- [ ] Update `crates/vibe-flow/src/machine.rs` gate test to the three gates.
- [ ] Check: `cargo test -p vibe-flow machine` passes; `vibe-flow state set strategy.spec` from `strategy.brainstorm` refuses without `--confirm`.

### Task 2: orders and doctrine

- [ ] Rewrite the strategy, feature and quick.verify orders and the doctrine/Contract gate lines in `flow/SKILL.md` per the design.
- [ ] Add a doctrine assertion for the strategy gate in `flow/tests/run.sh`.
- [ ] Check: `bash flow/tests/run.sh` and `cargo test -p vibe-flow` pass.

### Task 3: policy

- [ ] Root hubs warn in `feature.compound`; add rule `spec-rules-docs-spec` for `docs/spec/decisions/*`.
- [ ] Update rule-count pins (12) and add decide tests for the new arms.
- [ ] Regenerate the `vibe:rules` block: `vibe flow render agents-md --write`.
- [ ] Check: `cargo test -p vibe-flow policy`; `vibe flow render agents-md --check` exits 0; `vibe-flow policy decide docs/spec/decisions/x.md` warns in `feature.design`.

### Task 4: check-drift tension notes

- [ ] In `crates/vibe-spec/src/drift.rs`, report each `questions/tension-*.md`: warning, error under `--pre-merge`.
- [ ] Add tests in `crates/vibe-spec/tests/drift.rs` for both severities and for an unrelated question note.
- [ ] Check: `cargo test -p vibe-spec --test drift` passes.

### Task 5: spec skill text

- [ ] `spec/SKILL.md`: no-spec routing, wrap-up limited to declared shape changes, root row fallback-only; stay ≤1400 words.
- [ ] `spec/feature.md` step 1: Context and tension notes.
- [ ] Check: `bash spec/tests/run.sh` and `bash tests/skills/run.sh` pass.

### Task 6: AGENTS.md template and block

- [ ] Edit `flow/reference/templates/AGENTS.md` and the managed block in `AGENTS.md` identically: three gates; no-spec lessons block.
- [ ] Check: the template-vs-block test in `bash tests/run.sh` passes.

### Task 7: full verification

- [ ] Check: `bash tests/run.sh` passes; `vibe-spec validate --strict` exits 0; `cargo clippy --workspace --all-targets -- -D warnings` is clean.

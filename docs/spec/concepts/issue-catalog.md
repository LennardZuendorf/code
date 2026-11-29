---
type: concept
updated: 2026-11-29
---

# Issue catalog (GitHub)

[#22](https://github.com/LennardZuendorf/vibe/issues/22) tracks v0.4 and [#42](https://github.com/LennardZuendorf/vibe/issues/42) tracks v0.5. Each phase uses a GitHub milestone ([roadmap](../../roadmap/README.md#milestones)). The tracking issues span milestones. #18 tracks the globally installed Flow runtime gap after F5's worktree-local cursor landed. #12 is closed; the packaging and install design addresses its registration failure.

| Row | Issue | Row | Issue |
|---|---|---|---|
| F1 | #23 | F13 | #30 |
| F3 | #24 | F14 | #31 |
| F5 | #25 | F15 | #32 |
| F6 | #26 | F16 | #33 |
| F7 | #27 (CLOSED 2026-11-14) | F17 | #34 |
| F8 | #28 (CLOSED 2026-11-13) | F18 | #35 |
| F12 | #29 | F19 | #36 |
| F2, F4 | complete; no standalone issues | F20 | #37 |
| F9, F10 | #100, #102 | F25 | complete; no standalone issue |
| instruct arc (F11–F15) | active planning — #83–#86 | S1 space-setup | #52 (OPEN) |

F7 and F8 issues #27 and #28 are closed. F9 remains advisory. F10 waits on F9 and follows the verified agent loop. The separate v2 verification gap is [#101](https://github.com/LennardZuendorf/vibe/issues/101). #103 tracks the live skill-revision feature closeout. #83–#86 track Instruct and Spec integration design. The [product milestones](product-milestones.md) index the new issues and reuse the earlier tracker rows. #52 is a proposal for Rust-free bootstrap, `omp` coexistence and live-machine proof after C0 absorbed the shared-store work.

## Strategy and feature tools

The [`spec-strategy-feature-tools`](../tech/spec/spec-feature-tools.md) branch work ([D51](../decisions/d51-two-spec-tools-with-ops.md)) touches five issues:

| Issue | State under this work |
|---|---|
| [#126](https://github.com/LennardZuendorf/vibe/issues/126) | Closed by this work: read-side contract tests, closeout once, mutation checks |
| [#86](https://github.com/LennardZuendorf/vibe/issues/86) | Spec text only; provider and promotion protocol design stays deferred, no implementation authorized |
| [#107](https://github.com/LennardZuendorf/vibe/issues/107) | Spec text only; the OpenSpec backend (read, tick, archive) waits on its prerequisites |
| [#52](https://github.com/LennardZuendorf/vibe/issues/52), [#118](https://github.com/LennardZuendorf/vibe/issues/118) | Roadmap only; no work here |

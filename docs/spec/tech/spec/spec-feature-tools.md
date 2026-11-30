---
type: tech
applies:
  - "crates/vibe-spec/**"
  - "spec/**"
updated: 2026-11-29
---

# Spec strategy and feature tools

Back to [Spec Framework — Tech](../spec.md). Extends the [feature backend contract](../milestone-spec-feature-contract.md); decided in [D55](../../decisions/d55-two-spec-tools-with-ops.md).
Two typed tools, `spec_strategy` and `spec_feature`, let an agent read, write and tick spec files without a shell. The CLI mirrors them as `vibe spec strategy|feature <op>` and `vibe-spec strategy|feature <op>`. `spec_plan` is unchanged. Code Git and index are never written.

## Ops

| Tool | Op | Effect |
|---|---|---|
| `spec_strategy` | `read`, `write` | One `spec/...` file outside `spec/features/`; `write` needs the file's revision |
| `spec_strategy` | `check` | `validate` (spec-only scope) plus drift |
| `spec_feature` | `status` | Listing, or one feature with rows, sources, digest |
| `spec_feature` | `read`, `write` | One file bound to the feature; `write` needs the file's revision |
| `spec_feature` | `task` | Flips one box by task id and 1-based step; `--done` or `--undone`, `--expect` revision |
| `spec_feature` | `check` | Drift (returned whole, not filtered by feature) plus trace |
| `spec_feature` | `close` | `promote <f> --done` once, with `confirm` and the context revision |

The MCP input is one `oneOf` per `op` with strict fields. A legacy `spec_feature` call with a `feature` and no `op` reads as `status` and keeps its old fields (`feature`, `layer`, `docs`). The CLI replaces `feature <name>` with `feature status <name>`; `plan --feature` is unchanged. A feature named `status` or `task` is addressed by the `feature` field.

## Store resolution

Every op, and the legacy `spec_read` and `spec_write`, resolves one store: explicit selection, then the registered project's mode, then the repo `docs/spec/`, then the global project when the repo has no durable spec, else `no_spec_root`. A result reports `store` (`repo` or `global`), `anchor` and `branch` (the code ref, or null). One call touches one store. Paths are logical and anchor-relative (`spec/...`, `superpowers/...`).

## Status, tasks and revisions

- Status is derived: `todo`, `in-progress` or `done`. Feature totals sum box counts; a fallback table row counts 1/1 when `done`, else 0/1.
- `status` lists each dated superpowers plan name and each `spec/features/<f>/` folder that holds a fallback doc (`product`, `tech`, `design`, `plan` or `research`), so a fallback feature without a plan is listed with 0/0. A name that refuses appears as `{feature, error}`. A name held only by `openspec/changes/<f>` is not listed and refuses by name with `openspec_unreadable`.
- A named `status` carries rows with `done/total`, per-file `source[{path, revision}]` and a feature `digest` over the sorted path and revision pairs, so any change shows.
- `task` flips one `- [ ]` or `- [x]` box under `### Task <n>:` or `### <f>/<n>`. A table is read-only (`task_form_unsupported`). CRLF is kept and fenced boxes are ignored. Refusals: `task_not_found`, `task_ambiguous`, `step_required`, `step_not_found`, `already_set`, `revision_changed`.
- `write` and `task` check the file's own revision (a content hash) inside the transaction lock. The document layer's token covers the whole context, so an unrelated concurrent write can give a spurious `revision_changed`; the caller re-reads and retries.

## Paths and separation

- Feature `read` and `write` act only on the feature's resolved source files, the files `status` reports and digests (`path_not_bound` otherwise): not the other layer's file, an older dated plan, or a fallback file under a name that superpowers wins. A forced `featureLayer` never switches silently. `write` refuses an existing artifact filed under another name (`feature_bound_elsewhere`). An unbound name gives `feature_not_found` and creates nothing; creation stays with the backend's writer. Ambiguity and `openspec_unreadable` refuse before any byte is written.
- Strategy refuses `spec/features/` (`path_not_strategy`, ASCII-case-insensitive) and a path equal to an existing key ignoring case (`path_case_collision`). A strategy `write` may create a missing `spec/...` file with the empty-file revision; a feature `write` never creates.

## Check and close

`feature check` adds the trace; `trace` is null when the code is unavailable or has no units (`trace_note: "no_units"`). `close` checks `confirm` before any read, then the shared lookup refusals, then runs `promote <f> --done` (D46). A second close gives `feature_not_found`. OpenSpec closeout is not built ([#107](https://github.com/LennardZuendorf/vibe/issues/107)).

## Exit codes and limits

`no_spec_root` and `spec_root_unavailable` exit 3, `invalid_feature` and missing flags exit 2, refusals exit 1. `invalid_config` on `feature status` exits 1; `plan` still exits 2. `close` with `--expect` but no `--confirm` exits 1 (`confirm_required`). MCP documents stay within 8 MiB; the CLI has no size cap.

## Change events

After a committed `task` or feature `write`, the spec side emits `ChangeEvent{feature, id, from, to, digest}` to a sink set with `with_change_sink`. A `task` event carries the task id and its status change; a `write` event has no id and carries the previous and new digest (equal means a no-op write). Refusals, strategy ops and close emit nothing. No Flow consumer exists yet.

[Feature backend contract](../milestone-spec-feature-contract.md) · [Projects and MCP](spec-projects-mcp.md)

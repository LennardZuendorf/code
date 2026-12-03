<!-- vibe:global:start -->
## vibe — spec-first workflow harness

This machine has the **vibe** skills installed at user scope: `spec` (the durable
spec layer) and `vibe` (the flow that routes each phase). They are available in
every repository. A repository opts in fully with `vibe install --local`,
which adds the stateful flow: the cursor, `/flow`, and the write/stop hooks.

Working model, every session:

```text
read the specs -> plan -> confirm -> implement -> verify -> record the lesson
```

- Read the spec root (`docs/spec/`, or a feature's own specs) before writing code.
  Sessions are ephemeral; the specs are the memory.
- Two edges need an explicit human yes: plan -> implement, and verify -> ship.
  Every other transition may proceed.
- Gate rules (binding):
  - Before the first write of a task, state one line: the current state (as the rules
    block names it), the spec or plan reference (or `none`), and gate status
    (`plan approved: yes|no`).
  - No write to source, tests or specs without an approved plan, unless the change is
    within the small-change boundary: at most 3 files, no unknowns, and no interface,
    schema or contract change. Past that boundary, stop: announce the escalation and
    ask for the plan approval first.
  - Approval is a literal reply from the user in this conversation that names the gate
    (for example `approve plan` or `approve ship`). Silence, approval of another gate,
    and your own judgement are not approval. Pass `--confirm` or the literal `confirm`
    only after such a reply.
  - With a cursor present, run `vibe flow policy decide <path>` before each write.
  - No spec root (`vibe-spec root` exits 3): ask the user before writing.
- Answer first, then the detail. One idea per sentence, active voice, no hedging.
  Compress receipts and summaries — never commands, paths, or security warnings.
- Verify before claiming done: run the suite, quote the output. "Should work" is
  not evidence. In a repo with a spec root, include `vibe-spec validate` output.
- Record what was learned where the next session will find it: durable conclusions
  go in the spec tree, not in the transcript.

Nothing in this block is repository state; it is the same on every machine and is
replaced in place between the markers on re-install. Your own prose outside the
markers is never touched.
<!-- vibe:global:end -->

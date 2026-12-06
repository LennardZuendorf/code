---
type: decision
updated: 2026-12-04
---

- **D57 — Claude Code on the web installs through `vibe install --claude-cloud` (cloud-install).** A cloud setup script runs one command and the repo stays clean. Area: [installer](../areas/installer-lifecycle.md). Replaces the project-scope marketplace for Claude with a user-scope one.
  - **Explicit flag, no auto-detect.** `--claude-cloud` is the only switch; `CLAUDE_CODE_REMOTE` only feeds a `doctor` hint. The user picks the scope.
  - **User-scope marketplace.** Claude's `--local` registers the marketplace at user scope and installs the plugin at project scope, so the repo's `.claude/settings.json` holds no absolute path. A legacy project record is migrated; an unowned entry is left alone with a note.
  - **Instructions through the host.** vibe sets Claude's `instructionFiles` option to `claude-md-and-agents-md` and records the change in `owned.settings`. A different existing value is kept. It does not write an `@AGENTS.md` block into the user's `CLAUDE.md`.
  - **Checkout parent.** A multi-repo session starts at a directory without `.git` or `.vibe`. vibe writes one marked block of relative `@<repo>/AGENTS.md` imports into `<cwd>/CLAUDE.md`, recorded in `owned.blocks`. Hooks pick the root per event: the child repo holding the target for tool events, each active child for prompt, session start and Stop. Stop combines every blocking child as `[<dir>] <reason>`; a present but corrupt child cursor blocks. Only absence means idle.
  - **Global block inlines the store.** `~/.claude/CLAUDE.md` holds the store text verbatim, with no `@` import, as Codex does.
  - **Setup recipe.** Release download first, git build on failure, always exit 0.
  - **Not verified.** Cloud checks V1, V10, V11, V13, V15 and V16 were not run in a real cloud session. Shipped on unit-test evidence by maintainer decision (2026-12-04). Design: `docs/superpowers/specs/2026-12-03-cloud-install-design.md`, section Known limits / unverified. Follow-up: `local-instructions`.

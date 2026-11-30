---
type: decision
updated: 2026-11-29
---

- **D42 — Global spec space (v0.5).** A global lessons library at `~/.config/vibe/spec/lessons.md` merges into `lessons-for` answers (repo wins on tag conflict); `~/.config/vibe/repos.json` is the only cross-repo discovery — never disk scans.

- **Amended 2026-11-29 (D54).** For workspaces, `~/.config/vibe/repos.json` is superseded: `<store>/workspaces.json` references vibe-spec projects (`<store>/spec/registry.json`), so no second checkout registry exists. The "never disk scans" rule stands. `vibe space` keeps its meaning as the global user space. The global lessons library is read at `task start` and merged into the workspace `AGENTS.md` (repo wins on a shared title or tag set); `space lessons promote|edit` stays open (#46). See [D54](d54-task-workspaces-and-the-full-vibe-cli.md).

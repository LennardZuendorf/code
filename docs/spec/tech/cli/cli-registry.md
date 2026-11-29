---
type: tech
applies:
  - "crates/vibe/**"
  - "vibe/**"
updated: 2026-11-29
---

# Repo registry

`~/.config/vibe/repos.json` (`%APPDATA%\vibe\` on Windows):

```json
{ "repos": [ { "path": "/abs/path", "registered": "2026-09-26T00:00:00Z" } ] }
```

Registered by `vibe` at install/init and by `vibe task new`;
deregistered by `vibe task remove` when a task member's repo has no other
entry, and by `--uninstall` for the main checkout. The registry is the only
cross-repo discovery mechanism — `vibe space list` never scans the disk.

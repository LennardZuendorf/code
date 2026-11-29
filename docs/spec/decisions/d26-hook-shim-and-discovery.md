---
type: decision
updated: 2026-11-29
---

- **D26 — Hook shim and discovery.** Each plugin ships a tiny `bin/hook.sh`; five-tier binary discovery ending in a frozen bash fallback, never a download. (amended — hook discovery is the absolute `vibe` path written at install: `vibe hook <event> --host <id>`. The bash tiers are retired, except the oracle-pinned `spawned_verdict` and `.claude/hooks/*`, which stay until the owner's oracle-freshness decision. Hooks still fail open, except a proven guard block.)

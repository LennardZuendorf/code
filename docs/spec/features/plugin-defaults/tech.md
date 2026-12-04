---
type: feature-tech
feature: plugin-defaults
sibling: product.md
parent: ../../tech.md
updated: 2026-12-03
---

# Feature: Plugin Defaults — Architecture

The change is one new adapter module that plans marketplace calls, one store
field that names the set, one state record per host that remembers what was
installed, and three call sites (install, uninstall, doctor). Nothing runs at
plan time: every effect is a `PlanItem::ClaudeCli { PluginCli }`, the same shape
`adapters/plugin.rs` already uses for vibe's own plugin.

**Parent:** [../../tech.md](../../tech.md)
**Requirements:** [product.md](product.md)
**Plan:** [plan.md](plan.md)

---

## Verified host surface

`claude-plugins-official` is the Anthropic marketplace
(`anthropics/claude-plugins-official`, 314 entries). Both ids are top-level
`plugins[]` entries in its `.claude-plugin/marketplace.json` — `superpowers` is
not an `external_plugins` shim; it points at `obra/superpowers.git` at
`5bf4e78011075bcfc0dc295f0724994cd123ee71`. These argv forms were run against
the installed CLIs on 2026-12-03:

| Host | marketplace add | install | uninstall |
|---|---|---|---|
| Claude | `plugin marketplace add anthropics/claude-plugins-official --scope user` | `plugin install <id>@claude-plugins-official -s user -y` | `plugin uninstall <id>@claude-plugins-official -s user` |
| Codex | `plugin marketplace add https://github.com/anthropics/claude-plugins-official.git` | `plugin add <id>@claude-plugins-official` | `plugin remove <id>@claude-plugins-official` |
| Droid | `plugin marketplace add https://github.com/anthropics/claude-plugins-official.git` | `plugin install <id>@claude-plugins-official --scope user` | `plugin uninstall <id>@claude-plugins-official --scope user` |
| OMP | as Droid | as Droid | as Droid |

Evidence: `claude plugin marketplace add` re-run on an already-registered
marketplace exits 0 ("already on disk"), so the add is idempotent; `codex plugin
add superpowers@claude-plugins-official` and `droid plugin install ... --scope
user` each installed and listed 6.4.1/`e599fbc`, then removed cleanly in a
scratch `CODEX_HOME`/`HOME`. Droid registers a git marketplace under its manifest
name (`claude-plugins-official`). OMP's CLI is not installed on the build host:
its row follows the existing `plugin.rs` OMP arm (`marketplace add <source>`,
`install <id> --scope user`) and is marked unverified in the PR.
`opencode plugin add` refuses anything but an npm/git JS plugin and
`hermes plugins validate` refuses `obra/superpowers` for having no `plugin.yaml`
or portable `plugin.json` — both are documented skips, not omissions.

## Interfaces

```rust
// adapters/marketplace.rs
pub const MARKETPLACE: &str = "claude-plugins-official";
pub fn supports(h: Harness) -> bool;              // Claude | Codex | Droid | Omp
pub fn defaults(h: Harness) -> &'static [&'static str];
pub fn resolve(choice: &SetChoice, h: Harness) -> Vec<String>;
pub fn plan_install(ctx: &Ctx, h: Harness, t: &PluginTarget) -> Projection;
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection;
pub fn skip_note(h: Harness) -> Option<Note>;     // the reason a host cannot

// store/config.rs
pub struct StoreConfig { /* … */ pub plugin_install: Option<Vec<String>> }

// state.rs
pub owned.extra_plugins: BTreeMap<String, Vec<String>>; // host id -> "id@marketplace"

// plan.rs
OwnedEdit::ExtraPlugins { host: Harness, plugins: Vec<String> }

// cmd/install.rs
pub struct InstallOpts { /* … */ pub plugins: SetChoice }
pub enum SetChoice { Default, Set(Vec<String>) }   // `--plugin`, `--no-plugins`
```

## Precedence

`--plugin` / `--no-plugins` (an explicit `SetChoice::Set`) beats
`store.json.plugins.install` (an `Option`; absent means unset, `[]` means none)
beats `defaults(h)`. Ids are bare plugin names from the official marketplace;
`resolve` sorts and deduplicates, so the record does not churn on ordering. A non-empty set on a host
where `supports` is false yields the skip note instead of calls.

## Ordering and scope

Per host: `marketplace add` first, then each install in resolved order. Extras
are user-scope only and are planned for `Scope::Global` installs; a `--local`
install notes that the user-scope set is left to the global run. Removal plans
the uninstalls of ids leaving the set, then the installs of ids entering it, then
the record edit. The marketplace is never removed.

## Failure policy

`marketplace` and `install` calls are `OnFailure::Fail`: a host whose marketplace
cannot be added is broken wiring, and the rest of that host's calls are skipped by
the executor. Uninstalls are `OnFailure::GoneIfAbsent`, as vibe's own are, so a
plugin already gone does not fail the run.

## State

`owned.extra_plugins` is written only when non-empty, keyed by host id, values
sorted. It is counted by `record_count`, so `host_records` stays true for a host
whose only record is an extras set; otherwise uninstall would leave it behind.

## Doctor

`Inputs` gains the loaded `Store`, so `checks.rs` can resolve the same set the
installer would. For each examined host it runs the existing `<host> plugin list`
once and reports `plugin-missing` (warning, with the fix) or `plugin-installed`
(note) per id; a host without `supports` gets one `plugin-unsupported` note with
the reason. A missing host CLI is already a `host-cli-missing` warning; doctor
does not add a second one.

## Risks

- The official catalogue can rename an id. Doctor catches the drift; the id lives
  in one constant per host default.
- OMP argv is unverified (no binary on the build host); it mirrors Droid, the
  closest host with the same Claude-marketplace model.
- Removing the marketplace would break unrelated plugins, so it is deliberately
  out of scope for uninstall.

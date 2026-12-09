# Reliable installation and skill discovery

Approved design · 2026-12-08

## Context

**Serves** the tooling-manifest requirements for detected hosts, installation scope and truthful reporting, and the skill-revision requirements for discovery and routing. Repository references are `docs/spec/features/tooling-manifest/product.md`, `docs/spec/features/skill-revision/product.md` and `docs/spec/areas/installer.md`.

**Constrained by** the global store and projection model in D48, user-owned host configuration, existing automation, frozen oracles and legacy flow cursors.

## Installer dialog

A bare interactive `vibe install` works from the vibe checkout, another repository, the home directory and the filesystem root. Scan the six supported hosts for a CLI or a known configuration directory. Show every detected host with a readable name. Preselect all hosts that can be wired. Show the reason beside any unavailable host. With zero eligible hosts, explain the result and exit before writing.

Use the existing numbered terminal dialog. Enter accepts the displayed selection. Users can select a subset by name or number. In Git, offer user or repository scope and identify the resolved repository path. Outside Git, display user scope. Respect explicit scope and host flags. Summarize the selected agents and destinations, including user-scoped host components in a local install. Require an affirmative answer before the first write or mutating host command. Decline, EOF and interruption at a prompt abandon the install. This also applies when exactly one agent is eligible.

`--yes` accepts explicit choices or the detected defaults unattended. Keep existing noninteractive automation and the cloud entry point working. Dry run previews without applying. Report updated, already configured, skipped and failed hosts with reasons where action is needed.

## Install and doctor

Limit `--only` to its selected tooling items. Preserve other plugins and ownership records. Use a successful host listing to establish whether a plugin is installed. Preserve ownership as a distinct fact. Doctor and install should agree on missing required plugins. Reinstall can repair a missing owned plugin. Failed or unsupported listing needs an explicit diagnostic.

Keep release instructions runnable with the released CLI. Explain the bootstrapper’s source fallback. Identify source revisions when available. Support verification in custom Cargo target directories.

## Skill packaging and copy

Keep six public skills named `vibe`, `flow`, `spec`, `review`, `task` and `config`. Align published directory names with frontmatter. Preserve flow orders, evidence and existing cursors across upgrades. Reconcile only owned projections. OMP should discover one copy of each bundled skill and still work in a standalone release installation.

Lead each description with a distinguishing user intent. Keep the existing routing tests for small tasks. Route store work to config. Align flow instructions with legal transitions, spec guidance with root discovery, review examples with the verifier, task removal guidance with file handling and config guidance with store ownership.

## Implementation approach

Extend the existing detector, numbered picker, plan/apply boundary and host adapters. This reuses the same selections for interactive and unattended installs. Exercise fresh installs, upgrades and retries in disposable homes with controlled host CLIs. Host trust remains a user decision in the host.

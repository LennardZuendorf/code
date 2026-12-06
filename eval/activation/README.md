# Activation eval

Does an agent actually load the skill a request needs?

The skills' descriptions are already checked for shape: length, a trigger-first
opener, no first person. None of that says an agent will *choose* the skill when
a real request arrives. This harness measures that choice.

It is a measurement, not a pass/fail unit test. One case costs one agent run.

## What it measures

For each case, in a throwaway repository wired the way `vibe install` wires a
real one:

1. the agent receives the prompt,
2. the harness reads the transcript,
3. the case passes when the agent called the `skill` tool for every skill in
   `expect` (or read that skill's `SKILL.md`).

So the number is: **for this prompt, on this model, in this installed repo, did
the agent load the expected skill(s)?**

## What it does not measure

- **Whether the agent followed the skill.** Loading `flow` is not doing flow.
  The harness stops at the load.
- **Quality of the answer or the change.** A wrong implementation with the right
  skills loaded passes.
- **That the description alone caused the load.** The repository is installed by
  `vibe install --local`, which also writes `AGENTS.md`, the flow cursor and the
  OpenCode plugin. That is deliberate: the root skill's own description is
  scoped to "a repo managed by vibe", and a repo with only the skill files copied
  in is not that condition. The cost is that this is end-to-end activation, not
  an isolated A/B of the description text.
- **Repeatability.** One run per case, one sample. Models vary; a PASS is
  evidence, not a guarantee. Rerun a case before treating a single result as a
  property of the description.
- **Other hosts.** It drives OpenCode, because that is the agent CLI this box
  has. Claude Code, Codex and the rest are not exercised.

## Run it

Prerequisites: `bash`, `jq`, `git`, `timeout` (GNU coreutils; on macOS
`brew install coreutils` gives `gtimeout`), and `opencode` with a configured
model. A Rust toolchain is needed only when no `vibe` binary is available.

```bash
# All cases
eval/activation/run.sh

# The cost guard: first 3 cases
eval/activation/run.sh --limit 3

# One case, keeping the transcript for inspection
eval/activation/run.sh --case review-change --keep

# What exists, without spending a token
eval/activation/run.sh --list
```

The runner builds `vibe` from this checkout into
`~/.cache/vibe-activation/target` when it cannot find one, then copies it into
the scratch tree. Point it at an existing binary to skip the build:

```bash
VIBE_BIN=/path/to/vibe eval/activation/run.sh --limit 3
```

Choose a model explicitly with `VIBE_EVAL_MODEL=provider/model`. The default is
the model in `~/.config/opencode/opencode.json`.

### Flags

| Flag | Meaning |
|---|---|
| `--limit N` | Run at most N selected cases. |
| `--case ID` | Run only this case; repeatable. |
| `--timeout SEC` | Per-case wall clock limit (default 300). |
| `--keep` | Keep the scratch tree (transcripts, repos, install logs) and print its path. |
| `--list` | Print case ids and expectations, then exit 0. |

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Every selected case loaded its expected skills. |
| `1` | At least one case failed, was `UNMEASURED`, or could not be observed. |
| `2` | It could not measure at all: no agent CLI, no `jq`, no `timeout`, no `vibe` binary and no cargo, no model config, a broken fixture, or install failure. |

Exit 2 is the important one. A harness that cannot see the agent must never
print a green result. The same rule applies per case: a run with no transcript,
a timeout, a malformed transcript or an agent error is printed as `UNMEASURED`
and makes the run exit non-zero. It is never counted as a pass.

## Cost

Measured on this box with `ollama-cloud/deepseek-v4.1-flash`:

- per case: ~5–60 s, ~17k–60k tokens, ~$0.003–$0.02
- 4 cases: ~3 minutes, ~230k tokens, ~$0.06
- all 11 cases: roughly 8–12 minutes, ~500k–650k tokens, ~$0.10–$0.17

Cost is dominated by the prompt and the agent's own tool loop, not the
harness. Use `--limit` for a smoke run and `--case` to retry one decision. The
runner prints the observed tokens, cost and wall time after every run.

## Reading the output

A passing run of four cases:

```
PASS rate-limit: expected [vibe,flow] saw [vibe,flow]
PASS checkout-retry: expected [vibe,spec] saw [vibe,flow,spec]
PASS review-change: expected [vibe,review] saw [vibe,review]
PASS explain-pricing: expected [] saw []

run: 4 case(s), 187s, 229317 tokens, $0.0607, model ollama-cloud/deepseek-v4.1-flash
→ 4/4 cases activated the expected skills
```

A failing or unobservable case:

```
FAIL typo-fix: expected [vibe,flow] saw []
UNMEASURED codex-config: expected [vibe,config] saw [] (not installed: config)
```

- `saw` lists skills in the order the agent loaded them; extra skills are
  allowed for a positive case (a review that also loads `flow` is not a
  failure). A negative case (`expect: []`) fails if any skill is loaded.
- `UNMEASURED` is not a pass. It names why the case could not be observed.
- The `config` case is currently `UNMEASURED` because `config/SKILL.md` does not
  ship yet. It turns into a real case when the skill lands.

### Diagnosing a FAIL

Run the case with `--keep` and read
`<scratch>/runs/<id>/transcript.jsonl`. The `skill` tool calls show what the
agent chose and in what order.

One failure mode is not the model's choice: a `SKILL.md` whose YAML frontmatter
does not parse. OpenCode truncates a double-quoted `description` at the first
unescaped `"` inside it, so the agent never sees the trigger phrases after that
point. Check with:

```bash
python3 -c 'import sys,yaml; yaml.safe_load(open(sys.argv[1]).read().split("---",2)[1])' \
  flow/SKILL.md
```

The harness measures the choice; it does not repair the description.

## How a case is set up

1. Copy `fixtures/<fixture>/` to the scratch tree and `git init`.
2. Run the local binary:
   `vibe install --local --opencode --toolkit .agents/skills --no-plugins`.
   That links the skills into `$HOME/.agents/skills`, writes `AGENTS.md`, the
   flow cursor and the OpenCode plugin, and seeds the store — all inside a
   throwaway `$HOME`, so the machine's real skills and store are not touched.
3. Copy the installed template to a per-case repo, commit a baseline, apply
   `overlays/<overlay>/` if the case has one (that is the change under review),
   and overwrite the flow cursor from `fixtures/<fixture>/.eval-state.json` if
   present.
4. Run `opencode run --standalone --format json --auto '<prompt>'` once, with
   the repo as cwd and the throwaway `$HOME`.
5. Read the JSON event stream. A skill counts as loaded when the `skill` tool is
   called with that skill's id, when a `read` tool opens its `SKILL.md`, or when
   a tool result carries `<skill_content name="...">`. Skill directory names and
   displayed names differ (`vibe-root` shows as `vibe`, `vibe` shows as `flow`),
   so both are mapped through the `name:` frontmatter before comparison.

Why not just copy `.agents/skills/*`? Because the root skill describes itself as
the entry point "in a repo managed by vibe". A repo with the files copied in but
no install is not that repo, and a failure there would measure the setup, not
the description. `vibe install` is the cheap honest setup and is what a user
gets.

## Adding a case

Add an entry to `cases.json`:

```json
{
  "id": "short-id",
  "prompt": "the request a user would actually type",
  "expect": ["vibe", "flow"],
  "fixture": "api",
  "why": "which routing rule this covers"
}
```

- `expect: []` is a negative control: no skill may load.
- `fixture` defaults to `api`.
- `overlay` (optional) names a directory under `overlays/` copied over the repo
  after the baseline commit. Use it when the case needs a change to look at.
- `fixtures/<name>/.repos` lists subdirectories that are their own git repos
  (initialised and committed by the runner).
- `fixtures/<name>/.eval-state.json` is installed as the flow cursor after the
  install, for cases that need a live flow.

A fixture is a small, plausible repository, not a test suite: the agent should
have enough context to act without asking a question. Keep it small; every file
is context the model pays for.

## Why it is not in CI

Each case is a paid agent run and depends on a configured model, so it cannot be
a required check. It is run on demand, when a skill description changes or
before a release. The runner is a tracked `.sh`, so `shellcheck` covers it in
the normal lint leg; nothing invokes it there.

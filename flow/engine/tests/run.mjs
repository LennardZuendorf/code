#!/usr/bin/env node
// vibe-spec: literal-file
// engine/tests/run.mjs — the JS-suite harness: assert helpers, sandbox fixture
// builder, process-spawn helpers, and the test runner/discoverer.
//
// This is the foundation every later js-core unit's *.test.mjs runs under.
// Test files live alongside this one as engine/tests/*.test.mjs and register
// their cases by importing `test` from this module — the runner discovers
// and imports them, then executes the shared registry.
//
// Usage:
//   node engine/tests/run.mjs              # run every discovered test
//   node engine/tests/run.mjs <substring>   # run only tests whose file or
//                                            # name includes <substring>
//                                            # (repeatable: any match runs)
//
// Exit codes: 0 all selected tests passed; 1 at least one failed or the
// runner itself crashed while discovering/loading test files.

import { strict as nodeAssert } from 'node:assert';
import {
  readdirSync,
  readFileSync,
  mkdtempSync,
  mkdirSync,
  writeFileSync,
  copyFileSync,
  realpathSync,
  rmSync,
  utimesSync,
} from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const TESTS_DIR = __dirname;
const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');

// The ambient `vibe-flow`, resolved once from the PATH this process inherited.
// `set-state.sh` delegates to it when it is on PATH (F7), so a spawned shell
// oracle would take the binary's path instead of the fallback writer these
// suites pin. Nothing here installs it, so hiding it keeps a developer's
// machine and bare CI running the same code.
const VIBE_FLOW_BIN_DIR = (() => {
  const probe = spawnSync('bash', ['-c', 'command -v vibe-flow 2>/dev/null'], {
    encoding: 'utf8',
  });
  const found = (probe.stdout || '').trim();
  return found ? path.dirname(found) : null;
})();

function maskedPath(pathValue) {
  if (!VIBE_FLOW_BIN_DIR) return pathValue;
  return pathValue
    .split(':')
    .filter((entry) => entry !== VIBE_FLOW_BIN_DIR)
    .join(':');
}

// F7: strip that directory from THIS process's PATH — once, at module load, so
// every consumer agrees on one PATH.
//
// Masking only the children was the first cut and it was WRONG on exactly the
// machine the repo's own verification runs on: a directory holding both
// binaries (`cargo install` -> ~/.cargo/bin, or ./target/debug) lost `vibe-spec`
// for the spawned legs but kept it for the in-process legs, so the doctor parity
// matrix compared `warn tool.vibe-spec vibe-spec not installed` against
// `ok tool.vibe-spec vibe-spec present` and split six cases; one cursor case
// spawned `bash` with the raw `{...process.env}` and delegated for real. Both
// classes disappear when the mask is applied here instead: the engine's own
// `spawnSync` probes inherit this process's environment, every test file's raw
// spawn does too, and `runCommand`/`maskedEnv` build children from it.
if (process.env.PATH) process.env.PATH = maskedPath(process.env.PATH);

// maskedEnv — the environment a fixture child must get: this process's (already
// masked) environment plus `extra`. Raw `spawnSync` sites in *.test.mjs use it
// instead of `{...process.env, …}` so the mask has one spelling even if the
// module-load assignment above is ever revisited. Idempotent, so calling it from
// a child of a child changes nothing. An explicit `PATH` in `extra` still wins.
export function maskedEnv(extra = {}) {
  const env = { ...process.env };
  if (process.env.PATH) env.PATH = maskedPath(process.env.PATH);
  Object.assign(env, extra);
  return env;
}

const CLI_PATH = path.join(REPO_ROOT, 'flow', 'engine', 'cli.mjs');

// ---------------------------------------------------------------------------
// HERMETICITY — the developer's own git configuration must not change what this
// suite proves (inject-triggers/6 fix round 3).
//
// The stop-gate parity fixtures compare a frozen bash oracle (plain
// `git status --porcelain`, collapsing untracked directories) against the
// engine (`-uall`, enumerating them). A `~/.gitconfig` carrying
//   [status]
//     showUntrackedFiles = all
// makes the ORACLE enumerate too, the two agree, and the KNOWN DIVERGENCE pin
// turns into a false red — on the machine of whoever happens to have that
// setting, and nowhere else. Reproduced exactly that way before this fix:
// `HOME=<fake with that config> node run.mjs` -> 659 passed, 2 failed.
//
// Neutralized here, once, on the SHARED harness rather than at the one call
// site that noticed. Three variables for the config FILES because git's own
// precedence needs all three: GIT_CONFIG_GLOBAL/SYSTEM redirect the two config
// files (git >= 2.32), GIT_CONFIG_NOSYSTEM covers older gits that ignore
// GIT_CONFIG_SYSTEM. Config carried in the environment itself is deleted below.
//
// Set on process.env, not merely passed to runCommand: the engine's own
// `spawnSync('git', …)` runs IN THIS PROCESS and inherits from here, and
// runCommand builds every child env from `{...process.env}`, so one assignment
// covers the in-process spawns, the oracle's bash, and the fixtures' own
// `git init`/`add`/`commit` alike. This is the same "delete it, do not merely
// not set it" rule `unsetEnv` exists for, applied to a variable git reads from
// a FILE rather than from the environment — the only way to delete a file's
// influence is to point git at a different one.
//
// Deliberately global to the suite, not scoped to the gate fixtures: any test
// that shells out to git inherits the same clean configuration, so a future
// fixture cannot quietly depend on a developer's aliases, `core.autocrlf`, or
// `status.showUntrackedFiles`. Asserted live in parity.test.mjs, in BOTH
// ambient states (a fake HOME that sets the option, and an empty one).
process.env.GIT_CONFIG_GLOBAL = '/dev/null';
process.env.GIT_CONFIG_SYSTEM = '/dev/null';
process.env.GIT_CONFIG_NOSYSTEM = '1';
// The repository-location variables are deleted for the same reason
// (review-hardening/9). A git hook or a pre-commit wrapper exports GIT_DIR and
// GIT_INDEX_FILE, and both beat `-C` and `cwd`: every fixture `git init`,
// `git config` and `git commit` would then act on the developer's own repo, and
// every `git status` would read it. GIT_CEILING_DIRECTORIES does not stop that.
// Asserted with a decoy repo in parity.test.mjs, and each name one at a time.
for (const key of [
  'GIT_DIR',
  'GIT_WORK_TREE',
  'GIT_INDEX_FILE',
  'GIT_COMMON_DIR',
  'GIT_OBJECT_DIRECTORY',
  'GIT_ALTERNATE_OBJECT_DIRECTORIES',
  'GIT_NAMESPACE',
]) {
  delete process.env[key];
}
// Git also reads config from the environment, and no file redirect reaches it:
// `git -c k=v` exports GIT_CONFIG_PARAMETERS to the hooks it runs, and
// GIT_CONFIG_COUNT with GIT_CONFIG_KEY_n / GIT_CONFIG_VALUE_n does the same.
// Either one can carry status.showUntrackedFiles=all, so both are deleted
// (review-hardening/9). The KEY/VALUE sweep is exact: it never matches the
// GIT_CONFIG_GLOBAL, GIT_CONFIG_SYSTEM or GIT_CONFIG_NOSYSTEM set above.
// Asserted per variable, and with a child runner, in parity.test.mjs.
delete process.env.GIT_CONFIG_PARAMETERS;
delete process.env.GIT_CONFIG_COUNT;
for (const key of Object.keys(process.env)) {
  if (/^GIT_CONFIG_(KEY|VALUE)_\d+$/.test(key)) delete process.env[key];
}

// Fixtures own their project root. Tests of caller context set it explicitly.
// Inherited session context must not confine every temporary fixture to the caller.
delete process.env.CLAUDE_PROJECT_DIR;

// ---------------------------------------------------------------------------
// Assert helpers
// ---------------------------------------------------------------------------

export function assert(cond, msg = 'assertion failed') {
  if (!cond) throw new Error(msg);
}

export function assertEqual(actual, expected, msg) {
  nodeAssert.deepStrictEqual(
    actual,
    expected,
    msg ?? `expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`,
  );
}

export function assertMatch(str, re, msg) {
  assert(
    typeof str === 'string' && re.test(str),
    msg ?? `expected ${JSON.stringify(str)} to match ${re}`,
  );
}

export function assertIncludes(haystack, needle, msg) {
  assert(
    typeof haystack === 'string' && haystack.includes(needle),
    msg ?? `expected ${JSON.stringify(haystack)} to include ${JSON.stringify(needle)}`,
  );
}

// A test calls `skip(reason)` to opt out of an unmet precondition (e.g. no
// jq on PATH) — it must show up in the summary as a SKIP, never silently
// count as a pass. A plain early `return` inside a passing test body is
// indistinguishable from "ran and asserted nothing was wrong"; the CI leg
// that strips jq from PATH needs to see how many assertions actually ran.
export class Skipped extends Error {
  constructor(reason = 'skipped') {
    super(reason);
    this.name = 'Skipped';
  }
}

export function skip(reason) {
  throw new Skipped(reason);
}

// ---------------------------------------------------------------------------
// The jq-half gate (js-core/8 fix round 2, re-review Finding 5)
// ---------------------------------------------------------------------------
//
// `skip()` above made the jq half of the parity matrix report honestly. It did
// not make anything REQUIRE that half to run. With jq absent the suite prints
// `289 passed, 0 failed, 44 skipped` and exits 0 — so a runner image that
// dropped preinstalled jq would silently stop verifying R2 ("ported command
// output matches its bash original") on every leg, with both CI legs green and
// a skip count nobody asserts on. That is the same vacuous-green shape the
// zero-discovered-files guard in main() exists to prevent, one level up.
//
// The matrix generates its cases as `<case> x jq` / `<case> x no-jq`, so the
// population is identified by name — a convention, which is why the gate fails
// LOUDLY (not silently) when nothing matches it any more.
export const JQ_LEG_NAME_RE = / x jq$/;

// The OTHER half of the same matrix. It is what makes the gate's applicability
// self-anchoring: a run that carries `x no-jq` legs but no `x jq` legs is not a
// run without a matrix, it is a run whose jq half has been renamed away — the
// exact disarm that used to happen silently. Exported so runner.test.mjs and
// parity.test.mjs share one spelling of the convention instead of three.
export const NO_JQ_LEG_NAME_RE = / x no-jq$/;

// CI's own jq-stripped leg is SUPPOSED to skip the entire jq half; a runner
// that has quietly lost jq looks identical from inside the process. Only an
// explicit signal can separate them, so the stripped leg declares itself with
// VIBE_NO_JQ=1 — and the gate then holds it to that claim in both directions.
export function jqHalfVerdict({ total, executed, noJqOptIn }) {
  if (total === 0) {
    return {
      ok: false,
      reason:
        `no test name matched ${JQ_LEG_NAME_RE} — the parity matrix's jq legs have been renamed or removed. ` +
        'The jq-half gate is counting an empty population and can no longer fail; ' +
        'update JQ_LEG_NAME_RE in tests/run.mjs to the new naming convention.',
    };
  }
  if (noJqOptIn) {
    if (executed > 0) {
      return {
        ok: false,
        reason:
          `VIBE_NO_JQ=1 was set but ${executed} of ${total} jq-leg tests executed — jq is still reachable. ` +
          'This leg exists to exercise the no-jq degrade paths; it is not stripping jq, so that half is the one not running.',
      };
    }
    return { ok: true, reason: `jq half deliberately skipped (VIBE_NO_JQ=1): 0 of ${total} jq-leg tests ran` };
  }
  if (executed === 0) {
    return {
      ok: false,
      reason:
        `the jq half of the parity matrix did not run: 0 of ${total} jq-leg tests executed (all skipped). ` +
        'jq is missing from PATH, so every `x jq` case degenerates into a duplicate of its no-jq twin. ' +
        'Install jq — or, if this is the deliberate jq-stripped leg, set VIBE_NO_JQ=1 so the skip is declared.',
    };
  }
  return { ok: true, reason: `jq half ran: ${executed} of ${total} jq-leg tests executed` };
}

export async function assertThrows(fn, msg) {
  let threw = false;
  try {
    await fn();
  } catch {
    threw = true;
  }
  assert(threw, msg ?? 'expected function to throw');
}

// ---------------------------------------------------------------------------
// Process-spawn helpers (used by parity tests against the bash originals too)
// ---------------------------------------------------------------------------

// Spawns any command synchronously and normalizes the result shape. Never
// throws on a non-zero exit — callers assert on `.code`. It DOES throw when the
// command could not be run at all; see the throw below for why that is not an
// ordinary exit.
//
// `opts.unsetEnv` is a list of variable names DELETED from the child's
// environment. Not naming a variable in `opts.env` is not the same as the child
// not having it: the base is `process.env`, so whatever the runner inherited is
// inherited again. A control case that means "this variable is absent" must say
// so, or it silently becomes "absent unless someone upstream set it" — a test
// that passes only because the ambient environment happened to be clean. This
// suite has been bitten by that shape twice now (CLAUDE_PROJECT_DIR in
// flow/tests/run.sh, VIBE_NO_JQ in runner.test.mjs's own jq-gate case, which
// failed on CI's jq-stripped leg and nowhere else), so the escape lives on the
// shared helper rather than being hand-rolled per site.
// Order matters and used to be backwards (js-core/8 fix round 2 re-review,
// Minor 1): deleting AFTER the merge made `unsetEnv` win over a value the
// caller passed explicitly in `opts.env`, while the paragraph above said the
// opposite. `unsetEnv` is a list of names not to INHERIT, so it applies to the
// inherited base and an explicit `opts.env` value still wins — which is the
// only reading under which passing both is not simply a contradiction. Pinned
// in both directions in runner.test.mjs.
export function runCommand(cmd, args = [], opts = {}) {
  // maskedEnv() carries the module-load PATH mask (F7, see above) and keeps
  // `opts.env` authoritative — an explicit PATH (the jq-less shims) still wins.
  const env = maskedEnv();
  for (const key of opts.unsetEnv ?? []) delete env[key];
  Object.assign(env, opts.env ?? {});
  const result = spawnSync(cmd, args, {
    cwd: opts.cwd ?? REPO_ROOT,
    env,
    input: opts.input,
    encoding: 'utf8',
    // Undefined leaves Node's own default in place. A caller that expects more
    // output than that must say how much: overrunning the ceiling is an
    // ENOBUFS `error`, which the throw below now refuses to hide behind a
    // truncated stdout.
    maxBuffer: opts.maxBuffer,
  });
  // A null `status` is NOT an ordinary exit. spawnSync reports "the command
  // never ran" (ENOENT, EACCES, a bad cwd) in `error` and leaves `status` null,
  // and `null !== 0` — so every `assert(result.code !== 0)` in this suite would
  // read a missing bash/git/node/jq as the failure it was hoping for and report
  // green having exercised nothing. That is active rule 1's vacuous green.
  // Throw instead, naming the command and its arguments so the red build says
  // what to install. Pinned in harness.test.mjs.
  if (result.error) {
    throw new Error(
      `runCommand: could not run \`${[cmd, ...args].join(' ')}\`: ${result.error.message}`,
    );
  }
  return {
    // The other null-status case: a child killed by a signal. It DID run, so it
    // is not a spawn error, but it did not exit cleanly either — reporting the
    // signal by name keeps it distinguishable from both a clean exit and a
    // numeric failure, instead of collapsing into the same misleading null.
    code: result.signal ? `signal:${result.signal}` : result.status,
    stdout: result.stdout ?? '',
    stderr: result.stderr ?? '',
    error: result.error ?? null,
  };
}

// Convenience wrapper for invoking the vibe CLI under test.
export function runCli(args = [], opts = {}) {
  return runCommand(process.execPath, [CLI_PATH, ...args], opts);
}

// Builds a throwaway copy of cli.mjs whose COMMANDS array carries one extra
// placeholder name, alongside an empty commands/ dir for it to resolve
// against. Every real command (state/orders/doctrine/doctor/hook/render) is
// implemented, so cli.mjs's dispatch-error paths ("module
// genuinely missing" vs "module exists but its own import is broken") have
// no real unimplemented command left to exercise them against — this gives
// dispatch-error.test.mjs / cli.test.mjs a synthetic one without touching
// the real, shipped COMMANDS array. Returns {cliPath, commandsDir,
// placeholder, cleanup()}.
export function makeCliWithPlaceholderCommand(placeholder = 'zzz-test-placeholder') {
  const dir = mkTempRoot('vibe-cli-placeholder-');
  const src = readFileSync(CLI_PATH, 'utf8');
  const marker = /const COMMANDS = \[([^\]]*)\];/;
  assert(marker.test(src), 'cli.mjs COMMANDS array literal has changed shape — update this test helper');
  const patched = src.replace(marker, (_m, list) => `const COMMANDS = [${list}, '${placeholder}'];`);
  const cliPath = path.join(dir, 'cli.mjs');
  writeFileSync(cliPath, patched);
  const commandsDir = path.join(dir, 'commands');
  mkdirSync(commandsDir, { recursive: true });

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(dir, { recursive: true, force: true });
  }

  return { cliPath, commandsDir, placeholder, cleanup };
}

// ---------------------------------------------------------------------------
// Sandbox fixture builder
// ---------------------------------------------------------------------------

// mkTempRoot — mkdtempSync, then realpath. The ONLY correct way to build a temp
// root a fixture will later compare a resolved path against.
//
// os.tmpdir() hands back the UNRESOLVED $TMPDIR (on macOS `/var/folders/…`,
// where /var is a symlink to private/var), but Node's ESM loader realpaths
// `import.meta.url` — so any module imported out of that fixture sees
// `/private/var/folders/…` and every self-relative path it derives is in the
// canonical form. Comparing that against the raw mkdtempSync string fails on
// macOS while passing on Linux, where /tmp is a real directory (js-core/8 fix
// round 1: 9 of the 10 macOS engine failures were exactly this). Normalizing
// here — not in root.mjs — keeps the production resolver free of a realpathSync
// on its hot path; the canonical path is the right thing for it to return.
export function mkTempRoot(prefix) {
  return realpathSync(mkdtempSync(path.join(tmpdir(), prefix)));
}

// Builds a throwaway temp repo containing a flow/state.json cursor and a
// flow/state-machine.json (copied byte-for-byte from the real repo so
// fixtures never drift from the actual machine definition). Returns paths
// and a cleanup() that removes the whole sandbox.
export function makeSandbox({ cursor } = {}) {
  const dir = mkTempRoot('vibe-engine-test-');
  const flowDir = path.join(dir, 'flow');
  mkdirSync(flowDir, { recursive: true });

  const machineSrc = path.join(REPO_ROOT, 'flow', 'state-machine.json');
  const machinePath = path.join(flowDir, 'state-machine.json');
  copyFileSync(machineSrc, machinePath);

  const cursorPath = path.join(flowDir, 'state.json');
  const cursorBody = cursor ?? {
    flow: 'idle',
    phase: 'idle',
    feature: null,
    updated: '2026-01-01T00:00:00Z',
  };
  writeFileSync(cursorPath, `${JSON.stringify(cursorBody, null, 2)}\n`);

  // Marker so self-relative/marker root resolution has something to find on
  // a bare non-git target, mirroring the "stranger eval" fixture shape.
  mkdirSync(path.join(dir, '.spec'), { recursive: true });

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(dir, { recursive: true, force: true });
  }

  return { dir, flowDir, cursorPath, machinePath, cleanup };
}

// makeHookSandbox — a real INSTALL-shaped layout: <root>/.agents/skills/vibe/
// {state.json, state-machine.json, SKILL.md, scripts/detect-context.sh,
// warnings.log?, evidence/}. Mirrors what `install.sh` lays down, handcrafted
// (not run through bash install.sh) to keep the suite fast and hermetic.
//
// Shared here rather than owned by hook.test.mjs (js-core/8 final review, I3):
// parity.test.mjs's guard/gate oracle differential spawns the FROZEN bash hooks
// (flow/hooks-fallback/pre-tool-use-guard.sh and
// oracles/bash/flow/hooks-fallback/stop-gate.sh) and the live stop-gate
// fallback, which self-locate through exactly this layout
// ($ROOT/.agents/skills/vibe/scripts/detect-context.sh, and detect-context.sh's
// own SKILL_DIR=scripts/..). A second, hand-copied fixture in the parity file
// could drift from the one hook.test.mjs asserts against, and then the two
// suites would be honest about DIFFERENT layouts.
export function makeHookSandbox({ cursor, includeDetect = true, gitInit = false } = {}) {
  const dir = mkTempRoot('vibe-hook-test-');
  const vibeDir = path.join(dir, '.agents', 'skills', 'vibe');
  const scriptsDir = path.join(vibeDir, 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  copyFileSync(path.join(REPO_ROOT, 'flow', 'state-machine.json'), path.join(vibeDir, 'state-machine.json'));
  writeFileSync(
    path.join(vibeDir, 'SKILL.md'),
    readFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), 'utf8'),
  );
  if (includeDetect) {
    copyFileSync(
      path.join(REPO_ROOT, 'flow', 'scripts', 'detect-context.sh'),
      path.join(scriptsDir, 'detect-context.sh'),
    );
  }
  const cursorPath = path.join(vibeDir, 'state.json');
  const cursorBody = cursor ?? { flow: 'idle', phase: 'idle', feature: null, updated: '2026-01-01T00:00:00Z' };
  writeFileSync(cursorPath, `${JSON.stringify(cursorBody, null, 2)}\n`);
  mkdirSync(path.join(dir, '.spec'), { recursive: true });

  if (gitInit) {
    // Ignoring these exit codes handed callers a sandbox that is not a
    // repository while `gitInit: true` said it was — every git-shaped assertion
    // against it would then be about the failure to initialise, not about the
    // code. Surface the failure here, where it names the command that failed.
    for (const gitArgs of [
      ['init', '-q'],
      ['-C', dir, 'config', 'user.email', 't@t'],
      ['-C', dir, 'config', 'user.name', 't'],
      ['-C', dir, 'config', 'commit.gpgsign', 'false'],
      ['-C', dir, 'config', 'tag.gpgsign', 'false'],
    ]) {
      const r = runCommand('git', gitArgs, { cwd: dir });
      assert(
        r.code === 0,
        `makeHookSandbox({gitInit:true}): \`git ${gitArgs.join(' ')}\` exited ${r.code}: ${r.stderr}`,
      );
    }
  }

  const skillsDir = path.join(dir, '.agents', 'skills');
  const warnLogPath = path.join(vibeDir, 'warnings.log');

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(dir, { recursive: true, force: true });
  }

  return { dir, root: dir, vibeDir, skillsDir, scriptsDir, cursorPath, warnLogPath, cleanup };
}

// makeNestedSandbox — review-hardening/9 and /10. The project is NOT the git
// toplevel: git is initialised in `<outer>`, and the install-shaped project
// lives at `<outer>/sub`. Porcelain paths are toplevel-relative, so a gate that
// neither scopes to the project nor strips `rev-parse --show-prefix` looks for
// `<outer>/sub/sub/...` and sees nothing.
//
// Layout (all committed, then the receipt is stamped 2020 so anything written
// later is newer):
//   <outer>/sub/.agents/skills/vibe/{state.json, state-machine.json, SKILL.md,
//     scripts/detect-context.sh, evidence/quick.md}
//   <outer>/sub/src.txt
//   <outer>/sub/.vibe/run/last-inject   tracked, so an edit reports the FILE (a
//                                   wholly-untracked .vibe/ collapses to one
//                                   directory row without -uall)
//
// Signing is off and every setup command's exit status is checked (lesson
// "Sandbox git repos set commit.gpgsign false"). `ceilingEnv` stops git from
// walking above the sandbox, so no enclosing repository can leak in; a caller
// runs its git-reading code inside `sb.withCeiling(fn)`, which sets it on
// process.env (the engine's own spawnSync and every runCommand child inherit
// from there) and restores the previous value.
//
// `trackProject: false` commits only `<outer>/README.md` and leaves the whole
// project untracked, as a new monorepo package is: `git status --porcelain -- .`
// run in `<outer>/sub` then reports the project as ONE `?? sub/` record.
export function makeNestedSandbox({ cursor, trackProject = true } = {}) {
  const outer = mkTempRoot('vibe-nested-test-');
  const dir = path.join(outer, 'sub');
  const vibeDir = path.join(dir, '.agents', 'skills', 'vibe');
  const scriptsDir = path.join(vibeDir, 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  copyFileSync(path.join(REPO_ROOT, 'flow', 'state-machine.json'), path.join(vibeDir, 'state-machine.json'));
  copyFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), path.join(vibeDir, 'SKILL.md'));
  copyFileSync(
    path.join(REPO_ROOT, 'flow', 'scripts', 'detect-context.sh'),
    path.join(scriptsDir, 'detect-context.sh'),
  );
  const cursorPath = path.join(vibeDir, 'state.json');
  const cursorBody = cursor ?? { flow: 'quick', phase: 'verify', feature: null, updated: '2026-01-01T00:00:00Z' };
  writeFileSync(cursorPath, `${JSON.stringify(cursorBody, null, 2)}\n`);
  mkdirSync(path.join(vibeDir, 'evidence'), { recursive: true });
  const receipt = path.join(vibeDir, 'evidence', 'quick.md');
  writeFileSync(receipt, 'commands + output\n');
  writeFileSync(path.join(dir, 'src.txt'), 'v1\n');
  mkdirSync(path.join(dir, '.vibe', 'run'), { recursive: true });
  writeFileSync(path.join(dir, '.vibe', 'run', 'last-inject'), 'idle\n');

  if (!trackProject) writeFileSync(path.join(outer, 'README.md'), 'outer\n');

  const ceilingEnv = { GIT_CEILING_DIRECTORIES: path.dirname(outer) };
  for (const gitArgs of [
    ['init', '-q'],
    ['config', 'user.email', 't@t'],
    ['config', 'user.name', 't'],
    ['config', 'commit.gpgsign', 'false'],
    ['config', 'tag.gpgsign', 'false'],
    trackProject ? ['add', '-A'] : ['add', 'README.md'],
    ['commit', '-qm', 'init'],
  ]) {
    const r = runCommand('git', gitArgs, { cwd: outer, env: ceilingEnv });
    assert(r.code === 0, `makeNestedSandbox: \`git ${gitArgs.join(' ')}\` exited ${r.code}: ${r.stderr}`);
  }
  const past = new Date('2020-01-01T00:00:00Z');
  utimesSync(receipt, past, past);

  function withCeiling(fn) {
    const had = Object.prototype.hasOwnProperty.call(process.env, 'GIT_CEILING_DIRECTORIES');
    const prev = process.env.GIT_CEILING_DIRECTORIES;
    process.env.GIT_CEILING_DIRECTORIES = ceilingEnv.GIT_CEILING_DIRECTORIES;
    try {
      return fn();
    } finally {
      if (had) process.env.GIT_CEILING_DIRECTORIES = prev;
      else delete process.env.GIT_CEILING_DIRECTORIES;
    }
  }

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(outer, { recursive: true, force: true });
  }

  return {
    outer,
    dir,
    root: dir,
    vibeDir,
    scriptsDir,
    cursorPath,
    receipt,
    warnLogPath: path.join(vibeDir, 'warnings.log'),
    ceilingEnv,
    withCeiling,
    cleanup,
  };
}

// makeContentSandbox — a hook-shaped sandbox (root + installed vibeDir) PLUS a
// content tree: shipped defaults, shipped blocks, project `.vibe/blocks`
// overrides, and a project vibe.json. Every argument is optional, so a test can
// build exactly the layer it is about — including the "no content at all" case,
// which is the degrade baseline.
//
// Shared here for the same reason makeHookSandbox is (js-core/8 final review,
// I3): content.test.mjs asserts what the channels COMPOSE and hook.test.mjs
// asserts what a turn EMITS from those same channels. Two hand-copied fixtures
// would let the two suites be honest about different content trees.
export function makeContentSandbox({ defaults, project, blocks = {}, userBlocks = {}, cursor } = {}) {
  const sb = makeHookSandbox({ cursor });
  const contentDir = path.join(sb.vibeDir, 'content');
  if (defaults !== undefined) {
    mkdirSync(contentDir, { recursive: true });
    writeFileSync(
      path.join(contentDir, 'vibe.default.json'),
      typeof defaults === 'string' ? defaults : `${JSON.stringify(defaults, null, 2)}\n`,
    );
  }
  for (const [rel, body] of Object.entries(blocks)) {
    const file = path.join(contentDir, 'blocks', rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, body);
  }
  for (const [rel, body] of Object.entries(userBlocks)) {
    const file = path.join(sb.dir, '.vibe', 'blocks', rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, body);
  }
  if (project !== undefined) {
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      typeof project === 'string' ? project : `${JSON.stringify(project, null, 2)}\n`,
    );
  }
  return { ...sb, ctx: { root: sb.dir, vibeDir: sb.vibeDir, skillsDir: sb.skillsDir } };
}

// ---------------------------------------------------------------------------
// Test registry + runner
// ---------------------------------------------------------------------------

const registry = []; // { file, name, fn }
let currentFile = '(unknown)';

function setCurrentFile(file) {
  currentFile = file;
}

// Test files call: import { test } from './run.mjs'; test('name', async () => {...})
export function test(name, fn) {
  registry.push({ file: currentFile, name, fn });
}

// Read-only view of the registry, so a test can assert on the SHAPE of the
// suite itself (see runner.test.mjs's jq-leg population floor) without being
// able to mutate what will run.
export function registeredTests() {
  return registry.map(({ file, name }) => ({ file, name }));
}

function discoverTestFiles() {
  return readdirSync(TESTS_DIR)
    .filter((f) => f.endsWith('.test.mjs'))
    .sort()
    .map((f) => path.join(TESTS_DIR, f));
}

async function loadTestFiles(files) {
  for (const file of files) {
    setCurrentFile(path.basename(file));
    await import(pathToFileURL(file).href);
  }
}

function selectTests(filters) {
  if (filters.length === 0) return registry;
  return registry.filter(
    ({ file, name }) => filters.some((f) => file.includes(f) || name.includes(f)),
  );
}

async function main() {
  const filters = process.argv.slice(2);
  const files = discoverTestFiles();

  if (files.length === 0) {
    // Fail loud: a runner that reports "0 total, exit 0" on broken
    // discovery is indistinguishable from a runner that ran everything and
    // found it clean. Units 2-8 drive this via filtered runs — a typo or a
    // discovery bug must not read as green.
    console.error('no test files found (engine/tests/*.test.mjs) — treating as a failure');
    process.exitCode = 1;
    return;
  }

  await loadTestFiles(files);

  const selected = selectTests(filters);
  if (filters.length > 0 && selected.length === 0) {
    console.error(`no tests matched filter(s): ${filters.join(', ')} — treating as a failure`);
    process.exitCode = 1;
    return;
  }

  let pass = 0;
  let fail = 0;
  let skipped = 0;
  let jqLegTotal = 0;
  let jqLegExecuted = 0;
  let noJqLegTotal = 0;

  for (const { file, name, fn } of selected) {
    const isJqLeg = JQ_LEG_NAME_RE.test(name);
    if (isJqLeg) jqLegTotal += 1;
    if (NO_JQ_LEG_NAME_RE.test(name)) noJqLegTotal += 1;
    try {
      await fn();
      pass += 1;
      if (isJqLeg) jqLegExecuted += 1;
      console.log(`  ok    ${file} :: ${name}`);
    } catch (err) {
      if (err instanceof Skipped) {
        skipped += 1;
        console.log(`  skip  ${file} :: ${name} (${err.message})`);
        continue;
      }
      fail += 1;
      // A jq leg that RAN and failed still ran — the gate below asks whether the
      // half executed, not whether it passed; `fail` already carries that.
      if (isJqLeg) jqLegExecuted += 1;
      console.log(`  FAIL  ${file} :: ${name}`);
      console.log(`        ${err && err.stack ? err.stack : err}`);
    }
  }

  console.log('');
  console.log(`${pass} passed, ${fail} failed, ${skipped} skipped, ${selected.length} total`);

  // Only a full, unfiltered run of the real suite can speak for the matrix.
  // A filtered run deliberately selects a subset, and runner.test.mjs spawns
  // this file against synthetic single-test directories — neither carries the
  // parity matrix, so neither is evidence about it either way.
  //
  // Applicability is DERIVED from what actually registered, never from a
  // filename. It used to be `path.basename(f) === 'parity.test.mjs'`: a
  // hand-written name pinned by nothing, so `git mv parity.test.mjs
  // parity-matrix.test.mjs` — an ordinary refactor with no reason to touch this
  // file — switched the whole gate off and both CI legs stayed green
  // (js-core/8 fix round 2 re-review, Important 3; .spec/lessons.md: hand-written
  // values rot silently).
  //
  // Either half of the matrix makes the gate applicable, which is what stops the
  // derivation from being self-disarming: renaming only the `x jq` legs leaves
  // `x no-jq` legs registered, so the gate still runs and reports a jq-leg
  // population of ZERO — loudly — instead of quietly concluding there is no
  // matrix here. Renaming BOTH halves is caught by parity.test.mjs's structural
  // matrix floor and runner.test.mjs's registry floor.
  let jqGateFailed = false;
  const carriesMatrix = jqLegTotal > 0 || noJqLegTotal > 0;
  if (filters.length === 0 && carriesMatrix) {
    const verdict = jqHalfVerdict({
      total: jqLegTotal,
      executed: jqLegExecuted,
      noJqOptIn: process.env.VIBE_NO_JQ === '1',
    });
    if (verdict.ok) {
      console.log(`jq half: ${verdict.reason}`);
    } else {
      jqGateFailed = true;
      console.error(`jq-half gate: ${verdict.reason}`);
    }
  }

  process.exitCode = fail > 0 || jqGateFailed ? 1 : 0;
}

// `__filename` comes from `import.meta.url`, which Node's ESM loader has already
// realpath'd — so argv[1] must be realpath'd too, not merely path.resolve'd
// (which normalizes `.`/`..` but never follows symlinks). Without this the
// runner silently no-ops to exit 0 whenever any component of its invocation path
// is a symlink: `.agents/skills/vibe` -> `flow/`, a symlinked checkout, or every
// macOS temp dir (/var -> private/var). realpathSync throws on a path that does
// not exist, so fall back to the plain resolution.
const argvPath = (() => {
  const raw = process.argv[1];
  if (!raw) return null;
  try {
    return realpathSync(raw);
  } catch {
    return path.resolve(raw);
  }
})();
const isMain = argvPath !== null && argvPath === __filename;
if (isMain) {
  main().catch((err) => {
    console.error('test runner crashed:', err && err.stack ? err.stack : err);
    process.exitCode = 1;
  });
}

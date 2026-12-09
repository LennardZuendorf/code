// vibe-spec: literal-file
// engine/tests/parity.test.mjs — the cross-command parity matrix (js-core/8,
// R1, R2, R5): every ported command x 5 cursor states x {jq, no-jq}, plus
// hook.mjs (js-core/7's orchestration layer, not a bash-oracle port itself,
// but held to the same never-diverges bar for its two oracle-backed
// sub-hooks). Each per-command *.test.mjs file already carries its own deep,
// adversarial matrix (missing markers, corrupt cursors, escaping-sensitive
// features, ...) — this file's job is breadth, not depth: one small,
// systematically-looped table proving the whole surface area combines
// cleanly, so a regression that only shows up when e.g. doctor AND a
// feature.impl cursor AND no-jq combine has somewhere to be caught.
//
// The 5 cursor states (tech.md's own matrix definition): cursor absent,
// idle, feature.impl with a feature, feature.impl with a null feature,
// quick.verify.
//
// The no-jq leg reuses the REAL mkshim() (and its mktmp() helper) from
// flow/tests/adapters/run.sh, extracted by function name at test time —
// never hand-copied — so this suite's PATH-stripping is byte-identical to
// the bash suite's own, per tech.md: "The jq-absent leg uses the existing
// mkshim helper ... so both suites shim identically." Do NOT fold doctrine's
// own CLAUDE_PROJECT_DIR cursor-precedence axis in here — that axis is
// doctrine-specific (see root.mjs's resolveProjectCursorDir() header); state,
// orders, doctor, and hook have no such axis, and doctrine.test.mjs already
// owns that coverage in full.

import {
  mkdirSync,
  writeFileSync,
  readFileSync,
  copyFileSync,
  existsSync,
  rmSync,
  utimesSync,
  symlinkSync,
  readdirSync,
  chmodSync,
  statSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
  test,
  assert,
  assertEqual,
  assertMatch,
  skip,
  makeSandbox,
  makeHookSandbox,
  makeNestedSandbox,
  runCommand,
  runCli,
  mkTempRoot,
  registeredTests,
} from './run.mjs';
import { runSet } from '../commands/state.mjs';
import { runOrders } from '../commands/orders.mjs';
import { runDoctrine } from '../commands/doctrine.mjs';
import { runDoctor } from '../commands/doctor.mjs';
import {
  runDoctrineHook,
  runInjectHook,
  runGuardHook,
  runGateHook,
} from '../commands/hook.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const ORDERS_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'orders.sh');
const DOCTRINE_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'doctrine.sh');
const SET_STATE_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'set-state.sh');
const DOCTOR_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'doctor.sh');
const VALIDATE_STATE_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'validate-state.sh');
const ADAPTERS_RUN_SH = path.join(REPO_ROOT, 'flow', 'tests', 'adapters', 'run.sh');
// The two FROZEN pre-port bash hooks — the only oracles guard/gate have, because
// js-core/7 replaced the real hooks with Node shims IN PLACE. See those files'
// own headers.
//
// GUARD_ORACLE is still the live flow/hooks-fallback/ copy: the frozen copy under
// oracles/ differs from it, so a repoint would change behaviour.
// GATE_ORACLE is the byte-frozen copy under oracles/ (pinned by
// oracles/MANIFEST.sha256), and GATE_LIVE is the shipped no-node fallback
// (review-hardening/9). The live file is the one that gets fixed; the oracle
// never does.
const GUARD_ORACLE = path.join(REPO_ROOT, 'flow', 'hooks-fallback', 'pre-tool-use-guard.sh');
const GATE_ORACLE = path.join(REPO_ROOT, 'oracles', 'bash', 'flow', 'hooks-fallback', 'stop-gate.sh');
const GATE_LIVE = path.join(REPO_ROOT, 'flow', 'hooks-fallback', 'stop-gate.sh');
const REAL_SKILL_MD = readFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), 'utf8');
const REAL_MACHINE_SRC = path.join(REPO_ROOT, 'flow', 'state-machine.json');
const REAL_DEPS_SRC = path.join(REPO_ROOT, 'flow', 'reference', 'deps.json');

const JQ_PRESENT = runCommand('bash', ['-c', 'command -v jq >/dev/null 2>&1']).code === 0;

// ---------------------------------------------------------------------------
// mkshim() reuse — extracted verbatim from adapters/run.sh, not sourced (the
// rest of that file is a monolithic test script, not a library) and not
// hand-copied. A single lazily-built, memoized "jq excluded" shim dir serves
// the whole matrix, mirroring doctor.test.mjs's own noJqPath() memoization
// pattern (left in the OS tmpdir for the run, same as that helper).
// ---------------------------------------------------------------------------

function extractBashFunction(src, name) {
  const lines = src.split('\n');
  const startIdx = lines.findIndex((l) => l.trim().startsWith(`${name}() {`));
  if (startIdx === -1) {
    throw new Error(`bash function '${name}' not found in ${ADAPTERS_RUN_SH} — its shape changed`);
  }
  const startLine = lines[startIdx];
  if (/\}\s*$/.test(startLine)) return startLine; // single-line function
  const body = [startLine];
  for (let i = startIdx + 1; i < lines.length; i += 1) {
    body.push(lines[i]);
    if (lines[i].trim() === '}') break;
  }
  return body.join('\n');
}

const ADAPTERS_SRC = readFileSync(ADAPTERS_RUN_SH, 'utf8');
const MKTMP_FN = extractBashFunction(ADAPTERS_SRC, 'mktmp');
const MKSHIM_FN = extractBashFunction(ADAPTERS_SRC, 'mkshim');

let cachedNoJqShimDir;
function noJqShimDir() {
  if (cachedNoJqShimDir !== undefined) return cachedNoJqShimDir;
  const script = `${MKTMP_FN}\n${MKSHIM_FN}\nmkshim jq`;
  const res = runCommand('bash', ['-c', script]);
  assert(res.code === 0, `mkshim() failed while building the no-jq shim: ${res.stderr}`);
  const dir = res.stdout.trim();
  assert(dir.length > 0, 'mkshim() printed an empty dir path');

  // Review round 1, Minor 3: a semantically-broken mkshim BODY (one that
  // still leaves jq reachable) was caught only incidentally — 5 doctor legs
  // went red because doctor is handed jqPresent:false while its oracle sees
  // jq, and the other 20 no-jq legs would have run WITH jq and reported
  // green. Assert the postcondition directly, so shim failure is loud and
  // immediate rather than a side effect five tests later.
  const probe = runCommand(path.join(dir, 'bash'), ['-c', 'command -v jq'], { env: { PATH: dir } });
  assert(
    probe.code !== 0 && probe.stdout.trim() === '',
    `mkshim jq produced a dir where jq is STILL reachable (${probe.stdout.trim()}) — every "no-jq" leg below would silently run with jq`,
  );

  // No `vibe-spec` in this shim either. Unlike doctor.test.mjs's own farm, this
  // one does NOT scan every PATH entry — mkshim() links a fixed tool whitelist
  // (bash sh mkdir … jq), so it carries neither tool by construction. The
  // invariant still needs a mouth: the no-jq doctor legs below hand the ENGINE
  // an explicit `specBin: undefined` while the oracle can only see this PATH,
  // so a whitelist that grew a `vibe-spec` (or a runner that put one in the
  // shim) would make the two sides describe different machines — five red legs
  // with no visible link back to here. Same shape as the jq postcondition
  // above: it cannot fail while mkshim stays what it is, and it names the
  // invariant the moment that changes.
  // Node-side, not `command -v`: bash resolves a NON-executable regular file
  // too, which neither probe under test reports as an install.
  let shimSpecBin = false;
  try {
    const st = statSync(path.join(dir, 'vibe-spec'));
    shimSpecBin = st.isFile() && (st.mode & 0o111) !== 0;
  } catch {
    shimSpecBin = false;
  }
  assert(
    !shimSpecBin,
    'mkshim jq shim now resolves vibe-spec — the no-jq doctor legs hand the engine a pinned absence, so the oracle would describe a different machine',
  );

  cachedNoJqShimDir = dir;
  return cachedNoJqShimDir;
}

// Every `x jq` leg below needs jq to actually be on this runner's PATH.
// Without it, runOracleScript('jq') just inherits the same jq-less PATH the
// 'no-jq' leg pins, so the jq half of the matrix silently degenerates into a
// byte-identical duplicate of the no-jq half — 30 tests reporting `ok` while
// asserting nothing new. CI's own "engine suite with jq stripped from PATH"
// step runs on exactly that PATH, so this is not hypothetical. A real skip
// keeps the counts honest (review round 1, Finding 4).
function requireJqFor(mode) {
  if (mode === 'jq' && !JQ_PRESENT) {
    skip('requires jq on PATH — the jq leg would otherwise duplicate the no-jq leg and assert nothing new');
  }
}

// Runs a bash ORACLE script under a given jq mode. 'jq' inherits this
// process's real PATH unchanged (whatever the runner actually has — the
// per-test JQ_PRESENT gates below account for a runner with no jq at all);
// 'no-jq' runs it via the shim's own bash, PATH pinned to the shim dir, the
// same invocation shape adapters/run.sh's own mkshim call sites use
// (`PATH="$NOJQ" "$NOJQ/bash" ...`), so jq is unreachable no matter what the
// ambient PATH holds.
function runOracleScript(scriptPath, args, mode, extraEnv = {}, extraOpts = {}) {
  if (mode === 'no-jq') {
    const dir = noJqShimDir();
    return runCommand(path.join(dir, 'bash'), [scriptPath, ...args], {
      env: { PATH: dir, ...extraEnv },
      ...extraOpts,
    });
  }
  return runCommand('bash', [scriptPath, ...args], { env: extraEnv, ...extraOpts });
}

// The two blocking hooks shell out (guard -> detect-context.sh decide; gate ->
// git). Their no-jq leg must strip jq from the SPAWNED process too, or the
// oracle runs jq-less while the engine's own sub-process still finds jq and the
// "no-jq" comparison is only half honest. mkshim()'s tool list carries no `git`,
// so the gate's no-jq leg gets it symlinked in — that is an augmentation of the
// PATH the shim builds, never an edit to mkshim's own extracted body (jq
// exclusion, the only thing the shim exists for, is untouched and still
// postcondition-asserted above).
let gitLinkedIntoShim = false;
function noJqBash() {
  const dir = noJqShimDir();
  if (!gitLinkedIntoShim) {
    gitLinkedIntoShim = true;
    const gitPath = runCommand('bash', ['-c', 'command -v git || true']).stdout.trim();
    if (gitPath) {
      try {
        symlinkSync(gitPath, path.join(dir, 'git'));
      } catch {
        // already linked by a previous run in this process — fine
      }
    }
  }
  return { bash: path.join(dir, 'bash'), env: { PATH: dir } };
}

// A spawn* function shaped like the ones hook.mjs injects (returns
// {error, status, stdout}), routed through the same interpreter/PATH the oracle
// leg used, so both sides of a no-jq comparison really are jq-less.
function asSpawnResult(r) {
  return { error: r.error, status: r.code, stdout: r.stdout, stderr: r.stderr };
}

function modeSpawn(mode, cwd) {
  if (mode === 'no-jq') {
    const { bash, env } = noJqBash();
    return {
      spawnDecide: (args) => asSpawnResult(runCommand(bash, args, { env, cwd })),
      spawnGit: (args) => asSpawnResult(runCommand(path.join(noJqShimDir(), 'git'), args, { env, cwd })),
    };
  }
  return {
    spawnDecide: (args) => asSpawnResult(runCommand('bash', args, { cwd })),
    spawnGit: (args) => asSpawnResult(runCommand('git', args, { cwd })),
  };
}

// ---------------------------------------------------------------------------
// The 5-state cursor matrix (shared verbatim across every command below).
// ---------------------------------------------------------------------------

const FIXED_TS = '2026-01-01T00:00:00Z';
const JQ_MODES = ['jq', 'no-jq'];

const CURSOR_FIXTURES = [
  { name: 'cursor absent', absent: true },
  { name: 'idle', cursor: { flow: 'idle', phase: 'idle', feature: null, updated: FIXED_TS } },
  { name: 'feature.impl with a feature', cursor: { flow: 'feature', phase: 'impl', feature: 'widget', updated: FIXED_TS } },
  { name: 'feature.impl with a null feature', cursor: { flow: 'feature', phase: 'impl', feature: null, updated: FIXED_TS } },
  { name: 'quick.verify', cursor: { flow: 'quick', phase: 'verify', feature: null, updated: FIXED_TS } },
];

assertEqual(CURSOR_FIXTURES.length, 5, 'sanity: the matrix is defined over exactly 5 cursor states');

// ---------------------------------------------------------------------------
// Sandbox builders.
//
// state/orders/doctrine/hook share ONE combined, READ-shaped sandbox layout
// (mirrors state.test.mjs/orders.test.mjs/doctrine.test.mjs's own
// makeSandbox()-based fixtures exactly: vibeDir === sandbox.flowDir,
// skillsDir === sandbox.dir/.agents/skills) — safe to share because orders/
// doctrine/hook never write the cursor. state DOES write it, so its own
// sub-matrix below builds a fresh oracle+engine PAIR per case instead of
// reusing this one, the same isolation state.test.mjs's FIXTURES loop uses.
//
// doctor needs a different, install-shaped layout (root separate from
// vibeDir) and gets its own builder.
// ---------------------------------------------------------------------------

function makeReadSandbox(fixture) {
  const sandbox = makeSandbox({ cursor: fixture.cursor });
  if (fixture.absent) rmSync(sandbox.cursorPath, { force: true });

  const scriptsDir = path.join(sandbox.flowDir, 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  copyFileSync(ORDERS_SRC, path.join(scriptsDir, 'orders.sh'));
  copyFileSync(DOCTRINE_SRC, path.join(scriptsDir, 'doctrine.sh'));

  const skillsDir = path.join(sandbox.dir, '.agents', 'skills');
  const vibeSkillDir = path.join(skillsDir, 'vibe');
  mkdirSync(vibeSkillDir, { recursive: true });
  writeFileSync(path.join(vibeSkillDir, 'SKILL.md'), REAL_SKILL_MD);

  return {
    ...sandbox,
    ordersPath: path.join(scriptsDir, 'orders.sh'),
    doctrinePath: path.join(scriptsDir, 'doctrine.sh'),
    skillsDir,
  };
}

function makeStateOracleSandbox(fixture) {
  const sandbox = makeSandbox({ cursor: fixture.cursor });
  if (fixture.absent) rmSync(sandbox.cursorPath, { force: true });
  const scriptsDir = path.join(sandbox.flowDir, 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  const scriptPath = path.join(scriptsDir, 'set-state.sh');
  copyFileSync(SET_STATE_SRC, scriptPath);
  return { ...sandbox, scriptPath };
}

function makeStateEngineSandbox(fixture) {
  const sandbox = makeSandbox({ cursor: fixture.cursor });
  if (fixture.absent) rmSync(sandbox.cursorPath, { force: true });
  return sandbox;
}

const DOCTOR_HOOK_SCRIPTS = ['session-start-doctrine.sh', 'user-prompt-submit-inject.sh', 'pre-tool-use-guard.sh', 'stop-gate.sh'];

function makeDoctorSandbox(fixture) {
  const dir = mkTempRoot('vibe-parity-doctor-');
  mkdirSync(path.join(dir, '.spec'), { recursive: true }); // marker for doctor.sh's find_root()

  const scriptsDir = path.join(dir, 'flow', 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  const scriptPath = path.join(scriptsDir, 'doctor.sh');
  copyFileSync(DOCTOR_SRC, scriptPath);

  const skillsDir = path.join(dir, '.agents', 'skills');
  const vibeDir = path.join(skillsDir, 'vibe');
  mkdirSync(path.join(skillsDir, 'spec'), { recursive: true }); // core.spec: ok
  mkdirSync(vibeDir, { recursive: true });
  copyFileSync(REAL_MACHINE_SRC, path.join(vibeDir, 'state-machine.json'));
  writeFileSync(path.join(vibeDir, 'SKILL.md'), REAL_SKILL_MD);

  const validateDir = path.join(vibeDir, 'scripts');
  mkdirSync(validateDir, { recursive: true });
  const validatePath = path.join(validateDir, 'validate-state.sh');
  copyFileSync(VALIDATE_STATE_SRC, validatePath);
  // chmod +x — matches doctor.test.mjs's addValidateState({executable: true}).
  runCommand('chmod', ['+x', validatePath]);

  const refDir = path.join(vibeDir, 'reference');
  mkdirSync(refDir, { recursive: true });
  copyFileSync(REAL_DEPS_SRC, path.join(refDir, 'deps.json'));

  const cursorPath = path.join(vibeDir, 'state.json');
  if (!fixture.absent) {
    writeFileSync(cursorPath, `${JSON.stringify(fixture.cursor, null, 2)}\n`);
  }

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(dir, { recursive: true, force: true });
  }

  return { dir, root: dir, scriptPath, vibeDir, skillsDir, cursorPath, cleanup };
}

// Cursor bytes with `updated` blanked — same normalization state.test.mjs's
// FIXTURES matrix uses, reused here rather than re-derived.
function normalizeCursorBytes(raw) {
  return raw.replace(/"updated": "[^"]*"/, '"updated": "<TS>"');
}

// ---------------------------------------------------------------------------
// orders — 5 fixtures x {jq, no-jq}. Well-formed cursors only (this matrix's
// job is breadth), so the oracle's no-jq degrade is byte-identical to its
// own jq path (verified separately, per-fixture, below) — full stdout
// equality is asserted unconditionally on both legs.
// ---------------------------------------------------------------------------

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: orders — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sandbox = makeReadSandbox(fixture);
      try {
        const oracleResult = runOracleScript(sandbox.ordersPath, [], mode);
        const engineResult = runOrders(sandbox.flowDir, sandbox.skillsDir, []);
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(engineResult.code, 0);
        assertEqual(
          engineResult.stdout,
          oracleResult.stdout,
          `orders parity broke for ${fixture.name} x ${mode}\noracle: ${JSON.stringify(oracleResult.stdout)}\nengine: ${JSON.stringify(engineResult.stdout)}`,
        );
      } finally {
        sandbox.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// doctrine — same 5 x 2 grid.
// ---------------------------------------------------------------------------

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: doctrine — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sandbox = makeReadSandbox(fixture);
      const prevEnv = process.env.CLAUDE_PROJECT_DIR;
      delete process.env.CLAUDE_PROJECT_DIR; // never let the ambient session env redirect the cursor read
      try {
        const oracleResult = runOracleScript(sandbox.doctrinePath, [], mode);
        const engineResult = runDoctrine(sandbox.skillsDir);
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(engineResult.code, 0);
        assertEqual(
          engineResult.stdout,
          oracleResult.stdout,
          `doctrine parity broke for ${fixture.name} x ${mode}\noracle: ${JSON.stringify(oracleResult.stdout)}\nengine: ${JSON.stringify(engineResult.stdout)}`,
        );
      } finally {
        sandbox.cleanup();
        if (prevEnv !== undefined) process.env.CLAUDE_PROJECT_DIR = prevEnv;
      }
    });
  }
}

// ---------------------------------------------------------------------------
// state — 5 x 2. Writer, so oracle/engine get independent sandboxes (never
// shared with the read-only commands above). Target is a single neutral,
// always-legal state ('quick.fix', distinct from every fixture) so the same
// grid exercises carry-forward/clear precedence identically from every
// starting cursor. Byte parity on the written cursor (normalized), plus
// stdout parity gated on whether jq was ACTUALLY available for that leg
// (mode='jq' only proves the jq path when this runner truly has jq — same
// gating state.test.mjs's own assertStdoutParity uses).
// ---------------------------------------------------------------------------

const STATE_TARGET = 'quick.fix';

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: state — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const oracle = makeStateOracleSandbox(fixture);
      const engine = makeStateEngineSandbox(fixture);
      try {
        const oracleResult = runOracleScript(oracle.scriptPath, [STATE_TARGET], mode);
        const engineResult = runSet(engine.flowDir, [STATE_TARGET]);
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(engineResult.code, 0, `engine failed: ${engineResult.stderr}`);

        const oracleBytes = readFileSync(oracle.cursorPath, 'utf8');
        const engineBytes = readFileSync(engine.cursorPath, 'utf8');
        assertEqual(
          normalizeCursorBytes(engineBytes),
          normalizeCursorBytes(oracleBytes),
          `cursor bytes diverge for ${fixture.name} x ${mode}\noracle:\n${oracleBytes}\nengine:\n${engineBytes}`,
        );

        // mode === 'jq' now implies jq really is present — requireJqFor()
        // skipped the leg otherwise, instead of silently downgrading to the
        // first-line-only comparison below while still printing a full pass
        // (review round 1, Finding 4).
        if (mode === 'jq') {
          assertEqual(engineResult.stdout, oracleResult.stdout, `stdout diverges for ${fixture.name} x ${mode}`);
        } else {
          // The oracle's `next:` line is jq-only; the engine emits it
          // unconditionally — compare only the jq-independent arrow line.
          assertEqual(
            engineResult.stdout.split('\n')[0],
            oracleResult.stdout.split('\n')[0],
            `arrow line diverges for ${fixture.name} x ${mode} (no jq on this leg)`,
          );
        }
      } finally {
        oracle.cleanup();
        engine.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// doctor — 5 x 2. jqPresent is passed explicitly to the engine (it never
// shells to jq for its own logic; doctor.mjs's tool.jq check is the one
// genuine `jq --version` spawn — see doctor.mjs's header), matching what the
// oracle leg actually had on PATH for that run.
// ---------------------------------------------------------------------------

const DOCTOR_HOME = mkTempRoot('vibe-parity-doctor-home-');

// Module-scope tmpdirs have no per-test finally to clean them, so they leaked
// one directory per run (review round 1, Minor 4). Removed on process exit
// instead — after the last test that could still need them.
process.on('exit', () => {
  rmSync(DOCTOR_HOME, { recursive: true, force: true });
  if (cachedNoJqShimDir) rmSync(cachedNoJqShimDir, { recursive: true, force: true });
});

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: doctor — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sandbox = makeDoctorSandbox(fixture);
      try {
        // 'no-jq' mode: the oracle runs in the shim (no jq, and — see
        // noJqShimDir() — no vibe-spec), so the ENGINE's verdicts have to be
        // pinned rather than detected from this process's real environment.
        // Without the pins, a runner with `vibe-spec` on PATH (the state
        // install.sh --global --build-spec-bin creates) or an exported
        // $VIBE_SPEC_BIN splits the two reports on the ambient machine.
        const noJqOpts = mode === 'no-jq' ? { unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'] } : {};
        const oracleResult = runOracleScript(sandbox.scriptPath, [], mode, { HOME: DOCTOR_HOME }, noJqOpts);
        // 'jq' mode: omit the override entirely so runDoctor() does REAL jq
        // detection (spawns `jq --version`), matching production — a
        // forced `jqPresent: true` with no version text would wrongly
        // report "jq present ()" instead of the real version string.
        const engineOpts = { home: DOCTOR_HOME };
        if (mode === 'no-jq') {
          engineOpts.jqPresent = false;
          // Present only in the shim's machine, which the engine cannot read
          // (it reads process.env): pin it absent, exactly like jqPresent.
          engineOpts.specBin = undefined;
          // The no-jq shim is built from the adapters suite's mkshim(), whose
          // tool list carries no `node` — deliberately, because the adapters
          // suite reuses it as its NODE-ABSENT shim. So the ORACLE leg genuinely
          // runs without node and reports `warn tool.node`, while the engine runs
          // in-process under the real node. Tell it what the oracle saw, exactly
          // as jqPresent already does; adding node to mkshim() instead would
          // disarm the adapters suite's node-absent degrade tests.
          engineOpts.nodePresent = false;
        }
        const engineResult = runDoctor(sandbox.root, sandbox.vibeDir, sandbox.skillsDir, engineOpts);
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(engineResult.code, 0);
        assertEqual(
          engineResult.stdout,
          oracleResult.stdout,
          `doctor parity broke for ${fixture.name} x ${mode}\noracle:\n${oracleResult.stdout}\nengine:\n${engineResult.stdout}`,
        );
      } finally {
        sandbox.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// hook — added to the matrix per the task brief. hook.mjs is NOT a single
// bash-oracle port (see its own header), so there is no `hook.sh` to spawn;
// the two sub-hooks with an oracle-comparable shape are session-start-
// doctrine (a thin pass-through to runDoctrine — compared against
// doctrine.sh) and user-prompt-submit-inject (orders.sh's output plus a
// drift check and a warnings-log drain, both empty here: no
// detect-context.sh in this sandbox, so drift is skipped entirely, and no
// warnings were ever queued — reducing byte-for-byte to orders.sh's own
// output). guard/gate have no bash-oracle-comparable single-command shape
// (they wrap detect-context.sh's own decide/infer, already matrixed by
// hook.test.mjs's integration tests) and are out of scope here.
// ---------------------------------------------------------------------------

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: hook session-start-doctrine — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sandbox = makeReadSandbox(fixture);
      const prevEnv = process.env.CLAUDE_PROJECT_DIR;
      delete process.env.CLAUDE_PROJECT_DIR;
      try {
        const oracleResult = runOracleScript(sandbox.doctrinePath, [], mode);
        const hookResult = runDoctrineHook(sandbox.flowDir, sandbox.skillsDir);
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(hookResult.code, 0);
        assertEqual(
          hookResult.stdout,
          oracleResult.stdout,
          `hook session-start-doctrine parity broke for ${fixture.name} x ${mode}`,
        );
      } finally {
        sandbox.cleanup();
        if (prevEnv !== undefined) process.env.CLAUDE_PROJECT_DIR = prevEnv;
      }
    });

    test(`parity matrix: hook user-prompt-submit-inject — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sandbox = makeReadSandbox(fixture);
      try {
        const oracleResult = runOracleScript(sandbox.ordersPath, [], mode);
        const hookResult = runInjectHook(sandbox.dir, sandbox.flowDir, sandbox.skillsDir, {});
        assertEqual(oracleResult.code, 0, `oracle failed (${mode}): ${oracleResult.stderr}`);
        assertEqual(hookResult.code, 0);
        assertEqual(
          hookResult.stdout,
          oracleResult.stdout,
          `hook user-prompt-submit-inject parity broke for ${fixture.name} x ${mode} (no detect-context.sh in this sandbox, so this reduces to orders.sh parity)`,
        );
      } finally {
        sandbox.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// hook pre-tool-use-guard / hook stop-gate — THE TWO BLOCKING HOOKS, against
// the frozen bash oracles (js-core/8 final review, I3).
//
// Until now the matrix imported only runDoctrineHook/runInjectHook, so the two
// exported functions that can exit 2 — stop a tool call, stop a turn — had NO
// bash-oracle comparison anywhere in the tree. Not because the port was
// untrusted, but because js-core/7 replaced the real `.claude/hooks/*.sh` with
// Node shims IN PLACE: the oracles ceased to exist, and after this branch
// merges `main` does not hold them either. The final review had to reconstruct
// them from git history to run the differential once.
//
// oracles/bash/flow/hooks-fallback/{pre-tool-use-guard,stop-gate}.sh are those
// bash originals, restored verbatim and byte-frozen. The guard leg still spawns
// the live flow/hooks-fallback/pre-tool-use-guard.sh, which began as the same
// copy and has since been edited (see its banner); the live
// flow/hooks-fallback/stop-gate.sh was forked from its oracle in
// review-hardening/10 and runs as a third leg. This section is the differential made
// PERMANENT: every comparison below is regenerable by anyone, in the suite, on
// every run — which is the property the branch was missing, not the parity.
//
// Compared per case: exit code, stdout, stderr, AND the warnings-relay log
// bytes (a warn that reaches stderr but never the relay is invisible to the
// model next turn — a real behaviour difference the first three would miss).
// ---------------------------------------------------------------------------

function readWarnLog(sb) {
  try {
    return readFileSync(sb.warnLogPath, 'utf8');
  } catch {
    return '';
  }
}

function resetWarnLog(sb) {
  rmSync(sb.warnLogPath, { force: true });
}

// The oracle self-locates everything off $ROOT = CLAUDE_PROJECT_DIR (never a
// vibeDir argument), so the sandbox root must be handed to it explicitly —
// inheriting the ambient session's CLAUDE_PROJECT_DIR would point the oracle at
// this very repo while the engine reads the sandbox.
function oracleEnv(sb) {
  return { CLAUDE_PROJECT_DIR: sb.root };
}

// One (oracle, engine) pair -> a divergence string, or null when identical.
function compareHook(label, oracleRun, engineRun) {
  const parts = [];
  if (oracleRun.code !== engineRun.code) parts.push(`rc bash=${oracleRun.code} node=${engineRun.code}`);
  if (oracleRun.stdout !== engineRun.stdout) {
    parts.push(`stdout bash=${JSON.stringify(oracleRun.stdout)} node=${JSON.stringify(engineRun.stdout)}`);
  }
  if (oracleRun.stderr !== engineRun.stderr) {
    parts.push(`stderr bash=${JSON.stringify(oracleRun.stderr)} node=${JSON.stringify(engineRun.stderr)}`);
  }
  if (oracleRun.log !== engineRun.log) {
    parts.push(`warnings.log bash=${JSON.stringify(oracleRun.log)} node=${JSON.stringify(engineRun.log)}`);
  }
  return parts.length ? `${label}: ${parts.join(' | ')}` : null;
}

// ---------------------------------------------------------------------------
// guard — 5 fixtures x {jq, no-jq}, each looping every stdin shape below.
//
// Shapes cover both handler arms (Bash sniffer / file-tool path policy), all
// three verdict classes (allow / warn / block), the sanctioned-writer exemption,
// the absolute-path strip, and every degrade the oracle spells out (empty
// stdin, unparseable stdin, missing tool_name, missing path).
//
// WHICH BRANCH THIS MATRIX COMPARES: the guard answers from policy.mjs
// IN-PROCESS when the install carries usable policy data, and falls back to
// spawning detect-context.sh when it does not (inject-triggers/5). This
// fixture ships no content/policy.json, so the fallback is what runs — which is
// the branch the frozen bash oracle also takes, and therefore the only
// comparison that means anything here. Asserted, not assumed: a fixture that
// silently grew a policy file would turn every case below into a comparison of
// the engine against itself. hook.test.mjs owns the in-process branch, and
// pins the two branches against each other directly.
// ---------------------------------------------------------------------------

const GUARD_STDIN_SHAPES = [
  ['empty stdin', () => ''],
  ['unparseable stdin', () => 'not json at all'],
  ['empty object', () => '{}'],
  ['Bash, no command key', () => '{"tool_name":"Bash","tool_input":{}}'],
  ['Bash, harmless command', () => '{"tool_name":"Bash","tool_input":{"command":"echo hi"}}'],
  ['Bash, READ of a guarded path (no write op)', () => '{"tool_name":"Bash","tool_input":{"command":"cat .spec/lessons.md"}}'],
  ['Bash, append to lessons', () => '{"tool_name":"Bash","tool_input":{"command":"echo x >> .spec/lessons.md"}}'],
  ['Bash, sed -i a root spec', () => '{"tool_name":"Bash","tool_input":{"command":"sed -i s/a/b/ .spec/product.md"}}'],
  ['Bash, tee a root spec', () => '{"tool_name":"Bash","tool_input":{"command":"tee .spec/tech.md"}}'],
  ['Bash, redirect into the cursor', () => '{"tool_name":"Bash","tool_input":{"command":"echo x > .agents/skills/vibe/state.json"}}'],
  ['Bash, cursor write VIA set-state.sh (sanctioned)', () => '{"tool_name":"Bash","tool_input":{"command":"bash .agents/skills/vibe/scripts/set-state.sh idle > .agents/skills/vibe/state.json"}}'],
  ['Bash, rm the flow/ cursor spelling', () => '{"tool_name":"Bash","tool_input":{"command":"rm flow/state.json"}}'],
  ['Write, no path key', () => '{"tool_name":"Write","tool_input":{}}'],
  ['Write, lessons.md', () => '{"tool_name":"Write","tool_input":{"file_path":".spec/lessons.md"}}'],
  ['Write, root product.md', () => '{"tool_name":"Write","tool_input":{"file_path":".spec/product.md"}}'],
  ['Edit, the cursor itself', () => '{"tool_name":"Edit","tool_input":{"file_path":".agents/skills/vibe/state.json"}}'],
  ['Write, ordinary source file', () => '{"tool_name":"Write","tool_input":{"file_path":"src/app.ts"}}'],
  ['Write, a FEATURE spec (not a root one)', () => '{"tool_name":"Write","tool_input":{"file_path":".spec/features/demo/product.md"}}'],
  ['Write, ./-prefixed lessons', () => '{"tool_name":"Write","tool_input":{"file_path":"./.spec/lessons.md"}}'],
  ['NotebookEdit, notebook_path on a root spec', () => '{"tool_name":"NotebookEdit","tool_input":{"notebook_path":".spec/plan.md"}}'],
  ['Write, ABSOLUTE path under the root (must be stripped)', (sb) => JSON.stringify({ tool_name: 'Write', tool_input: { file_path: path.join(sb.root, '.spec', 'lessons.md') } })],
];

for (const fixture of CURSOR_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: hook pre-tool-use-guard — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sb = makeHookSandbox({ cursor: fixture.cursor });
      if (fixture.absent) rmSync(sb.cursorPath, { force: true });
      assert(
        !existsSync(path.join(sb.vibeDir, 'content', 'policy.json')),
        'this matrix compares the SPAWN branch: a policy.json in the fixture would make the guard answer ' +
          'in-process and stop exercising the bash oracle at all',
      );
      const spawns = modeSpawn(mode, sb.root);
      const divergences = [];
      try {
        for (const [shapeName, build] of GUARD_STDIN_SHAPES) {
          const stdin = build(sb);

          resetWarnLog(sb);
          const o = runOracleScript(GUARD_ORACLE, [], mode, oracleEnv(sb), { cwd: sb.root, input: stdin });
          const oracleRun = { code: o.code, stdout: o.stdout, stderr: o.stderr, log: readWarnLog(sb) };

          resetWarnLog(sb);
          const e = runGuardHook(sb.root, stdin, { spawnDecide: spawns.spawnDecide });
          const engineRun = { code: e.code, stdout: e.stdout, stderr: e.stderr, log: readWarnLog(sb) };

          const d = compareHook(shapeName, oracleRun, engineRun);
          if (d) divergences.push(d);
        }
        assertEqual(
          divergences,
          [],
          `guard diverged from its frozen bash oracle (${fixture.name} x ${mode}):\n${divergences.join('\n')}`,
        );
      } finally {
        sb.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// stop-gate — its own fixture list, because the blocking tooth lives in the two
// *.verify states and the shared CURSOR_FIXTURES carries only one of them (and
// never feature.verify, where the cursor's feature name selects the receipt
// path). Registered in FAMILY_FIXTURES so the structural matrix floor below
// checks this family against ITS table rather than the default one.
//
// Each case is additionally crossed with three receipt states (none / fresh /
// stale) inside the test, over a REAL git repo so every leg reads what git
// really reports for its own argv rather than an injected fake.
// ---------------------------------------------------------------------------

const GATE_FIXTURES = [
  ...CURSOR_FIXTURES,
  { name: 'feature.verify with a feature', cursor: { flow: 'feature', phase: 'verify', feature: 'demo', updated: FIXED_TS } },
  { name: 'feature.verify with a null feature', cursor: { flow: 'feature', phase: 'verify', feature: null, updated: FIXED_TS } },
  // inject-triggers/6 fix round 2 — the fixture that can EXECUTE the code path
  // round 1 changed. Every fixture above commits its whole tree, so the matrix
  // contained zero untracked rows and `-uall` made no observable difference in
  // it: a green that could not tell "checked and clean" from "checked nothing"
  // (this repo's Active Rule 1). See UNTRACKED_WHY below for the divergence it
  // pins.
  {
    name: 'untracked directory (engine enumerates, oracle collapses)',
    cursor: { flow: 'quick', phase: 'verify', feature: null, updated: FIXED_TS },
    untracked: true,
  },
];

const GATE_STDIN_SHAPES = [
  ['empty stdin', ''],
  ['empty object', '{}'],
  ['unparseable stdin', 'not json at all'],
  ['stop_hook_active false', '{"stop_hook_active":false}'],
  ['stop_hook_active true (boolean)', '{"stop_hook_active":true}'],
  ['stop_hook_active null', '{"stop_hook_active":null}'],
  ['unrelated keys only', '{"session_id":"abc","transcript_path":"/tmp/x"}'],
];

// 'evidence-sibling' is the discriminating case for the evidence-dir exclusion
// (js-core/8 final review, M1): receipts are FRESH relative to every ordinary
// change, and the only thing newer than the receipt under test is ANOTHER
// receipt beside it. Without the exclusion the gate calls its own receipt stale
// and a *.verify state blocks forever. Both receipts are committed in
// buildGateSandbox() so porcelain names them individually — an untracked
// evidence dir collapses to `?? .agents/skills/vibe/evidence/` and the loop only
// ever sees a directory, which is true of both sides and therefore proof of
// nothing.
const RECEIPT_STATES = ['none', 'fresh', 'stale', 'evidence-sibling'];
const STALE_TS = new Date('2000-01-01T00:00:00Z');
const FRESH_TS = new Date('2030-01-01T00:00:00Z');

// Predicate 3's line. The DIRECTION of this divergence reversed in
// inject-triggers/5: the engine no longer has a predicate 3 at all (R6 deleted
// the stuck-phase nudge — the per-turn level channel states the same thing on
// every turn), while the FROZEN oracle still fires it whenever it can resolve
// NEXT, which is to say whenever jq is present (it reads NEXT through
// detect-context.sh's jq-gated `snapshot`). So the line is now stripped from
// the ORACLE side, never the engine's, and the engine is asserted to be free of
// it BEFORE any strip happens — a strip that ran on both sides could hide a
// real difference, and one that ran unasserted could hide the deletion failing.
const PRED3_RE = /^vibe-gate: still in .*\(warn-only\)\n/m;
const PRED3_LOG_RE = /^gate: still in .*\(warn-only\)\n/m;

// ---------------------------------------------------------------------------
// PLATFORM DIALECT PROBE — does the local `sed` implement GNU BRE alternation?
//
// The oracle's no-jq leg reads the re-entry token with
// `s/..."stop_hook_active"...\(true\|false\).*/\1/p`. `\|` is a GNU extension:
// BSD sed (stock macOS) reads it as a LITERAL `|`, the expression matches
// nothing, and the oracle runs the gate on an invocation it was explicitly told
// had already fired. See the BSD-sed KNOWN DIVERGENCE pin below for the full
// direction and reasoning.
//
// Detected by CAPABILITY, never by `uname`: the property that matters is the sed
// DIALECT, not the OS — a GNU sed on macOS (Homebrew) and a BSD sed on Linux
// must each land on the correct branch. The probe resolves `sed` through this
// process's PATH, which is the same binary the no-jq leg gets: mkshim() builds
// its shim dir by symlinking `command -v sed`.
// ---------------------------------------------------------------------------
const SED_HAS_BRE_ALTERNATION = (() => {
  const probe = runCommand('bash', ['-c', "printf 'zbz' | sed -n 's/.*\\(a\\|b\\).*/\\1/p'"]);
  return probe.code === 0 && probe.stdout.trim() === 'b';
})();

// The one gate stdin shape whose re-entry token the oracle's sed leg can only
// read on a GNU sed: a bare `true`. (`false`/`null`/absent all resolve to "not a
// re-entry" on BOTH dialects, so they stay in the byte-for-byte comparison.)
const REENTRY_TRUE_SHAPE = 'stop_hook_active true (boolean)';

// ---------------------------------------------------------------------------
// KNOWN DIVERGENCE (UNTRACKED DIRECTORY) — inject-triggers/6 fix round 2.
// Direction, stated once: THE ENGINE IS RIGHT. THE FROZEN ORACLE IS WRONG.
//
// The oracle runs `git status --porcelain` with no `-uall`, so a wholly
// untracked directory arrives as ONE row — the directory. Its staleness test is
// then `[[ "$ROOT/vendor/" -nt "$receipt" ]]`, a stat of the DIRECTORY, and a
// directory's mtime does not move when a file inside it is edited in place. So
// the oracle answers "nothing newer than the receipt" for a tree that changed,
// and a `*.verify` Stop passes on a stale receipt. The engine enumerates the
// files and blocks.
//
// The engine must NEVER be "fixed" to match. This is the only blocking tooth in
// the harness; matching the oracle here would mean shipping a known way to
// bypass it by keeping work in an un-ignored untracked directory.
//
// The oracle stays BYTE-FROZEN — its evidentiary value is that it is unedited,
// so what this records is that the historical bash hook genuinely had this hole
// and the port closed it. The live no-node fallback (GATE_LIVE) keeps the same
// collapsed read — it has no `-uall` — so the pin runs on that leg too: a
// node-less target still has this hole, and the pin says so.
//
// Not a skip. In the receipt states where the two disagree the ENGINE's
// behaviour is asserted in full (blocks, names the FILE not the directory), and
// the ORACLE's is asserted too (passes) — so if the oracle ever starts catching
// this, the pin fails and must be re-derived rather than rotting into a silent
// carve-out. The post-loop control additionally fails if the divergence never
// occurred at all.
const UNTRACKED_FILE_TS = new Date('2035-01-01T00:00:00Z'); // newer than FRESH_TS and SIBLING_TS
const UNTRACKED_DIR_TS = new Date('1990-01-01T00:00:00Z'); // older than STALE_TS
const UNTRACKED_FILE_REL = 'vendor/lib.sh';
// The receipt states in which the untracked FILE is the only thing newer than
// the receipt under test, so the collapsed-directory oracle misses it. In
// 'stale' (receipt at 2000) the tracked `pkg/src/deep.sh` (2025) is newer too
// and sorts FIRST, so both sides block on the identical path and the ordinary
// byte comparison runs; in 'none' both block on the missing receipt.
const ORACLE_BLIND_RECEIPTS = new Set(['fresh', 'evidence-sibling']);
const UNTRACKED_WHY =
  'ENGINE RIGHT / ORACLE WRONG: the oracle collapses a wholly-untracked directory to one row and stats the ' +
  'DIRECTORY, whose mtime does not move when a file inside it is edited in place — so it passes a stale receipt';

const BSD_SED_WHY =
  "ENGINE RIGHT / ORACLE WRONG ON THIS PLATFORM: this sed has no GNU BRE alternation, so the oracle's no-jq " +
  're-entry read (\\(true\\|false\\)) matches nothing and it runs the gate on a Stop it was told had already fired';

function buildGateSandbox(fixture) {
  const sb = makeHookSandbox({ cursor: fixture.cursor, gitInit: true });
  if (fixture.absent) rmSync(sb.cursorPath, { force: true });

  mkdirSync(path.join(sb.dir, 'pkg', 'src'), { recursive: true });
  writeFileSync(path.join(sb.dir, 'pkg', 'src', 'deep.sh'), 'v1\n');
  mkdirSync(path.join(sb.dir, 'tests'), { recursive: true });
  writeFileSync(path.join(sb.dir, 'tests', 'keep.sh'), 'v1\n');
  mkdirSync(path.join(sb.vibeDir, 'evidence'), { recursive: true });
  for (const name of RECEIPT_NAMES) {
    writeFileSync(path.join(sb.vibeDir, 'evidence', name), 'commands + output\n');
  }
  // Commit everything, so porcelain reports PER-FILE paths afterwards. An
  // uncommitted tree collapses to `?? .agents/` and the staleness loop would
  // only ever compare directory mtimes — true of both sides, and therefore
  // proof of nothing.
  runCommand('git', ['-C', sb.dir, 'add', '-A']);
  runCommand('git', ['-C', sb.dir, '-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'init']);
  // One tracked modification: ` M pkg/src/deep.sh`, the path the staleness loop
  // must actually stat. mtime 2025 sits between STALE_TS and FRESH_TS, so the
  // receipt state alone decides whether it reads as stale.
  writeFileSync(path.join(sb.dir, 'pkg', 'src', 'deep.sh'), 'v2\n');
  utimesSync(path.join(sb.dir, 'pkg', 'src', 'deep.sh'), STALE_TS, new Date('2025-01-01T00:00:00Z'));

  // The untracked-directory fixture: one wholly-untracked directory holding one
  // file EDITED IN PLACE long after the directory itself was last written.
  // git reports it as `?? vendor/` (oracle, no -uall) or as the file itself
  // (engine, -uall) — and the two stats disagree:
  //   directory mtime 1990  ->  older than every receipt state  ->  oracle: pass
  //   file      mtime 2035  ->  newer than every receipt state  ->  engine: block
  // Editing a file in place does not move its directory's mtime, which is
  // exactly why a collapsed row cannot answer the staleness question. The
  // directory is stamped LAST, after the file, or writing the file would move
  // it back to now.
  if (fixture.untracked) {
    const vendor = path.join(sb.dir, 'vendor');
    mkdirSync(vendor, { recursive: true });
    const lib = path.join(vendor, 'lib.sh');
    writeFileSync(lib, 'edited in place, long after the directory was created\n');
    utimesSync(lib, UNTRACKED_FILE_TS, UNTRACKED_FILE_TS);
    utimesSync(vendor, UNTRACKED_DIR_TS, UNTRACKED_DIR_TS);
  }
  return sb;
}

const RECEIPT_NAMES = ['feature-demo.md', 'quick.md'];
// Strictly newer than FRESH_TS — the sibling receipt must beat the one under
// test, or the exclusion has nothing to exclude.
const SIBLING_TS = new Date('2031-01-01T00:00:00Z');

function applyReceiptState(sb, state) {
  const evidence = path.join(sb.vibeDir, 'evidence');
  if (state === 'none') {
    rmSync(evidence, { recursive: true, force: true });
    return;
  }
  mkdirSync(evidence, { recursive: true });
  for (const name of RECEIPT_NAMES) {
    const p = path.join(evidence, name);
    writeFileSync(p, 'commands + output\n');
    const ts = state === 'stale' ? STALE_TS : FRESH_TS;
    utimesSync(p, ts, ts);
  }
  if (state === 'evidence-sibling') {
    // quick.md is rewritten (so porcelain names it) and stamped NEWER than
    // feature-demo.md. For the feature.verify fixtures the receipt under test is
    // feature-demo.md, so the only thing newer than it lives inside evidence/.
    const sibling = path.join(evidence, 'quick.md');
    writeFileSync(sibling, 'a LATER receipt, written after feature-demo.md\n');
    utimesSync(sibling, SIBLING_TS, SIBLING_TS);
  }
}

// Two bash legs per case (review-hardening/10): the FROZEN oracle under
// oracles/, and the LIVE no-node fallback that ships. Both are compared with the
// engine under the same carve-outs, each with its own anti-inertness flags: the
// live file keeps predicate 3, the no-jq sed read and the collapsed untracked
// directory (it has no `-uall`), so every pin below applies to it unchanged.
// What the live leg adds is that it can NOT drift from the engine on any
// existing fixture while it is being fixed for the new cases.
const GATE_BASH_LEGS = [
  ['frozen oracle', GATE_ORACLE],
  ['live fallback', GATE_LIVE],
];

for (const fixture of GATE_FIXTURES) {
  for (const mode of JQ_MODES) {
    test(`parity matrix: hook stop-gate — ${fixture.name} x ${mode}`, () => {
      requireJqFor(mode);
      const sb = buildGateSandbox(fixture);
      const spawns = modeSpawn(mode, sb.root);
      const divergences = [];
      const flags = new Map(
        GATE_BASH_LEGS.map(([leg]) => [leg, { pred3: false, bsdSed: false, untracked: false }]),
      );
      try {
        for (const receiptState of RECEIPT_STATES) {
          applyReceiptState(sb, receiptState);
          for (const [shapeName, stdin] of GATE_STDIN_SHAPES) {
            resetWarnLog(sb);
            const e = runGateHook(sb.root, sb.vibeDir, stdin, { spawnGit: spawns.spawnGit });
            const engineRun = { code: e.code, stdout: e.stdout, stderr: e.stderr, log: readWarnLog(sb) };

            for (const [leg, script] of GATE_BASH_LEGS) {
              const label = `${leg}: ${shapeName} / receipt=${receiptState}`;
              const legFlags = flags.get(leg);

              resetWarnLog(sb);
              const o = runOracleScript(script, [], mode, oracleEnv(sb), { cwd: sb.root, input: stdin });
              const oracleRun = { code: o.code, stdout: o.stdout, stderr: o.stderr, log: readWarnLog(sb) };

              // KNOWN DIVERGENCE (PLATFORM), full statement in the pin below this
              // loop. On a sed without GNU BRE alternation the bash leg's no-jq
              // read cannot see a bare `true` re-entry token, so it runs the
              // gate. NOT a blanket skip: the case still runs and the ENGINE's
              // behaviour is still asserted, against the fail-safe contract
              // (return early, rc 0, no output, nothing queued to the relay)
              // instead of against a leg this platform cannot execute.
              // Only the frozen oracle keeps the GNU-only read; the live fallback was
              // fixed (portable BRE) and must byte-compare like every other case.
              if (leg === 'frozen oracle' && mode === 'no-jq' && !SED_HAS_BRE_ALTERNATION && shapeName === REENTRY_TRUE_SHAPE) {
                assertEqual(engineRun.code, 0, `${label}: ${BSD_SED_WHY}. The engine must return early — a Stop gate that blocks its own re-invocation is a block loop`);
                assertEqual(engineRun.stdout, '', `${label}: ${BSD_SED_WHY}. A re-entrant Stop must emit nothing on stdout`);
                assertEqual(engineRun.stderr, '', `${label}: ${BSD_SED_WHY}. A re-entrant Stop must emit nothing on stderr`);
                assertEqual(engineRun.log, '', `${label}: ${BSD_SED_WHY}. A re-entrant Stop must queue nothing to the warnings relay`);
                if (compareHook(label, oracleRun, engineRun) !== null) legFlags.bsdSed = true;
                continue;
              }

              assert(
                !PRED3_RE.test(engineRun.stderr) && !PRED3_LOG_RE.test(engineRun.log),
                `${label}: the engine emitted the stuck-phase nudge — R6 deleted predicate 3, so this strip would ` +
                  'be papering over a resurrected surface instead of a declared divergence',
              );
              if (PRED3_RE.test(oracleRun.stderr) || PRED3_LOG_RE.test(oracleRun.log)) {
                legFlags.pred3 = true;
                oracleRun.stderr = oracleRun.stderr.replace(PRED3_RE, '');
                oracleRun.log = oracleRun.log.replace(PRED3_LOG_RE, '');
              }

              // KNOWN DIVERGENCE (UNTRACKED DIRECTORY), full statement above.
              // Deliberately placed AFTER the predicate-3 handling: the bash leg
              // PASSES these cases, so it reaches predicate 3 and emits the
              // nudge R6 deleted — and that emission is what keeps the pred3
              // anti-inertness control below honest for this fixture. Only
              // where the untracked file is the ONLY thing newer than the
              // receipt, and only on a stdin shape that actually runs the gate.
              if (fixture.untracked && ORACLE_BLIND_RECEIPTS.has(receiptState) && shapeName !== REENTRY_TRUE_SHAPE) {
                assertEqual(engineRun.code, 2, `${label}: ${UNTRACKED_WHY}. The engine must BLOCK — this is the only blocking tooth there is`);
                assert(
                  engineRun.stderr.includes(UNTRACKED_FILE_REL),
                  `${label}: ${UNTRACKED_WHY}. The engine must name the FILE (${UNTRACKED_FILE_REL}), not the directory; got:\n${engineRun.stderr}`,
                );
                assertEqual(
                  oracleRun.code,
                  0,
                  `${label}: the bash leg is expected to MISS this (no -uall). If it now blocks, this platform's git ` +
                    'or the script changed — re-derive the pin rather than leaving a carve-out that suppresses a real comparison',
                );
                if (compareHook(label, oracleRun, engineRun) !== null) legFlags.untracked = true;
                continue;
              }

              const d = compareHook(label, oracleRun, engineRun);
              if (d) divergences.push(d);
            }
          }
        }
        assertEqual(
          divergences,
          [],
          `stop-gate diverged from a bash leg (${fixture.name} x ${mode}):\n${divergences.join('\n')}`,
        );
        for (const [leg] of GATE_BASH_LEGS) {
          const legFlags = flags.get(leg);
          // Anti-inertness control for the untracked-directory carve-out: it
          // must have STOOD IN for a real divergence at least once, in both jq
          // modes and on both legs. If the two sides agreed everywhere, the
          // carve-out is suppressing nothing and must be deleted so the byte
          // comparison runs — the same bar the BSD-sed pin carries.
          if (fixture.untracked) {
            assert(
              legFlags.untracked,
              `${leg}: untracked-directory carve-out is INERT for ${fixture.name} x ${mode}: the bash leg agreed ` +
                'with the engine on every receipt state, so it no longer stands in for a divergence — delete the ' +
                'carve-out and let the byte comparison run',
            );
          }
          // The predicate-3 strip must have been EXERCISED wherever it is
          // applicable: with jq the bash leg fires predicate 3 for every
          // non-idle state that has legal next states.
          if (mode === 'jq' && fixture.cursor && fixture.cursor.flow !== 'idle') {
            assert(
              legFlags.pred3,
              `${leg}: jq: the bash leg never emitted predicate 3 for a non-idle state — nothing was stripped, so ` +
                'this matrix is no longer evidence that R6 removed anything',
            );
          }
          // Same anti-inertness bar for the platform carve-out.
          if (leg === 'frozen oracle' && mode === 'no-jq' && fixture.cursor && fixture.cursor.flow !== 'idle' && !SED_HAS_BRE_ALTERNATION) {
            assert(
              legFlags.bsdSed,
              `${leg}: BSD-sed carve-out is INERT for ${fixture.name}: the bash leg agreed with the engine on every ` +
                `'${REENTRY_TRUE_SHAPE}' case, so it is no longer standing in for a divergence — delete the ` +
                'carve-out and let the byte comparison run',
            );
          }
        }
      } finally {
        sb.cleanup();
      }
    });
  }
}

// ---------------------------------------------------------------------------
// review-hardening/10 — THREE-WAY rows: engine, live fallback, frozen oracle.
//
// The engine (review-hardening/9) and the live no-node fallback both read
// `git status --porcelain -z ... -- .` and strip the project's
// `rev-parse --show-prefix`. The frozen oracle reads plain porcelain at the
// toplevel, so it stats a C-quoted name or a `sub/`-prefixed path, misses, and
// passes a stale receipt. That is pinned below as a KNOWN DIVERGENCE (engine and
// live RIGHT, oracle WRONG): the oracle stays byte-frozen, and if it ever starts
// blocking these rows the pin fails and must be re-derived.
//
// Each row runs all three legs in both jq modes. The plain-name control is
// where all three agree, so a pin can never stand in for "the fixture is
// inert".
// ---------------------------------------------------------------------------

const RH10_WHY =
  'ENGINE + LIVE RIGHT / ORACLE WRONG (review-hardening/10): the frozen oracle reads plain toplevel porcelain, ' +
  'so a C-quoted name or a path below a nested project root never matches a file and a stale receipt passes';

// A committed quick.verify install at the git toplevel, receipt stamped 2020.
function makeThreeWayFlatFixture() {
  const sb = makeHookSandbox({ cursor: { flow: 'quick', phase: 'verify', feature: null, updated: FIXED_TS }, gitInit: true });
  mkdirSync(path.join(sb.vibeDir, 'evidence'), { recursive: true });
  const receipt = path.join(sb.vibeDir, 'evidence', 'quick.md');
  writeFileSync(receipt, 'commands + output\n');
  writeFileSync(path.join(sb.dir, 'src.txt'), 'v1\n');
  for (const gitArgs of [['-C', sb.dir, 'add', '-A'], ['-C', sb.dir, 'commit', '-qm', 'init']]) {
    const r = runCommand('git', gitArgs, { cwd: sb.dir });
    assert(r.code === 0, `three-way fixture: \`git ${gitArgs.join(' ')}\` exited ${r.code}: ${r.stderr}`);
  }
  const past = new Date('2020-01-01T00:00:00Z');
  utimesSync(receipt, past, past);
  return sb;
}

// Run all three legs once. `prepare` runs before each leg, so a leg that writes
// the warnings relay (predicate 3) cannot change what the next leg sees.
function threeWay(sb, mode, prepare = () => {}) {
  const spawns = modeSpawn(mode, sb.root);
  const run = (script) => {
    prepare();
    const r = runOracleScript(script, [], mode, oracleEnv(sb), { cwd: sb.root, input: '{}' });
    return { code: r.code, stderr: r.stderr };
  };
  prepare();
  const e = runGateHook(sb.root, sb.vibeDir, '{}', { spawnGit: spawns.spawnGit });
  return { engine: { code: e.code, stderr: e.stderr }, live: run(GATE_LIVE), oracle: run(GATE_ORACLE) };
}

function assertDivergentRow(label, legs, name) {
  assertEqual(legs.engine.code, 2, `${label}: the engine must block`);
  assert(legs.engine.stderr.includes(`changed after it was written: ${name}`), `${label}: engine names ${name}; got:\n${legs.engine.stderr}`);
  assertEqual(legs.live.code, 2, `${label}: the live fallback must block like the engine; got:\n${legs.live.stderr}`);
  assert(legs.live.stderr.includes(`changed after it was written: ${name}`), `${label}: live names ${name}; got:\n${legs.live.stderr}`);
  assertEqual(
    legs.oracle.code,
    0,
    `${label}: ${RH10_WHY}. If the frozen oracle now blocks, its git or its bytes changed — re-derive this pin`,
  );
}

// A nested project the outer repo does not track at all (a new monorepo
// package): `git status --porcelain -z -- .` in `<outer>/sub` prints the one
// record `?? sub/`, and stripping the `sub/` prefix leaves an empty path. Every
// file and directory under `sub/` is backdated to 2019 (`sub/` itself last, as
// a child's utime does not move it) and the receipt is stamped 2020, so a row
// starts from a tree no leg may call stale. `extra(sb)` adds files first.
const RH10_TREE_TS = new Date('2019-01-01T00:00:00Z');
function backdateTree(dir, ts) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) backdateTree(p, ts);
    else utimesSync(p, ts, ts);
  }
  utimesSync(dir, ts, ts);
}
function makeUntrackedNestedFixture(extra = () => {}) {
  const sb = makeNestedSandbox({ trackProject: false });
  extra(sb);
  backdateTree(sb.dir, RH10_TREE_TS);
  const past = new Date('2020-01-01T00:00:00Z');
  utimesSync(sb.receipt, past, past);
  return sb;
}
function assertOneDirectoryRecord(sb) {
  const rows = runCommand('git', ['status', '--porcelain', '-z', '--', '.'], { cwd: sb.dir }).stdout;
  assertEqual(rows, '?? sub/\0', 'floor: git reports the untracked project as one directory record');
}

let rh10RowsRun = 0;

for (const mode of JQ_MODES) {
  test(`review-hardening/10: three-way — quoted name café.txt x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    try {
      writeFileSync(path.join(sb.dir, 'café.txt'), 'new\n');
      const plain = runCommand('git', ['-C', sb.dir, 'status', '--porcelain'], { cwd: sb.dir }).stdout;
      assert(plain.includes('"caf'), `floor: plain porcelain must C-quote the name; got ${JSON.stringify(plain)}`);
      assertDivergentRow('café.txt', threeWay(sb, mode, () => resetWarnLog(sb)), 'café.txt');
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/10: three-way — staged rename to "moved file.txt" x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    try {
      const mv = runCommand('git', ['-C', sb.dir, 'mv', 'src.txt', 'moved file.txt'], { cwd: sb.dir });
      assert(mv.code === 0, `git mv exited ${mv.code}: ${mv.stderr}`);
      const plain = runCommand('git', ['-C', sb.dir, 'status', '--porcelain'], { cwd: sb.dir }).stdout;
      assert(plain.includes('R  src.txt -> "moved file.txt"'), `floor: a quoted rename row; got ${JSON.stringify(plain)}`);
      assertDivergentRow('rename', threeWay(sb, mode, () => resetWarnLog(sb)), 'moved file.txt');
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/10: three-way — nested project, stale sub/src.txt beside fresh runtime files x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeNestedSandbox();
    try {
      sb.withCeiling(() => {
        writeFileSync(path.join(sb.dir, 'src.txt'), 'v2\n');
        const freshRuntime = () => {
          writeFileSync(path.join(sb.dir, '.vibe', 'run', 'last-inject'), 'quick.verify\n');
          writeFileSync(sb.warnLogPath, 'gate: something\n');
        };
        assertDivergentRow('nested', threeWay(sb, mode, freshRuntime), 'src.txt');
      });
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/10: three-way — nested project, ONLY its own runtime files fresh: engine and live pass x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeNestedSandbox();
    try {
      sb.withCeiling(() => {
        const freshRuntime = () => {
          writeFileSync(path.join(sb.dir, '.vibe', 'run', 'last-inject'), 'quick.verify\n');
          writeFileSync(sb.warnLogPath, 'gate: something\n');
        };
        freshRuntime();
        const rows = runCommand('git', ['status', '--porcelain', '-z', '--', '.'], { cwd: sb.dir }).stdout;
        for (const row of [' M sub/.vibe/run/last-inject', '?? sub/.agents/skills/vibe/warnings.log']) {
          assert(rows.includes(`${row}\0`), `floor: git reports ${JSON.stringify(row)} per file; got ${JSON.stringify(rows)}`);
        }
        const legs = threeWay(sb, mode, freshRuntime);
        assertEqual(legs.engine.code, 0, `the engine excludes its own runtime files; got:\n${legs.engine.stderr}`);
        assertEqual(legs.live.code, 0, `the live fallback excludes its own runtime files; got:\n${legs.live.stderr}`);
        assertEqual(legs.oracle.code, 0, 'the frozen oracle passes too (it never sees a project-relative path)');
      });
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/10: three-way control — a plain name blocks on all three legs x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    try {
      writeFileSync(path.join(sb.dir, 'file.txt'), 'new\n');
      const legs = threeWay(sb, mode, () => resetWarnLog(sb));
      for (const leg of ['engine', 'live', 'oracle']) {
        assertEqual(legs[leg].code, 2, `control: ${leg} blocks a plain name; got:\n${legs[leg].stderr}`);
        assert(legs[leg].stderr.includes('changed after it was written: file.txt'), `control: ${leg} names file.txt`);
      }
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  // review-hardening/10 fix round — the empty path left by the prefix strip.
  // The fallback must compare `sub/` itself and name it `.`, not skip it.
  test(`review-hardening/10: three-way — untracked nested project, a new file in it: engine and live block x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeUntrackedNestedFixture();
    try {
      sb.withCeiling(() => {
        writeFileSync(path.join(sb.dir, 'newroot.txt'), 'new\n'); // moves the mtime of sub/ past the receipt
        assertOneDirectoryRecord(sb);
        const legs = threeWay(sb, mode, () => resetWarnLog(sb));
        assertEqual(legs.engine.code, 2, `the engine (-uall) blocks; got:\n${legs.engine.stderr}`);
        assert(legs.engine.stderr.includes('changed after it was written: newroot.txt'), `engine names newroot.txt; got:\n${legs.engine.stderr}`);
        assertEqual(legs.live.code, 2, `the live fallback compares the project directory and blocks; got:\n${legs.live.stderr}`);
        assert(legs.live.stderr.includes('changed after it was written: .\n'), `live names the project directory "."; got:\n${legs.live.stderr}`);
        assertEqual(legs.oracle.code, 0, `${RH10_WHY}. If the frozen oracle now blocks, its git or its bytes changed — re-derive this pin`);
      });
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/10: three-way control — untracked nested project, nothing newer: all three pass x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeUntrackedNestedFixture();
    try {
      sb.withCeiling(() => {
        assertOneDirectoryRecord(sb);
        const legs = threeWay(sb, mode, () => resetWarnLog(sb));
        for (const leg of ['engine', 'live', 'oracle']) {
          assertEqual(legs[leg].code, 0, `control: ${leg} passes an unchanged untracked project; got:\n${legs[leg].stderr}`);
        }
      });
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  // KNOWN DIVERGENCE (UNTRACKED DIRECTORY) on the untracked project itself: an
  // in-place edit deep inside it does not move the mtime of `sub/`, and the
  // fallback has no `-uall`, so it passes. Pinned, not fixed (tech.md R2/R3).
  test(`review-hardening/10: three-way — untracked nested project, deep in-place edit: engine blocks, live pinned x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeUntrackedNestedFixture((s) => {
      mkdirSync(path.join(s.dir, 'src', 'deep'), { recursive: true });
      writeFileSync(path.join(s.dir, 'src', 'deep', 'x.txt'), 'v1\n');
    });
    try {
      sb.withCeiling(() => {
        writeFileSync(path.join(sb.dir, 'src', 'deep', 'x.txt'), 'v2\n');
        assertOneDirectoryRecord(sb);
        const legs = threeWay(sb, mode, () => resetWarnLog(sb));
        assertEqual(legs.engine.code, 2, `the engine (-uall) blocks; got:\n${legs.engine.stderr}`);
        assert(legs.engine.stderr.includes('changed after it was written: src/deep/x.txt'), `engine names src/deep/x.txt; got:\n${legs.engine.stderr}`);
        assertEqual(legs.live.code, 0, `${UNTRACKED_WHY}. If the live fallback now blocks, it enumerates files — re-derive this pin`);
        assertEqual(legs.oracle.code, 0, `${UNTRACKED_WHY}. If the frozen oracle now blocks, re-derive this pin`);
      });
      rh10RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });
}

test('review-hardening/10: floor — every three-way row and control ran all three legs', () => {
  // Registered after the rows, so it runs after them. Each row counts once per
  // jq mode that actually executed (a mode skipped for a missing jq counts 0).
  const modesRun = JQ_PRESENT ? 2 : 1;
  assert(rh10RowsRun >= 8 * modesRun, `only ${rh10RowsRun} three-way row(s) ran, floor ${8 * modesRun}`);
});

// ---------------------------------------------------------------------------
// review-hardening/9 — KNOWN DIVERGENCE (STAT ERROR): the engine fails CLOSED on
// a changed path it cannot stat (any code but a plain not-found, and a
// not-found whose name decoded to U+FFFD). The live no-node fallback and the
// frozen oracle probe with `-e` and skip such a path, so they pass. Pinned, not
// fixed: bash `-e` cannot tell ELOOP or EACCES from ENOENT without a stat(1)
// whose flags differ between BSD and GNU. If a bash leg ever starts blocking a
// row below, its probe changed — re-derive the pin.
// ---------------------------------------------------------------------------

const STAT_ERROR_WHY =
  'ENGINE FAIL-CLOSED / BASH FAIL-OPEN (review-hardening/9): the engine blocks on a changed path it cannot stat, ' +
  'while both bash gates probe it with -e (or see only its collapsed parent directory) and pass';
const RH9_TREE_TS = new Date('2019-01-01T00:00:00Z');

function assertStatErrorRow(label, legs, name, code) {
  assertEqual(legs.engine.code, 2, `${label}: the engine must block; got:\n${legs.engine.stderr}`);
  assert(
    legs.engine.stderr.includes(`could not stat: ${name} (${code})`),
    `${label}: engine names ${name} (${code}); got:\n${legs.engine.stderr}`,
  );
  assertEqual(legs.live.code, 0, `${label}: ${STAT_ERROR_WHY}. If the live fallback now blocks, re-derive this pin; got:\n${legs.live.stderr}`);
  assertEqual(legs.oracle.code, 0, `${label}: ${STAT_ERROR_WHY}. If the frozen oracle now blocks, re-derive this pin; got:\n${legs.oracle.stderr}`);
}

let rh9RowsRun = 0;

for (const mode of JQ_MODES) {
  test(`review-hardening/9: three-way — untracked symlink loop: engine blocks (ELOOP), live and oracle pinned x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    try {
      symlinkSync('loop', path.join(sb.dir, 'loop'));
      const rows = runCommand('git', ['status', '--porcelain', '-z', '-uall', '--', '.'], { cwd: sb.dir }).stdout;
      assertEqual(rows, '?? loop\0', 'floor: git reports the loop as one untracked record');
      assertStatErrorRow('loop', threeWay(sb, mode, () => resetWarnLog(sb)), 'loop', 'ELOOP');
      rh9RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/9: three-way — untracked file in a non-searchable dir: engine blocks (EACCES), live and oracle pinned x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    const locked = path.join(sb.dir, 'locked');
    try {
      mkdirSync(locked);
      writeFileSync(path.join(locked, 'f.txt'), 'new\n');
      utimesSync(path.join(locked, 'f.txt'), RH9_TREE_TS, RH9_TREE_TS);
      utimesSync(locked, RH9_TREE_TS, RH9_TREE_TS);
      chmodSync(locked, 0o644); // readable, not searchable: readdir works, stat of an entry fails
      let statable = true;
      try {
        statSync(path.join(locked, 'f.txt'));
      } catch {
        statable = false;
      }
      if (statable) skip('stat inside a mode-644 directory succeeds here (running as root?)');
      const rows = runCommand('git', ['status', '--porcelain', '-z', '-uall', '--', '.'], { cwd: sb.dir }).stdout;
      assertEqual(rows, '?? locked/f.txt\0', 'floor: git -uall reports the file inside the non-searchable directory');
      assertStatErrorRow('locked', threeWay(sb, mode, () => resetWarnLog(sb)), 'locked/f.txt', 'EACCES');
      rh9RowsRun += 1;
    } finally {
      try {
        chmodSync(locked, 0o755);
      } catch {
        // mkdirSync never ran; nothing to restore
      }
      sb.cleanup();
    }
  });

  test(`review-hardening/9: three-way — untracked name that is not UTF-8: engine blocks (U+FFFD), live and oracle pinned x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeThreeWayFlatFixture();
    try {
      // a<0xff>b.txt. APFS refuses names that are not UTF-8 (EILSEQ), so this
      // row runs on Linux CI and skips on macOS.
      const raw = Buffer.concat([Buffer.from(path.join(sb.dir, 'a')), Buffer.from([0xff]), Buffer.from('b.txt')]);
      try {
        writeFileSync(raw, 'old\n');
      } catch (err) {
        skip(`this filesystem refuses a name that is not UTF-8 (${err && err.code})`);
      }
      // Older than the receipt: the bash legs judge the raw bytes (or miss the
      // C-quoted name) and pass; only the engine's decoded name is unjudgeable.
      utimesSync(raw, RH9_TREE_TS, RH9_TREE_TS);
      assertStatErrorRow('non-UTF-8', threeWay(sb, mode, () => resetWarnLog(sb)), 'a�b.txt', 'ENOENT');
      rh9RowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });
}

test('review-hardening/9: floor — the stat-error pins ran all three legs', () => {
  // The ELOOP row runs everywhere; EACCES and non-UTF-8 may skip (root,
  // APFS). Each counts once per jq mode that actually executed.
  const modesRun = JQ_PRESENT ? 2 : 1;
  assert(rh9RowsRun >= modesRun, `only ${rh9RowsRun} stat-error row(s) ran, floor ${modesRun}`);
});

// ---------------------------------------------------------------------------
// review-hardening/9 — the rename origin, on real git. A `-z` rename record is
// `R  new\0origin\0`, and both `-z` readers (the engine and the live fallback)
// must consume the origin field whatever the record is, a deletion-flagged `RD`
// included. Each row is shaped so a reader that skips that step goes wrong:
//   - not judged: the origin `xx-src.txt`, misread as a record, names the
//     committed `src.txt` (its text after the three xy-and-space columns),
//     which is newer than the receipt. The rename only touched `b-new.txt`
//     (backdated, or deleted for `RD`), so every leg must pass.
//   - read on: the origin `aR-old.txt` has an `R` in its xy columns. Misread as
//     a record, it would swallow the stale ` M z.txt` record after it as ITS
//     origin; every leg must still block on `z.txt`.
// The frozen oracle reads plain porcelain (`R  origin -> new`) and agrees on
// each row; it is run as the third leg, not pinned.
// ---------------------------------------------------------------------------

function makeRenameFixture() {
  const sb = makeThreeWayFlatFixture();
  writeFileSync(path.join(sb.dir, 'xx-src.txt'), 'renamed, not judged\n');
  writeFileSync(path.join(sb.dir, 'aR-old.txt'), 'renamed, read on\n');
  writeFileSync(path.join(sb.dir, 'z.txt'), 'v1\n');
  for (const gitArgs of [['-C', sb.dir, 'add', '-A'], ['-C', sb.dir, 'commit', '-qm', 'rename fixture']]) {
    const r = runCommand('git', gitArgs, { cwd: sb.dir });
    assert(r.code === 0, `rename fixture: \`git ${gitArgs.join(' ')}\` exited ${r.code}: ${r.stderr}`);
  }
  return sb;
}

function gitMvBackdated(sb, from, to) {
  const mv = runCommand('git', ['-C', sb.dir, 'mv', from, to], { cwd: sb.dir });
  assert(mv.code === 0, `git mv ${from} ${to} exited ${mv.code}: ${mv.stderr}`);
  utimesSync(path.join(sb.dir, to), RH9_TREE_TS, RH9_TREE_TS);
}

function porcelainZ(sb) {
  return runCommand('git', ['-C', sb.dir, 'status', '--porcelain', '-z', '-uall', '--', '.'], { cwd: sb.dir }).stdout;
}

let rh9RenameRowsRun = 0;

for (const mode of JQ_MODES) {
  test(`review-hardening/9: three-way — a rename origin is not judged as a changed path x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeRenameFixture();
    try {
      gitMvBackdated(sb, 'xx-src.txt', 'b-new.txt');
      assertEqual(porcelainZ(sb), 'R  b-new.txt\0xx-src.txt\0', 'floor: the rename is the only record');
      const legs = threeWay(sb, mode, () => resetWarnLog(sb));
      for (const leg of ['engine', 'live', 'oracle']) {
        assertEqual(legs[leg].code, 0, `${leg} must not judge the origin as a path; got:\n${legs[leg].stderr}`);
      }
      rh9RenameRowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/9: three-way — a deletion-flagged rename (RD) still consumes its origin x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeRenameFixture();
    try {
      gitMvBackdated(sb, 'xx-src.txt', 'b-new.txt');
      rmSync(path.join(sb.dir, 'b-new.txt'));
      assertEqual(porcelainZ(sb), 'RD b-new.txt\0xx-src.txt\0', 'floor: one deletion-flagged rename record');
      const legs = threeWay(sb, mode, () => resetWarnLog(sb));
      for (const leg of ['engine', 'live', 'oracle']) {
        assertEqual(legs[leg].code, 0, `${leg} must skip the RD record and its origin; got:\n${legs[leg].stderr}`);
      }
      rh9RenameRowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/9: three-way — a worktree rename ( R) still consumes its origin x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeRenameFixture();
    try {
      // An intent-to-add copy plus a deleted source is a rename git reports in
      // the worktree column only, so a reader that looks for R in column 0
      // alone misreads the origin.
      writeFileSync(path.join(sb.dir, 'b-new.txt'), readFileSync(path.join(sb.dir, 'xx-src.txt')));
      const add = runCommand('git', ['-C', sb.dir, 'add', '-N', 'b-new.txt'], { cwd: sb.dir });
      assert(add.code === 0, `git add -N exited ${add.code}: ${add.stderr}`);
      rmSync(path.join(sb.dir, 'xx-src.txt'));
      utimesSync(path.join(sb.dir, 'b-new.txt'), RH9_TREE_TS, RH9_TREE_TS);
      assertEqual(porcelainZ(sb), ' R b-new.txt\0xx-src.txt\0', 'floor: one worktree rename record');
      const legs = threeWay(sb, mode, () => resetWarnLog(sb));
      for (const leg of ['engine', 'live', 'oracle']) {
        assertEqual(legs[leg].code, 0, `${leg} must not judge the origin as a path; got:\n${legs[leg].stderr}`);
      }
      rh9RenameRowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });

  test(`review-hardening/9: three-way — the record after a rename is still read x ${mode}`, () => {
    requireJqFor(mode);
    const sb = makeRenameFixture();
    try {
      gitMvBackdated(sb, 'aR-old.txt', 'b-new.txt');
      writeFileSync(path.join(sb.dir, 'z.txt'), 'v2\n');
      assertEqual(porcelainZ(sb), 'R  b-new.txt\0aR-old.txt\0 M z.txt\0', 'floor: a rename, then the stale z.txt');
      const legs = threeWay(sb, mode, () => resetWarnLog(sb));
      for (const leg of ['engine', 'live', 'oracle']) {
        assertEqual(legs[leg].code, 2, `${leg} must block on z.txt; got:\n${legs[leg].stderr}`);
        assert(legs[leg].stderr.includes('changed after it was written: z.txt'), `${leg} names z.txt; got:\n${legs[leg].stderr}`);
      }
      rh9RenameRowsRun += 1;
    } finally {
      sb.cleanup();
    }
  });
}

test('review-hardening/9: floor — the rename-origin rows ran all three legs', () => {
  const modesRun = JQ_PRESENT ? 2 : 1;
  assert(rh9RenameRowsRun >= 4 * modesRun, `only ${rh9RenameRowsRun} rename-origin row(s) ran, floor ${4 * modesRun}`);
});

// ---------------------------------------------------------------------------
// vibe-review/11 — KNOWN DIVERGENCE (REVIEW BINDING). Direction, stated once:
// THE ENGINE AND THE LIVE FALLBACK ARE RIGHT; THE FROZEN ORACLE PREDATES THE
// BRANCH.
//
// A receipt whose frontmatter names a `run:` is checked against
// `.vibe/run/flow/reviews/<run>/verdict.json` after the receipt rule passed
// (product R15). The frozen oracle only checks existence and staleness, so it
// passes every bound receipt that exists and is fresh. The engine and the live
// no-node fallback must agree byte for byte on every class (exit, stderr, relay
// bytes), in both jq modes; the oracle is asserted to pass silently where they
// block or warn, so if it ever starts reading bindings the pin fails and must be
// re-derived. The `unbound` row is the control: all three legs agree there.
//
// The receipt sits at the LEGACY path the oracle reads, so the only difference
// a row can show is the binding. No git: every leg takes the existence-only
// pass, then the binding decides. The `unreadable` row puts a directory where
// verdict.json should be — a real EISDIR, which this root-run container can
// produce where chmod cannot.
// ---------------------------------------------------------------------------

const RB_RUN_ID = 'rev-0123456789ab-1';
const RB_CAND = `git-object:${'0123456789abcdef'.repeat(2)}01234567`;
const RB_CAND_OTHER = `git-object:${'1123456789abcdef'.repeat(2)}01234567`;
const rbFrontmatter = (verdict) =>
  `---\nverdict: ${verdict}\nrun: ${RB_RUN_ID}\ncandidate: ${RB_CAND}\n---\n\ncommands + output\n`;
const rbVerdictLine = (verdict, candidate = RB_CAND) => `{"verdict":"${verdict}","candidate":"${candidate}"}\n`;
const REVIEW_BINDING_WHY =
  'ENGINE + LIVE RIGHT / ORACLE PREDATES (vibe-review/11): the frozen oracle checks only existence and ' +
  'staleness, so it passes a fresh receipt whatever review run it names';

// [name, receipt bytes, verdict.json bytes | null (no run dir) | 'dir', engine exit]
const REVIEW_BINDING_ROWS = [
  ['unbound', 'commands + output\n', null, 0],
  ['bound passed', rbFrontmatter('passed'), rbVerdictLine('passed'), 0],
  ['bound gaps_found', rbFrontmatter('gaps_found'), rbVerdictLine('gaps_found'), 2],
  ['forged binding (missing run)', rbFrontmatter('passed'), null, 2],
  ['mismatched candidate', rbFrontmatter('passed'), rbVerdictLine('passed', RB_CAND_OTHER), 2],
  ['malformed verdict.json', rbFrontmatter('passed'), '{"verdict": "passed"}\n', 2],
  ['invalid run id', rbFrontmatter('passed').replace(RB_RUN_ID, 'rev-nope'), null, 2],
  ['unreadable verdict.json', rbFrontmatter('passed'), 'dir', 0],
];

function makeReviewBindingSandbox(state, receiptBody, record) {
  const [flow, phase] = state.split('.');
  const sb = makeHookSandbox({ cursor: { flow, phase, feature: flow === 'feature' ? 'demo' : null, updated: FIXED_TS } });
  mkdirSync(path.join(sb.vibeDir, 'evidence'), { recursive: true });
  writeFileSync(path.join(sb.vibeDir, 'evidence', flow === 'feature' ? 'feature-demo.md' : 'quick.md'), receiptBody);
  const runDir = path.join(sb.dir, '.vibe', 'run', 'flow', 'reviews', RB_RUN_ID);
  mkdirSync(path.join(sb.dir, '.vibe', 'run', 'flow', 'reviews'), { recursive: true });
  if (record === 'dir') mkdirSync(path.join(runDir, 'verdict.json'), { recursive: true });
  else if (record !== null) {
    mkdirSync(runDir, { recursive: true });
    writeFileSync(path.join(runDir, 'verdict.json'), record);
  }
  return sb;
}

let reviewBindingRowsRun = 0;

for (const state of ['feature.verify', 'quick.verify']) {
  for (const mode of JQ_MODES) {
    for (const [name, receiptBody, record, engineCode] of REVIEW_BINDING_ROWS) {
      test(`vibe-review/11: three-way — ${name} / ${state} x ${mode}`, () => {
        requireJqFor(mode);
        const sb = makeReviewBindingSandbox(state, receiptBody, record);
        try {
          const spawns = modeSpawn(mode, sb.root);
          const legOf = (script) => {
            resetWarnLog(sb);
            const r = runOracleScript(script, [], mode, oracleEnv(sb), { cwd: sb.root, input: '{}' });
            return { code: r.code, stdout: r.stdout, stderr: r.stderr, log: readWarnLog(sb) };
          };
          resetWarnLog(sb);
          const e = runGateHook(sb.root, sb.vibeDir, '{}', { spawnGit: spawns.spawnGit });
          const engine = { code: e.code, stdout: e.stdout, stderr: e.stderr, log: readWarnLog(sb) };
          const live = legOf(GATE_LIVE);
          const oracle = legOf(GATE_ORACLE);
          for (const leg of [live, oracle]) {
            leg.stderr = leg.stderr.replace(PRED3_RE, '');
            leg.log = leg.log.replace(PRED3_LOG_RE, '');
          }
          assert(!PRED3_RE.test(engine.stderr), `${name}: the engine emitted the deleted predicate-3 nudge`);

          assertEqual(engine.code, engineCode, `${name}: engine exit; stderr:\n${engine.stderr}`);
          assertEqual(compareHook(`${name}: live vs engine`, live, engine), null, 'the live fallback must match the engine byte for byte');

          if (name === 'unbound') {
            assertEqual(compareHook(`${name}: oracle vs engine`, oracle, engine), null, 'control: an unbound receipt is today\'s rule on all three legs');
            assertEqual(engine, { code: 0, stdout: '', stderr: '', log: '' }, 'control: an unbound fresh receipt passes silently');
          } else {
            assertEqual(oracle, { code: 0, stdout: '', stderr: '', log: '' }, `${name}: ${REVIEW_BINDING_WHY}. If the frozen oracle now reacts, re-derive this pin`);
            if (name !== 'bound passed') {
              assert(compareHook(name, oracle, engine) !== null, `${name}: the pin is INERT — engine and oracle agree, so delete it and let the byte comparison run`);
            }
          }
          if (name === 'unreadable verdict.json') {
            assertMatch(engine.stderr, /^vibe-gate: review run rev-0123456789ab-1: verdict\.json could not be read — applying the receipt rule only\. \(warn-only\)\n$/);
            assertEqual(engine.log, engine.stderr.replace(/^vibe-gate: /, 'gate: '), 'the fallback warn reaches the relay');
          }
          reviewBindingRowsRun += 1;
        } finally {
          sb.cleanup();
        }
      });
    }
  }
}

test('vibe-review/11: floor — every review-binding row ran all three legs', () => {
  const modesRun = JQ_PRESENT ? 2 : 1;
  const floor = REVIEW_BINDING_ROWS.length * 2 * modesRun;
  assert(REVIEW_BINDING_ROWS.length >= 8, 'the review-binding table lost a class');
  assert(reviewBindingRowsRun >= floor, `only ${reviewBindingRowsRun} review-binding row(s) ran, floor ${floor}`);
});

test('vibe-review/11: re-entry — a bound gaps_found blocks on the first stop and passes on the re-entrant one, on both live legs', () => {
  const sb = makeReviewBindingSandbox('feature.verify', rbFrontmatter('gaps_found'), rbVerdictLine('gaps_found'));
  try {
    const first = runGateHook(sb.root, sb.vibeDir, '{}', {});
    assertEqual(first.code, 2);
    assertEqual(runGateHook(sb.root, sb.vibeDir, '{"stop_hook_active":true}', {}), { code: 0, stdout: '', stderr: '' });
    const live = runOracleScript(GATE_LIVE, [], 'jq', oracleEnv(sb), { cwd: sb.root, input: '{}' });
    assertEqual(live.code, 2);
    const again = runOracleScript(GATE_LIVE, [], 'jq', oracleEnv(sb), { cwd: sb.root, input: '{"stop_hook_active":true}' });
    assertEqual({ code: again.code, stderr: again.stderr }, { code: 0, stderr: '' });
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// KNOWN DIVERGENCE (PLATFORM) — `stop_hook_active: true` on a sed WITHOUT GNU
// BRE alternation. Direction, stated once: THE ENGINE IS RIGHT. THE ORACLE'S
// no-jq SED LEG IS WRONG ON THIS PLATFORM.
//
// The frozen oracle reads the re-entry token without jq as
//   sed -n 's/.*"stop_hook_active"[[:space:]]*:[[:space:]]*\(true\|false\).*/\1/p'
// `\|` (alternation inside a BRE) is a GNU sed extension. BSD sed — stock on
// macOS — treats it as a LITERAL `|`, so the expression matches nothing,
// STOP_ACTIVE comes back empty, the oracle concludes "not a re-entry" and RUNS
// THE GATE: warning, or exiting 2, on the one invocation whose entire purpose is
// to not fire twice. hook.mjs parses the JSON and returns early, correctly. This
// is what turned the macOS CI leg red while ubuntu stayed green (5 of 466).
//
// The engine must NEVER be "fixed" to match: returning early on
// stop_hook_active IS the re-entry guard. Reproducing the BSD sed leg would make
// the Stop hook block its own re-invocation — a block loop and a wedged session,
// which is precisely the failure the STRING pins below already resolved in the
// other direction.
//
// The oracle stays BYTE-FROZEN. It is a verbatim historical copy and its whole
// evidentiary value is that it is unedited — so what this records is that the
// historical bash hook genuinely WAS broken on a jq-less macOS, and the port
// fixed it. The live no-node fallback (GATE_LIVE) keeps the same sed read, so
// the pin runs on that leg too: a node-less, jq-less macOS target still has it.
//
// Runs on BOTH dialects, with dialect-conditional expectations — never skipped:
// the engine half of the contract is asserted everywhere, and the oracle half
// asserts the dialect really does behave as claimed, so the pin cannot rot.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The untracked-directory pin above only means anything while the ORACLE really
// does collapse — and that is a git CONFIG decision, not a git constant. A
// developer (or a CI image) with
//   [status]
//     showUntrackedFiles = all
// in ~/.gitconfig makes the frozen oracle enumerate too, the two sides agree,
// and the pin fails as a FALSE RED on their machine only. Observed exactly that
// way: `HOME=<fake with that option> node run.mjs` -> 659 passed, 2 failed, and
// only that fixture failed.
//
// run.mjs neutralizes it for the whole suite (GIT_CONFIG_GLOBAL/SYSTEM +
// GIT_CONFIG_NOSYSTEM). This test is what keeps that neutralization from
// rotting into a comment: it exercises the config in BOTH ambient states, and
// the hostile state is produced by DELETING the neutralization from the child
// env — not by hoping the ambient machine has the option unset, which is the
// exact shape this repo's `unsetEnv` lesson exists for.
// ---------------------------------------------------------------------------
test('hermetic: an ambient status.showUntrackedFiles cannot change what the gate parity fixtures prove', () => {
  const fixture = GATE_FIXTURES.find((f) => f.untracked);
  assert(fixture, 'floor: the untracked-directory fixture must exist for this test to guard anything');
  const sb = buildGateSandbox(fixture);
  const home = mkTempRoot('vibe-parity-home-');
  const emptyHome = mkTempRoot('vibe-parity-home-empty-');
  const NEUTRALIZERS = ['GIT_CONFIG_GLOBAL', 'GIT_CONFIG_SYSTEM', 'GIT_CONFIG_NOSYSTEM'];
  const plainPorcelain = (opts) => runCommand('git', ['-C', sb.dir, 'status', '--porcelain'], opts).stdout;
  try {
    writeFileSync(path.join(home, '.gitconfig'), '[status]\n\tshowUntrackedFiles = all\n');

    // (a) THE FAILURE MODE, reproduced on purpose: hostile config, and the
    // harness's neutralization deleted from the child environment. git
    // enumerates, so the oracle would see what the engine sees and the
    // divergence pin would go red for a reason that has nothing to do with the
    // code. This is the control that proves (b) is doing work.
    const hostile = plainPorcelain({ env: { HOME: home }, unsetEnv: NEUTRALIZERS });
    assert(
      hostile.includes(`${UNTRACKED_FILE_REL}`),
      `floor: with the neutralization removed, an ambient showUntrackedFiles=all must make plain --porcelain ` +
        `enumerate ${UNTRACKED_FILE_REL} — if it does not, this test is no longer reproducing the failure it guards:\n${hostile}`,
    );

    // (b) Same hostile config, neutralization in place (the harness default):
    // git collapses the directory again, which is the behaviour the frozen
    // oracle is pinned against.
    const neutralized = plainPorcelain({ env: { HOME: home } });
    assert(
      neutralized.includes('?? vendor/') && !neutralized.includes(UNTRACKED_FILE_REL),
      `the suite's git-config neutralization is not in effect — an ambient ~/.gitconfig is reaching the ` +
        `fixtures:\n${neutralized}`,
    );

    // (c) The other ambient state, asserted rather than assumed: an empty HOME
    // must produce the identical bytes. A neutralization that only worked when
    // something was there to neutralize would be indistinguishable from luck.
    assertEqual(
      plainPorcelain({ env: { HOME: emptyHome } }),
      neutralized,
      'a clean HOME and a hostile HOME must give the fixtures byte-identical porcelain',
    );

    // (d) And the engine is unaffected in every state — it passes `-uall`
    // explicitly, so it enumerates no matter what the config says. The argv is
    // the engine's own (`-z` and the `-- .` project scope, review-hardening/9).
    for (const [label, opts] of [
      ['hostile HOME', { env: { HOME: home } }],
      ['empty HOME', { env: { HOME: emptyHome } }],
      ['hostile HOME, neutralization deleted', { env: { HOME: home }, unsetEnv: NEUTRALIZERS }],
    ]) {
      const engineView = runCommand('git', ['-C', sb.dir, 'status', '--porcelain', '-z', '-uall', '--', '.'], opts).stdout;
      assert(
        engineView.includes(UNTRACKED_FILE_REL),
        `${label}: the engine's own argv must enumerate regardless of config; got:\n${engineView}`,
      );
    }
  } finally {
    rmSync(home, { recursive: true, force: true });
    rmSync(emptyHome, { recursive: true, force: true });
    sb.cleanup();
  }
});

// review-hardening/9 — an ambient GIT_DIR (a git hook or a pre-commit wrapper
// exports it) beats both `-C` and `cwd`, so without run.mjs deleting it every
// fixture `git init`, `git config` and `git commit` would act on THAT repo. The
// suite runs a git-backed row in a child runner with GIT_DIR, GIT_WORK_TREE and
// GIT_INDEX_FILE pointing at a decoy, and asserts the decoy is untouched.
test('review-hardening/9: hermetic: an ambient GIT_DIR, GIT_WORK_TREE or GIT_INDEX_FILE never reaches the fixtures', () => {
  const decoy = mkTempRoot('vibe-parity-decoy-');
  try {
    writeFileSync(path.join(decoy, 'decoy.txt'), 'decoy\n');
    for (const gitArgs of [
      ['init', '-q'],
      ['config', 'user.email', 'd@d'],
      ['config', 'user.name', 'd'],
      ['config', 'commit.gpgsign', 'false'],
      ['config', 'tag.gpgsign', 'false'],
      ['add', '-A'],
      ['commit', '-qm', 'decoy'],
    ]) {
      const r = runCommand('git', gitArgs, { cwd: decoy });
      assert(r.code === 0, `decoy: \`git ${gitArgs.join(' ')}\` exited ${r.code}: ${r.stderr}`);
    }
    const gitDir = path.join(decoy, '.git');
    const configBefore = readFileSync(path.join(gitDir, 'config'), 'utf8');
    const headBefore = runCommand('git', ['rev-parse', 'HEAD'], { cwd: decoy }).stdout;
    const child = runCommand(
      process.execPath,
      [path.join(REPO_ROOT, 'flow', 'engine', 'tests', 'run.mjs'), 'three-way control — a plain name blocks on all three legs x no-jq'],
      { env: { GIT_DIR: gitDir, GIT_WORK_TREE: decoy, GIT_INDEX_FILE: path.join(gitDir, 'index') } },
    );
    assertEqual(child.code, 0, `the git-backed row must pass with a hostile GIT_DIR in the env:\n${child.stdout}\n${child.stderr}`);
    assert(child.stdout.includes('1 passed'), `floor: the child runner must run exactly the one row:\n${child.stdout}`);
    assertEqual(readFileSync(path.join(gitDir, 'config'), 'utf8'), configBefore, "the fixtures rewrote the decoy repo's config");
    assertEqual(runCommand('git', ['rev-parse', 'HEAD'], { cwd: decoy }).stdout, headBefore, 'the fixtures committed into the decoy repo');
  } finally {
    rmSync(decoy, { recursive: true, force: true });
  }
});

// review-hardening/9 — git also takes config from the environment, not only from
// files: `git -c k=v` exports GIT_CONFIG_PARAMETERS to the hooks it runs, and
// GIT_CONFIG_COUNT with GIT_CONFIG_KEY_n / GIT_CONFIG_VALUE_n does the same job.
// Either one carrying status.showUntrackedFiles=all makes the frozen oracle
// enumerate, exactly like a hostile ~/.gitconfig, and the untracked-directory
// pins go falsely red. The child runner gets each injection and must stay green.
const ENV_CONFIG_INJECTIONS = [
  ['GIT_CONFIG_PARAMETERS', { GIT_CONFIG_PARAMETERS: "'status.showuntrackedfiles'='all'" }],
  ['GIT_CONFIG_COUNT', { GIT_CONFIG_COUNT: '1', GIT_CONFIG_KEY_0: 'status.showUntrackedFiles', GIT_CONFIG_VALUE_0: 'all' }],
];
test('review-hardening/9: hermetic: env-injected git config (GIT_CONFIG_PARAMETERS, GIT_CONFIG_COUNT) never reaches the fixtures', () => {
  const fixture = GATE_FIXTURES.find((f) => f.untracked);
  assert(fixture, 'floor: the untracked-directory fixture must exist for this test to guard anything');
  const sb = buildGateSandbox(fixture);
  try {
    for (const [label, env] of ENV_CONFIG_INJECTIONS) {
      // Floor: the injection really reaches a git that inherits it.
      const injected = runCommand('git', ['-C', sb.dir, 'status', '--porcelain'], { env }).stdout;
      assert(
        injected.includes(UNTRACKED_FILE_REL),
        `floor: ${label} must make plain --porcelain enumerate ${UNTRACKED_FILE_REL}, or this test reproduces nothing:\n${injected}`,
      );
      const child = runCommand(
        process.execPath,
        [path.join(REPO_ROOT, 'flow', 'engine', 'tests', 'run.mjs'), 'untracked nested project, deep in-place edit: engine blocks, live pinned x no-jq'],
        { env },
      );
      assertEqual(child.code, 0, `${label}: the untracked-directory pin must pass with env-injected config:\n${child.stdout}\n${child.stderr}`);
      assert(child.stdout.includes('1 passed'), `${label}: floor: the child runner must run exactly the one row:\n${child.stdout}`);
    }
  } finally {
    sb.cleanup();
  }
});

// review-hardening/9 — the exact delete list, one variable at a time. Several of
// these leave no trace a decoy repo could show (GIT_NAMESPACE,
// GIT_ALTERNATE_OBJECT_DIRECTORIES), so a child imports run.mjs with every one
// set and reports which survive. The list is spelled here, not imported, so
// dropping a name from run.mjs turns this red.
test('review-hardening/9: run.mjs deletes every ambient repo-location and env-config variable', () => {
  const KEYS = [
    'GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE', 'GIT_COMMON_DIR', 'GIT_OBJECT_DIRECTORY',
    'GIT_ALTERNATE_OBJECT_DIRECTORIES', 'GIT_NAMESPACE', 'GIT_CONFIG_PARAMETERS', 'GIT_CONFIG_COUNT',
    'GIT_CONFIG_KEY_0', 'GIT_CONFIG_VALUE_0', 'GIT_CONFIG_KEY_12', 'GIT_CONFIG_VALUE_12',
  ];
  const env = Object.fromEntries(KEYS.map((k) => [k, `/nonexistent/${k}`]));
  const probe = [
    `const keys = ${JSON.stringify(KEYS)};`,
    "const before = keys.filter((k) => k in process.env);",
    `await import(${JSON.stringify(pathToFileURL(path.join(REPO_ROOT, 'flow', 'engine', 'tests', 'run.mjs')).href)});`,
    "const after = keys.filter((k) => k in process.env);",
    "console.log(JSON.stringify({ before, after, nosystem: process.env.GIT_CONFIG_NOSYSTEM ?? null }));",
  ].join('\n');
  const r = runCommand(process.execPath, ['--input-type=module', '-e', probe], { env });
  assertEqual(r.code, 0, `the probe must run:\n${r.stdout}\n${r.stderr}`);
  const out = JSON.parse(r.stdout.trim().split('\n').pop());
  assertEqual(out.before, KEYS, 'floor: every variable must be set before run.mjs loads');
  assertEqual(out.after, [], `run.mjs must delete each of these; survivors: ${out.after.join(', ')}`);
  assertEqual(out.nosystem, '1', 'the GIT_CONFIG_(KEY|VALUE)_n sweep must not touch the neutralizers run.mjs sets');
});

test("KNOWN DIVERGENCE (BSD sed): stop_hook_active true — the ENGINE returns early (right); the ORACLE's no-jq sed leg misses the token because \\| is GNU-only", () => {
  const sb = buildGateSandbox({
    name: 'quick.verify',
    cursor: { flow: 'quick', phase: 'verify', feature: null, updated: FIXED_TS },
  });
  try {
    applyReceiptState(sb, 'none'); // receipt-less: the gate BLOCKS if it ever runs
    const stdin = '{"stop_hook_active":true}';
    const o = runOracleScript(GATE_ORACLE, [], 'no-jq', oracleEnv(sb), { cwd: sb.root, input: stdin });
    const e = runGateHook(sb.root, sb.vibeDir, stdin, { spawnGit: modeSpawn('no-jq', sb.root).spawnGit });

    // The ENGINE's contract, asserted on every platform — this is the fail-safe
    // behaviour and the thing that must never regress.
    assertEqual(e.code, 0, 'the engine must return early on a re-entrant Stop — a gate that blocks its own re-invocation is a block loop');
    assertEqual(e.stdout, '', 'a re-entrant Stop must emit nothing on stdout');
    assertEqual(e.stderr, '', 'a re-entrant Stop must emit nothing on stderr');

    // Discriminating control: SAME sandbox, re-entry field absent -> it really
    // does block, so the exit 0 above is the guard firing and not a fixture that
    // happens to satisfy the gate.
    const control = runGateHook(sb.root, sb.vibeDir, '{}', { spawnGit: modeSpawn('no-jq', sb.root).spawnGit });
    assertEqual(control.code, 2, 'control: without the re-entry field this fixture blocks');

    if (SED_HAS_BRE_ALTERNATION) {
      assertEqual(o.code, 0, "GNU sed: the oracle's sed leg DOES read the token, so both sides short-circuit and there is no divergence to pin here");
      assertEqual(o.stderr, '', 'GNU sed: the oracle short-circuits silently, exactly like the engine');
    } else {
      assertEqual(
        o.code,
        2,
        `BSD sed — ${BSD_SED_WHY}. The oracle falls through into the blocking tooth. If this ever reads 0, this ` +
          'platform grew `\\|` support (or the oracle was edited) and the pin should be re-derived, not deleted silently',
      );
      assertMatch(o.stderr, /BLOCKED/, 'BSD sed: the oracle blocks a Stop it was explicitly told had already fired');
    }
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// KNOWN DIVERGENCE — `stop_hook_active` as the STRING "true" (js-core/8 final
// review, M4). Deliberate, and the reason it is deliberate is that the ORACLE
// DISAGREES WITH ITSELF here: `jq -r '.stop_hook_active // false'` renders the
// string as `true` and short-circuits, while the sed leg matches only a bare
// `true`/`false` token and falls through into the blocking tooth. There is no
// single bash behaviour to be byte-identical to.
//
// The engine matches the jq leg. Not because jq is more authoritative, but
// because the two failure modes are not symmetric: reading it as "already
// re-entered" costs one turn of gate enforcement, reading it as "first entry"
// makes the Stop hook block its own re-invocation — a block loop, and a wedged
// session. The port had it the other way round, which is what the differential
// found (30 of 252 comparisons, all on this one input).
//
// Claude Code sends a JSON boolean today, so this is synthetic. It is pinned
// anyway because a platform that ever quotes the field would wedge every
// *.verify session, and because the pin states which leg was chosen and why.
// ---------------------------------------------------------------------------

const STRING_ACTIVE = '{"stop_hook_active":"true"}';

test('KNOWN DIVERGENCE: stop_hook_active as a STRING — engine matches the oracle\'s jq leg (fail-safe), not its sed leg x jq', () => {
  requireJqFor('jq');
  const sb = buildGateSandbox({ name: 'feature.verify with a feature', cursor: { flow: 'feature', phase: 'verify', feature: 'demo', updated: FIXED_TS } });
  try {
    applyReceiptState(sb, 'none'); // receipt-less: the gate would BLOCK if it ran
    const o = runOracleScript(GATE_ORACLE, [], 'jq', oracleEnv(sb), { cwd: sb.root, input: STRING_ACTIVE });
    const e = runGateHook(sb.root, sb.vibeDir, STRING_ACTIVE, { spawnGit: modeSpawn('jq', sb.root).spawnGit });
    assertEqual(o.code, 0, 'oracle sanity: the jq leg short-circuits on a string "true"');
    assertEqual(e.code, 0, 'engine matches it — never blocks its own re-invocation');
    assertEqual(e.stderr, '', 'a re-entrant Stop must emit nothing at all');

    // Discriminating control: the SAME sandbox, with the field absent, DOES
    // block — so the exit 0 above is the re-entry guard firing, not a receipt
    // that happened to satisfy the gate.
    const control = runGateHook(sb.root, sb.vibeDir, '{}', { spawnGit: modeSpawn('jq', sb.root).spawnGit });
    assertEqual(control.code, 2, 'control: without the re-entry field this fixture blocks');
  } finally {
    sb.cleanup();
  }
});

test('KNOWN DIVERGENCE: stop_hook_active as a STRING — the oracle\'s own sed leg would have blocked x no-jq', () => {
  const sb = buildGateSandbox({ name: 'feature.verify with a feature', cursor: { flow: 'feature', phase: 'verify', feature: 'demo', updated: FIXED_TS } });
  try {
    applyReceiptState(sb, 'none');
    const o = runOracleScript(GATE_ORACLE, [], 'no-jq', oracleEnv(sb), { cwd: sb.root, input: STRING_ACTIVE });
    const e = runGateHook(sb.root, sb.vibeDir, STRING_ACTIVE, { spawnGit: modeSpawn('no-jq', sb.root).spawnGit });
    assertEqual(o.code, 2, 'oracle sanity: without jq the sed leg does not recognise the quoted value and blocks');
    assertEqual(
      e.code,
      0,
      'THIS IS THE DIVERGENCE: the engine deliberately does not reproduce the sed leg here — a hook that blocks ' +
        'its own re-invocation is a block loop. If this ever equals 2, the fail-safe choice has been reverted.',
    );
  } finally {
    sb.cleanup();
  }
});

// The `cursor.flow = 5` KNOWN DIVERGENCE pin lived here until
// inject-triggers/5. It pinned oracle "Cursor: 5.impl." against engine
// "Cursor: idle.impl." — jq's `//` truthiness versus readCursor()'s
// `typeof raw.flow === 'string'` guard. R4 deleted the cursor line from BOTH
// implementations, so neither side reads a cursor here at all and the
// divergence has no surface left to appear on. The guard it documented is
// still cursor.mjs's, and cursor.test.mjs owns it directly.

// ---------------------------------------------------------------------------
// PERFORMANCE BUDGET (js-core/8 final review, I2).
//
// tech.md's Performance Budget says, in these words: "`parity.test.mjs` records
// wall time per command and fails above 150 ms". No such code existed anywhere
// under engine/tests — the spec named an assertion that did not exist, which is
// the worst kind of number to leave in a document: the next reader believes it
// is enforced. This is that assertion, in the file the spec names.
//
// WHAT IS MEASURED: the real end-to-end cost a hook pays — process spawn, module
// graph load, and the command — via the CLI, not an in-process call. An
// in-process measurement would exclude Node startup, which is most of the cost
// and the entire reason the budget exists.
//
// WHY THE MINIMUM, NOT THE MEAN OR MEDIAN: a wall-time assertion on shared CI is
// exactly the test everyone learns to re-run. Scheduler noise is strictly
// ADDITIVE — a run can be delayed, never accelerated — so min-of-N is the
// least-biased estimator of a command's true cost, and it is the only statistic
// a noisy neighbour cannot inflate. It keeps its teeth: a genuine regression
// (an added dependency, a synchronous scan, a second machine parse) raises the
// floor along with everything else. The median is RECORDED alongside it, so a
// broadly-slower run is visible in the log even though it does not fail the
// build.
//
// WHY THAT IS NOT ENOUGH, AND WHAT THE CONTROL IS FOR: min-of-N only survives
// noise that some runs escape. Self-attacked by oversubscribing this machine 3x
// (12 busy loops on 4 cores), EVERY run is contended and the floor itself
// inflates — measured: `doctrine` min 155 ms, and the assertion goes red for a
// reason no one can act on. So the run is CALIBRATED: a bare `node -e 0` spawn,
// which the engine must pay before executing a single line of vibe code, is
// timed the same way. Measured here: ~27 ms idle, ~63-71 ms under that same 3x
// load. When the control alone eats more than 40% of the whole budget the runner
// is not delivering usable timings, and the test SKIPS with the number rather
// than failing — a visible "could not measure", never a silent pass. Expressing
// the control ceiling as a fraction of the documented ceiling keeps 150 the only
// number anyone has to maintain.
//
// The measured floor on the development machine is ~48 ms for orders (bash
// oracle ~18 ms), so the 150 ms ceiling carries roughly 3x headroom. Note
// separately that tech.md's aspirational "under 50 ms cold for orders" TARGET is
// met only at the minimum, not at the median — a spec-drift item for compound,
// deliberately NOT resolved here by relaxing the documented number.
// ---------------------------------------------------------------------------

const PERF_CEILING_MS = 150; // tech.md, Performance Budget — "fails above 150 ms"
const PERF_RUNS = 9;
// Above this, a bare interpreter start dominates the budget and the measurement
// describes the runner rather than the engine.
const PERF_CONTROL_CEILING_MS = PERF_CEILING_MS * 0.4;

function minOf(fn) {
  const samples = [];
  for (let i = 0; i < PERF_RUNS; i += 1) {
    const t0 = process.hrtime.bigint();
    fn();
    samples.push(Number(process.hrtime.bigint() - t0) / 1e6);
  }
  samples.sort((a, b) => a - b);
  return samples;
}

const PERF_COMMANDS = [
  ['orders', ['orders']],
  ['doctrine', ['doctrine']],
  ['state get', ['state', 'get']],
  ['doctor', ['doctor']],
];

test('performance budget: every ported command stays under tech.md\'s 150 ms wall-time ceiling', () => {
  const perfSandbox = makeHookSandbox();
  const control = minOf(() => runCommand(process.execPath, ['-e', '0']));
  const controlMin = control[0];

  const report = [];
  const over = [];

  for (const [name, argv] of PERF_COMMANDS) {
    let lastResult;
    const samples = minOf(() => {
      lastResult = runCli(argv, { cwd: perfSandbox.dir, env: { CLAUDE_PROJECT_DIR: perfSandbox.dir } });
      // A command that CRASHES is fast. Without this the budget would happily
      // certify a broken engine as well within its performance envelope.
      assertEqual(lastResult.code, 0, `\`vibe ${name}\` exited ${lastResult.code} while being timed: ${lastResult.stderr}`);
      assert(lastResult.stdout.length > 0, `\`vibe ${name}\` produced no output while being timed — nothing was measured`);
    });
    const min = samples[0];
    const median = samples[(samples.length - 1) >> 1];
    const max = samples[samples.length - 1];
    report.push(`${name}: min=${min.toFixed(1)}ms median=${median.toFixed(1)}ms max=${max.toFixed(1)}ms (n=${PERF_RUNS})`);
    if (min > PERF_CEILING_MS) {
      over.push(`${name}: ${min.toFixed(1)}ms > ${PERF_CEILING_MS}ms (median ${median.toFixed(1)}ms, max ${max.toFixed(1)}ms)`);
    }
  }

  perfSandbox.cleanup();

  // "records wall time per command" — the numbers go to the log on every run,
  // pass, fail or skip, so a slow trend is observable before it becomes a
  // failure. The control is recorded too: it is what makes a number in this log
  // comparable across machines.
  console.log(
    `        wall time: ${report.join(' | ')} || control (bare node -e 0): min=${controlMin.toFixed(1)}ms`,
  );

  // Calibration gate, AFTER the measurements so the numbers are always logged.
  // MUST be skip(), never a bare return: a return reports `ok` and is
  // indistinguishable from a budget that was actually checked.
  if (controlMin > PERF_CONTROL_CEILING_MS) {
    skip(
      `runner is contended — a bare \`node -e 0\` spawn alone costs ${controlMin.toFixed(1)}ms, over ` +
        `${PERF_CONTROL_CEILING_MS.toFixed(0)}ms (40% of the whole ${PERF_CEILING_MS}ms budget). ` +
        'These timings describe the machine, not the engine; measured above and recorded, not asserted on',
    );
  }

  assertEqual(
    over,
    [],
    'a ported command is over tech.md\'s Performance Budget at its FASTEST of ' +
      `${PERF_RUNS} runs, on a runner whose bare interpreter start measured ${controlMin.toFixed(1)}ms — ` +
      `machine noise cannot explain this, it is a real regression:\n${over.join('\n')}`,
  );
});

// ---------------------------------------------------------------------------
// The matrix's own SHAPE (js-core/8 fix round 3; re-review round 2, Minor 2).
//
// runner.test.mjs asserts the jq-leg population is non-empty and that the two
// halves are the same size. Both are satisfied by a matrix that collapsed from
// 5 fixtures to 1 — and `jqHalfVerdict({total:1, executed:1})` is `ok`, so the
// gate above it would report a clean sweep of a matrix that no longer exists.
// "Adding legs widens the floor on its own" was not true: only removing the
// LAST leg was caught.
//
// This is the floor that says what it means, derived from the tables the matrix
// actually iterates (CURSOR_FIXTURES x JQ_MODES) rather than from a number
// anyone has to remember to raise. Every family that registers at all must
// cover every fixture in every mode.
// ---------------------------------------------------------------------------

const MATRIX_NAME_RE = /^parity matrix: (.+) — (.+) x (jq|no-jq)$/;

// A family may iterate its OWN fixture table when the shared one cannot express
// what it needs to cover — stop-gate's blocking tooth lives in the two *.verify
// states, and CURSOR_FIXTURES carries only one of them and never a
// feature.verify with a feature name to resolve the receipt path from. The
// override is declared here, so "this family iterates a different table" stays a
// checked claim rather than an unexplained set of extra cells.
const FAMILY_FIXTURES = new Map([['hook stop-gate', GATE_FIXTURES]]);

test('parity matrix: every family covers every cursor fixture in BOTH jq modes', () => {
  const families = new Map(); // family -> Set('<fixture> x <mode>')
  for (const t of registeredTests()) {
    const m = MATRIX_NAME_RE.exec(t.name);
    if (!m) continue;
    if (!families.has(m[1])) families.set(m[1], new Set());
    families.get(m[1]).add(`${m[2]} x ${m[3]}`);
  }

  assert(
    families.size > 0,
    `no registered test name matched ${MATRIX_NAME_RE} — the parity matrix has been renamed or removed, ` +
      'which disarms the jq-half gate in run.mjs; update this pattern to the new convention',
  );

  const cellsFor = (fixtures) => {
    const cells = [];
    for (const fixture of fixtures) {
      for (const mode of JQ_MODES) cells.push(`${fixture.name} x ${mode}`);
    }
    return cells;
  };

  const gaps = [];
  for (const [family, seen] of [...families].sort()) {
    const fixtures = FAMILY_FIXTURES.get(family) ?? CURSOR_FIXTURES;
    const expected = cellsFor(fixtures);
    for (const cell of expected) if (!seen.has(cell)) gaps.push(`${family}: missing '${cell}'`);
    for (const cell of seen) if (!expected.includes(cell)) gaps.push(`${family}: unexpected '${cell}'`);
    // An override may only WIDEN the shared table, never narrow it: otherwise
    // FAMILY_FIXTURES becomes a way to shrink a family's coverage while this
    // floor reports it complete.
    for (const shared of CURSOR_FIXTURES) {
      if (!fixtures.some((f) => f.name === shared.name)) {
        gaps.push(`${family}: its FAMILY_FIXTURES override drops the shared fixture '${shared.name}'`);
      }
    }
  }
  assertEqual(
    gaps,
    [],
    'the parity matrix is (that family\'s fixtures) x JQ_MODES per family — a family that stopped generating a cell ' +
      'shrinks the population the jq-half gate counts without emptying it, which is invisible to a ' +
      `non-empty floor:\n${gaps.join('\n')}`,
  );

  // The two BLOCKING hooks must be IN the matrix. They were the whole gap the
  // final review found: every other family could be present and green while
  // guard/gate — the only two commands that can exit 2 — had no oracle at all.
  for (const required of ['hook pre-tool-use-guard', 'hook stop-gate']) {
    assert(
      families.has(required),
      `'${required}' is not in the parity matrix — the two hooks that can BLOCK a tool call or a turn must ` +
        'always be compared against their frozen bash oracles (GUARD_ORACLE, GATE_ORACLE), never trusted from a port review',
    );
  }

  // And the population is a real matrix, not a single surviving cell.
  assert(
    CURSOR_FIXTURES.length >= 2 && GATE_FIXTURES.length > CURSOR_FIXTURES.length && JQ_MODES.length === 2,
    `the matrix collapsed: ${CURSOR_FIXTURES.length} shared fixture(s), ${GATE_FIXTURES.length} gate fixture(s) x ${JQ_MODES.length} mode(s)`,
  );
});

// The oracle differential's own INPUT TABLES (self-attack on this file).
//
// Every table below can be trimmed to a single entry while the test NAMES, the
// registered count, the per-family fixture floor above and the jq-half gate all
// stay exactly the same — the differential keeps reporting a clean sweep of a
// surface that no longer exists. That is the same failure mode fix round 3 found
// in the fixture matrix, one level down in the inputs.
//
// Deliberately a TEST, not a module-scope assert: a floor that throws at import
// time crashes the runner (`test runner crashed: ...`, exit 1) instead of
// reporting a named failure among its peers. Loud either way, but only one of
// them tells you which floor broke without reading a stack trace.
test('parity oracles: the differential\'s input tables have not been trimmed to a token entry', () => {
  const thin = [];
  const floors = [
    ['GUARD_STDIN_SHAPES', GUARD_STDIN_SHAPES.length, 20],
    ['GATE_STDIN_SHAPES', GATE_STDIN_SHAPES.length, 7],
    ['RECEIPT_STATES', RECEIPT_STATES.length, 4],
    ['GATE_FIXTURES', GATE_FIXTURES.length, 7],
  ];
  for (const [name, actual, floor] of floors) {
    if (actual < floor) thin.push(`${name}: ${actual} entr(ies), floor ${floor}`);
  }
  assertEqual(
    thin,
    [],
    'an input table of the guard/gate oracle differential has shrunk. The comparison still runs and still ' +
      `passes — over almost nothing:\n${thin.join('\n')}`,
  );

  // The receipt states are named, not just counted: the two BLOCKING outcomes
  // and the M1 discriminating case are what the tooth IS, and a same-sized table
  // of four harmless states would satisfy a bare length floor.
  assertEqual(
    [...RECEIPT_STATES].sort(),
    ['evidence-sibling', 'fresh', 'none', 'stale'],
    'the gate differential must keep all four receipt states: missing (block), fresh (pass), stale (block), ' +
      'and a newer SIBLING receipt under evidence/ (must NOT block)',
  );

  // Likewise for the stdin shapes that decide whether the gate runs at all.
  const gateShapeNames = GATE_STDIN_SHAPES.map(([n]) => n);
  // REENTRY_TRUE_SHAPE by reference, not by re-spelling: the BSD-sed carve-out
  // above selects its case by matching that exact name, so a rename that missed
  // one of the two would silently disarm the carve-out AND this floor together.
  for (const required of ['empty stdin', 'unparseable stdin', REENTRY_TRUE_SHAPE]) {
    assert(
      gateShapeNames.includes(required),
      `the gate differential lost its '${required}' shape — that is a re-entry/degrade path, not a filler case`,
    );
  }
});

// The frozen oracles must actually BE the pre-port bash hooks, not a
// convenience rewrite that drifted toward the port it is supposed to judge.
// Structural, since their provenance (git `main`) will not be reachable forever:
// each must carry the FROZEN banner, must still contain the load-bearing
// spellings the port had to reproduce, and must contain no trace of the Node
// shim that replaced it.
test('parity oracles: the guard oracle and oracles/…/stop-gate.sh are the bash originals, not shims', () => {
  const guard = readFileSync(GUARD_ORACLE, 'utf8');
  const gate = readFileSync(GATE_ORACLE, 'utf8');
  for (const [name, src] of [['pre-tool-use-guard.sh', guard], ['stop-gate.sh', gate]]) {
    assertMatch(src, /PARITY ORACLE/, `${name} lost its parity-oracle banner`);
    assert(!/cli\.mjs/.test(src), `${name} has been overwritten with the Node shim — the oracle is gone again`);
    assert(!/exec node/.test(src), `${name} has been overwritten with the Node shim — the oracle is gone again`);
  }
  assertMatch(gate, /FROZEN PARITY ORACLE/, 'oracles/…/stop-gate.sh lost its frozen-oracle banner');
  // GUARD_ORACLE is the live fallback, which has been edited since it was
  // restored (the v0.4 docs/spec path classes, review-hardening/19's matcher
  // comment). Its banner must not claim to be a frozen verbatim copy, and must
  // name the byte-frozen original under oracles/.
  assert(!/FROZEN PARITY ORACLE/.test(guard), 'pre-tool-use-guard.sh still calls itself frozen, but it has been edited');
  assert(!/restored\s*(?:#\s*)?verbatim/.test(guard), 'pre-tool-use-guard.sh still claims a verbatim copy of the pre-port hook');
  assert(
    guard.includes('oracles/bash/flow/hooks-fallback/pre-tool-use-guard.sh'),
    'pre-tool-use-guard.sh must name the byte-frozen original under oracles/',
  );
  assertMatch(guard, /detect-context\.sh|"\$DETECT" decide/, 'the guard oracle no longer delegates to detect-context.sh');
  assertMatch(guard, /sniff_bash/, 'the guard oracle lost its warn-only Bash sniffer');
  assertMatch(gate, /stop_hook_active/, 'the gate oracle lost its re-entry guard');
  assertMatch(gate, /-nt "\$receipt"/, 'the gate oracle lost its receipt staleness comparison');

  // The live fallback is the no-node path, so it must never become the Node
  // shim either — that would leave a node-less target with no Stop gate at all.
  // Since review-hardening/10 it is no longer the oracle: it is fixed, so its
  // banner must not claim to be frozen, and must name where the frozen copy is.
  const live = readFileSync(GATE_LIVE, 'utf8');
  assert(!/FROZEN PARITY ORACLE/.test(live), 'flow/hooks-fallback/stop-gate.sh still calls itself the frozen oracle');
  assert(
    live.includes('oracles/bash/flow/hooks-fallback/stop-gate.sh'),
    'flow/hooks-fallback/stop-gate.sh must name the frozen oracle it was forked from',
  );
  assert(!/cli\.mjs/.test(live), 'flow/hooks-fallback/stop-gate.sh has been overwritten with the Node shim');
  assert(!/exec node/.test(live), 'flow/hooks-fallback/stop-gate.sh has been overwritten with the Node shim');
});

// flow-v2/F6: raw path controls are encoded by live producers; the frozen
// oracle's quoted-name miss stays frozen. These assert absolute 2/2/0 results.
for (const mode of JQ_MODES) {
  test(`flow-v2/F6: newline path encoding survives live Stop grammar x ${mode}`, () => {
    requireJqFor(mode);
    const sb=makeThreeWayFlatFixture();
    try {
      writeFileSync(path.join(sb.dir,'changed\nfile.txt'),'new');
      const records=runCommand('git',['status','--porcelain','-z','-uall','--','.'],{cwd:sb.dir}).stdout;
      assert(records.includes('?? changed\nfile.txt\0'),'real git names newline path');
      const legs=threeWay(sb,mode,()=>resetWarnLog(sb));
      assertDivergentRow('newline',legs,'changed\\x0afile.txt');
      for (const leg of [legs.engine,legs.live]) {
        assert(leg.stderr.split('\n').filter(Boolean).slice(1).every(l=>l.startsWith('  ')),leg.stderr);
      }
    } finally {sb.cleanup();}
  });
}

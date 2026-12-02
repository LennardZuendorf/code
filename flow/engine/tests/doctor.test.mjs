// vibe-spec: literal-file
// engine/tests/doctor.test.mjs — engine/commands/doctor.mjs (js-core/6, R2).
//
// The oracle is flow/scripts/doctor.sh. Never hand-copy its expected output:
// every parity assertion spawns a COPY of the real script (byte-identical,
// via copyFileSync) inside a throwaway sandbox laid out as
// <sandbox>/flow/scripts/doctor.sh plus <sandbox>/.agents/skills/{spec,vibe}
// and <sandbox>/.claude/{hooks,settings.json} plus a <sandbox>/.spec marker
// — doctor.sh's own find_root(SCRIPT_DIR) walks flow/scripts -> flow ->
// sandbox root (marker) — so its self-resolution runs for real, against
// sandbox files, and never touches this repo's live flow/state.json.
//
// CLAUDE_PROJECT_DIR is ambient in every Claude Code session; doctor.sh has
// NO CLAUDE_PROJECT_DIR axis at all (unlike doctrine.sh's cursor rule — see
// commands/doctor.mjs's header), so the parity assertions below call
// runDoctor() directly with the sandbox's own resolved root/vibeDir/
// skillsDir, bypassing resolveRoot()/resolveVibeDir()/resolveSkillsDir()
// entirely (same pattern doctrine.test.mjs/orders.test.mjs use for their
// core parity matrix) — only the dedicated CLI tests near the bottom
// exercise the real resolve* wiring, and those explicitly neutralise or
// pin CLAUDE_PROJECT_DIR per the js-core/5 lesson.
//
// $HOME is read by the oracle's dep_present() and the instruction.coverage
// plugin probe. Every test that cares fixtures its OWN throwaway HOME and
// passes it to both sides explicitly (oracle via spawn env, engine via
// opts.home) — never the real machine's ~/.claude.
//
// Adversarial, not just happy paths (per the task brief): missing
// state-machine.json, a broken core.spec/core.vibe symlink, an invalid
// cursor, a missing validate-state.sh, an absent deps.json dependency,
// missing hook scripts, settings.json present but not wiring a hook, and
// the no-jq path (guarded behind JQ_PRESENT, plus a couple of pinned
// divergence tests that spawn the oracle with jq genuinely removed from
// PATH via a symlink farm, never hand-copied).

import {
  mkdirSync,
  writeFileSync,
  readFileSync,
  readdirSync,
  copyFileSync,
  symlinkSync,
  realpathSync,
  rmSync,
  chmodSync,
  cpSync,
  accessSync,
  statSync,
  constants as fsConstants,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { test, assert, assertEqual, assertIncludes, assertMatch, runCommand, runCli, makeHookSandbox, skip, mkTempRoot } from './run.mjs';
import { runDoctor } from '../commands/doctor.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const ORACLE_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'doctor.sh');
const VALIDATE_STATE_SRC = path.join(REPO_ROOT, 'flow', 'scripts', 'validate-state.sh');
const REAL_MACHINE = readFileSync(path.join(REPO_ROOT, 'flow', 'state-machine.json'), 'utf8');
const REAL_SKILL_MD = readFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), 'utf8');
const REAL_DEPS = readFileSync(path.join(REPO_ROOT, 'flow', 'reference', 'deps.json'), 'utf8');

const HOOK_SCRIPTS = [
  'session-start-doctrine.sh',
  'user-prompt-submit-inject.sh',
  'pre-tool-use-guard.sh',
  'stop-gate.sh',
];

const JQ_PRESENT = runCommand('bash', ['-c', 'command -v jq >/dev/null 2>&1']).code === 0;

// ---------------------------------------------------------------------------
// Two PATH shims, both built lazily (readdir'ing every PATH dir is not free)
// and both POSTCONDITION-ASSERTED at build time. Without that, a shim that
// quietly failed to exclude its tool would surface as a byte mismatch five
// tests later — or not at all.
//
// Each shim exists because the divergence pins below hand the ENGINE an
// explicit verdict (`jqPresent: false`, `specBin: undefined`) while the oracle
// can only reach its verdict from its own PATH. So the shim has to carry
// neither the named tool NOR `vibe-spec`: on a machine that installed the
// binary — `install.sh --global --build-spec-bin`, i.e. exactly what this
// feature tells users to do — an ambient `vibe-spec` would reach the oracle
// through the shim while the engine stays pinned absent, and the two sides
// would then be describing two different machines. That is a suite that goes
// red for following the README, which is how this round was found.
// ---------------------------------------------------------------------------

function regularExecutableIn(dir, name) {
  const full = path.join(dir, name);
  try {
    if (!statSync(full).isFile()) return false;
    accessSync(full, fsConstants.X_OK);
    return true;
  } catch {
    return false;
  }
}

// Resolve a PATH-shaped directory list the way the probes do: a zero-length
// entry is the current directory (POSIX), and only a regular executable
// counts. Never `command -v` — bash resolves a non-executable regular file
// too, which is not what either probe reports.
function pathResolvesIn(dirs, name) {
  return dirs.some((dir) => regularExecutableIn(dir === '' ? '.' : dir, name));
}

function pathHas(name) {
  return pathResolvesIn((process.env.PATH ?? '').split(':'), name);
}

let cachedNoJqPath;
function noJqPath() {
  if (cachedNoJqPath !== undefined) return cachedNoJqPath;
  const exclude = new Set(['jq']);
  if (pathHas('vibe-spec')) exclude.add('vibe-spec');
  if (!JQ_PRESENT && exclude.size === 1) {
    // Nothing to strip and jq already absent: the ambient PATH IS the shim
    // (CI's "jq stripped from PATH" leg runs the suite in exactly this state).
    cachedNoJqPath = process.env.PATH ?? '';
    return cachedNoJqPath;
  }
  const shimDir = mkTempRoot('vibe-doctor-nojq-bin-');
  const dirs = (process.env.PATH ?? '').split(':').filter(Boolean);
  for (const dir of dirs) {
    let entries;
    try {
      entries = readdirSync(dir);
    } catch {
      continue;
    }
    for (const name of entries) {
      if (exclude.has(name)) continue;
      const link = path.join(shimDir, name);
      try {
        symlinkSync(path.join(dir, name), link);
      } catch {
        // duplicate name across PATH dirs (first writer wins) — fine, that
        // mirrors normal PATH lookup precedence.
      }
    }
  }
  // Version managers (mise, asdf) put a `node` SHIM on PATH that only works
  // when it can re-find its manager; symlinked into this farm it prints no
  // version, so the bash oracle reports `node present ()`. Point `node` at the
  // real binary running this suite instead.
  try {
    rmSync(path.join(shimDir, 'node'), { force: true });
    symlinkSync(realpathSync(process.execPath), path.join(shimDir, 'node'));
  } catch {
    // best effort: fall back to the PATH-derived link
  }
  for (const name of exclude) {
    assert(
      !pathResolvesIn([shimDir], name),
      `no-jq shim still resolves ${name} — the divergence pins below would compare the code against the ambient machine instead of pinning it`,
    );
  }
  cachedNoJqPath = shimDir;
  return cachedNoJqPath;
}

let cachedNoSpecBinPath;
function specBinOnPath() {
  return pathHas('vibe-spec');
}
function noSpecBinPath() {
  if (cachedNoSpecBinPath !== undefined) return cachedNoSpecBinPath;
  if (!specBinOnPath()) {
    cachedNoSpecBinPath = process.env.PATH ?? '';
    return cachedNoSpecBinPath;
  }
  const shimDir = mkTempRoot('vibe-doctor-nospecbin-');
  for (const dir of (process.env.PATH ?? '').split(':').filter(Boolean)) {
    let entries;
    try {
      entries = readdirSync(dir);
    } catch {
      continue;
    }
    for (const name of entries) {
      if (name === 'vibe-spec') continue;
      try {
        symlinkSync(path.join(dir, name), path.join(shimDir, name));
      } catch {
        // duplicate name across PATH dirs (first writer wins) — normal precedence.
      }
    }
  }
  assert(
    !pathResolvesIn([shimDir], 'vibe-spec'),
    'no-spec-bin shim still resolves vibe-spec — every "genuinely absent" pin below would run against the ambient machine',
  );
  cachedNoSpecBinPath = shimDir;
  return cachedNoSpecBinPath;
}

// ---------------------------------------------------------------------------
// Sandbox builder — fine-grained control over every doctor.sh check surface.
// ---------------------------------------------------------------------------

function makeBaseSandbox() {
  const dir = mkTempRoot('vibe-doctor-test-');
  mkdirSync(path.join(dir, '.spec'), { recursive: true }); // marker for find_root()

  const scriptsDir = path.join(dir, 'flow', 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  const scriptPath = path.join(scriptsDir, 'doctor.sh');
  copyFileSync(ORACLE_SRC, scriptPath);

  const skillsDir = path.join(dir, '.agents', 'skills');
  const vibeDir = path.join(skillsDir, 'vibe');
  mkdirSync(vibeDir, { recursive: true });

  let cleaned = false;
  function cleanup() {
    if (cleaned) return;
    cleaned = true;
    rmSync(dir, { recursive: true, force: true });
  }

  return { dir, scriptPath, skillsDir, vibeDir, cleanup };
}

function addSpecSkill(sandbox, mode) {
  const specDir = path.join(sandbox.skillsDir, 'spec');
  rmSync(specDir, { recursive: true, force: true }); // clear whatever the healthy default left behind
  if (mode === 'absent') return;
  if (mode === 'realdir') {
    mkdirSync(specDir, { recursive: true });
    return;
  }
  if (mode === 'symlink') {
    const target = path.join(sandbox.dir, 'real-spec');
    mkdirSync(target, { recursive: true });
    symlinkSync(target, specDir);
    return;
  }
  if (mode === 'broken-symlink') {
    symlinkSync(path.join(sandbox.dir, 'does-not-exist'), specDir);
    return;
  }
  throw new Error(`unknown spec-skill mode: ${mode}`);
}

function addMachine(sandbox, content = REAL_MACHINE) {
  if (content === undefined) return;
  writeFileSync(path.join(sandbox.vibeDir, 'state-machine.json'), content);
}

function addCursor(sandbox, cursor) {
  if (cursor === undefined) return;
  const text = typeof cursor === 'string' ? cursor : `${JSON.stringify(cursor, null, 2)}\n`;
  writeFileSync(path.join(sandbox.vibeDir, 'state.json'), text);
}

function addValidateState(sandbox, { executable = true } = {}) {
  const scriptsDir = path.join(sandbox.vibeDir, 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  const dest = path.join(scriptsDir, 'validate-state.sh');
  copyFileSync(VALIDATE_STATE_SRC, dest);
  chmodSync(dest, executable ? 0o755 : 0o644);
}

function addSkillMd(sandbox, content = REAL_SKILL_MD) {
  writeFileSync(path.join(sandbox.vibeDir, 'SKILL.md'), content);
}

function addDeps(sandbox, content = REAL_DEPS) {
  if (content === undefined) return;
  const refDir = path.join(sandbox.vibeDir, 'reference');
  mkdirSync(refDir, { recursive: true });
  writeFileSync(path.join(refDir, 'deps.json'), content);
}

function addHooks(sandbox, names = HOOK_SCRIPTS) {
  const hooksDir = path.join(sandbox.dir, '.claude', 'hooks');
  mkdirSync(hooksDir, { recursive: true });
  for (const name of names) {
    writeFileSync(path.join(hooksDir, name), '#!/usr/bin/env bash\necho stub\n');
  }
}

function addSettings(sandbox, wiredNames) {
  mkdirSync(path.join(sandbox.dir, '.claude'), { recursive: true });
  const lines = wiredNames.map((n) => `bash "$CLAUDE_PROJECT_DIR/.claude/hooks/${n}"`);
  const body = { hooks: { note: lines } };
  writeFileSync(path.join(sandbox.dir, '.claude', 'settings.json'), `${JSON.stringify(body, null, 2)}\n`);
}

const DELEGATE_HOOK = 'delegate-returned.sh';

// Task 4.3: the PostToolUse (Agent|Task) delegate-returned hook. `script`
// writes .claude/hooks/delegate-returned.sh; `wired` appends its settings.json
// entry (settings.json must already exist, or is created).
function addDelegateHook(sandbox, { script = true, wired = true } = {}) {
  if (script) {
    mkdirSync(path.join(sandbox.dir, '.claude', 'hooks'), { recursive: true });
    writeFileSync(path.join(sandbox.dir, '.claude', 'hooks', DELEGATE_HOOK), '#!/usr/bin/env bash\necho stub\n');
  }
  if (wired) {
    const sp = path.join(sandbox.dir, '.claude', 'settings.json');
    let body = { hooks: {} };
    try {
      body = JSON.parse(readFileSync(sp, 'utf8'));
    } catch {}
    body.hooks.PostToolUse = [
      {
        matcher: 'Agent|Task',
        hooks: [{ type: 'command', command: `bash "$CLAUDE_PROJECT_DIR/.claude/hooks/${DELEGATE_HOOK}"`, timeout: 10 }],
      },
    ];
    mkdirSync(path.dirname(sp), { recursive: true });
    writeFileSync(sp, `${JSON.stringify(body, null, 2)}\n`);
  }
}

// A fully "healthy install" sandbox — every check ok. Individual tests
// mutate/omit pieces of this to force specific warns.
function makeHealthySandbox() {
  const sandbox = makeBaseSandbox();
  addSpecSkill(sandbox, 'realdir');
  addMachine(sandbox);
  addCursor(sandbox, { flow: 'idle', phase: 'idle', feature: null, updated: '2026-01-01T00:00:00Z' });
  addValidateState(sandbox);
  addSkillMd(sandbox);
  addHooks(sandbox);
  addSettings(sandbox, HOOK_SCRIPTS);
  addDelegateHook(sandbox);
  addDeps(sandbox);
  sandbox.specBin = addSpecBin(sandbox);
  return sandbox;
}

// A stub `vibe-spec` binary inside the sandbox — the healthy install's seventh
// check. The spec skill's binary is NOT installed by install.sh (vibe#71
// sub-gap 4), so a sandbox without this reports a legitimate
// `warn tool.vibe-spec`; the healthy fixture carries the binary so "every check
// ok" stays a real statement. Both sides are pointed at it the same way: the
// oracle through $VIBE_SPEC_BIN (its documented override), the engine through
// opts.specBin, so neither leg reads the runner's ambient PATH.
function addSpecBin(sandbox) {
  const binDir = path.join(sandbox.dir, 'bin');
  mkdirSync(binDir, { recursive: true });
  const dest = path.join(binDir, 'vibe-spec');
  writeFileSync(dest, '#!/bin/sh\necho "vibe-spec 0.4.0"\n');
  chmodSync(dest, 0o755);
  return dest;
}

function makeHomeFixture({ skills = [], plugins = [] } = {}) {
  const home = mkTempRoot('vibe-doctor-home-');
  for (const name of skills) {
    mkdirSync(path.join(home, '.claude', 'skills', name), { recursive: true });
  }
  for (const relDir of plugins) {
    mkdirSync(path.join(home, '.claude', 'plugins', relDir), { recursive: true });
  }
  return home;
}

function runOracle(sandbox, opts = {}) {
  const specBin = 'specBin' in opts ? opts.specBin : sandbox.specBin;
  const env = { HOME: opts.home ?? '/nonexistent-home' };
  if (typeof specBin === 'string' && specBin !== '') env.VIBE_SPEC_BIN = specBin;
  return runCommand('bash', [sandbox.scriptPath], { env: { ...env, ...opts.env } });
}

function runEngine(sandbox, opts = {}) {
  const engineOpts = { ...opts.engineOpts };
  const specBin = 'specBin' in opts ? opts.specBin : sandbox.specBin;
  // An explicit specBin (string = present, undefined = absent) pins the check;
  // without a fixture the engine detects for real, exactly like the oracle.
  if ('specBin' in opts) engineOpts.specBin = specBin === undefined ? undefined : { detail: specBin };
  else if (typeof sandbox.specBin === 'string') engineOpts.specBin = { detail: sandbox.specBin };
  return runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
    home: opts.home ?? '/nonexistent-home',
    ...engineOpts,
  });
}

function cleanupAll(...items) {
  for (const item of items) {
    if (!item) continue;
    if (typeof item === 'string') rmSync(item, { recursive: true, force: true });
    else if (typeof item.cleanup === 'function') item.cleanup();
  }
}

// ---------------------------------------------------------------------------
// Happy path.
// ---------------------------------------------------------------------------

test('parity: fully healthy install — every check ok, exit 0', () => {
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture({ skills: ['superpowers', 'feature-dev'] });
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    if (JQ_PRESENT) {
      assert(!engineResult.stdout.includes('warn '), `expected an all-ok run, got:\n${engineResult.stdout}`);
    }
    assertMatch(engineResult.stdout, /^# vibe doctor — /);
  } finally {
    cleanupAll(sandbox, home);
  }
});

// ---------------------------------------------------------------------------
// tool.vibe-spec (vibe#71 sub-gap 4). The binary is NOT part of a plain
// install, so the check has to tell the truth in both directions: present when
// a probe finds it, and an explicit, non-fatal degradation message when not.
// ---------------------------------------------------------------------------

test('parity: tool.vibe-spec — a binary found through $VIBE_SPEC_BIN is reported present', () => {
  const sandbox = makeHealthySandbox();
  try {
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertIncludes(engineResult.stdout, `ok   tool.vibe-spec vibe-spec present (${sandbox.specBin})`);
  } finally {
    sandbox.cleanup();
  }
});

test('divergence pin: tool.vibe-spec — genuinely no binary on PATH reports the fallback, never fails', () => {
  const sandbox = makeHealthySandbox();
  try {
    const oracleResult = runCommand('bash', [sandbox.scriptPath], {
      env: { HOME: '/nonexistent-home', PATH: noSpecBinPath() },
      // "Genuinely absent" has to mean it: an exported $VIBE_SPEC_BIN (the
      // override spec/hooks/run-hook.sh and install.sh both document, i.e. an
      // ordinary dev/testing variable) or a $CARGO_TARGET_DIR build would reach
      // the oracle while the engine below is pinned absent.
      unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'],
    });
    const engineResult = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
      home: '/nonexistent-home',
      specBin: undefined,
    });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn tool\.vibe-spec vibe-spec not installed/);
    // The message must name the thing that DOES still work, byte-exactly.
    assertIncludes(engineResult.stdout, `bash ${sandbox.dir}/.agents/skills/spec/scripts/validate.sh`);
    assertIncludes(engineResult.stdout, './install.sh --global --build-spec-bin');
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Seam-free detection (review round 1, finding 3). The tests above pin
// opts.specBin, so detectSpecBin()/findOnPath() never runs in them — a probe
// regression there stays green. These drive the real probe on BOTH sides: the
// oracle through its documented env/PATH, the engine through the process env
// and cwd it actually reads, so the two have to agree by construction.
// ---------------------------------------------------------------------------

function withEnv(vars, fn) {
  const before = new Map();
  for (const [key, value] of Object.entries(vars)) {
    before.set(key, process.env[key]);
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  try {
    return fn();
  } finally {
    for (const [key, value] of before) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  }
}

function withCwd(dir, fn) {
  const before = process.cwd();
  process.chdir(dir);
  try {
    return fn();
  } finally {
    process.chdir(before);
  }
}

// Every seam-free case unsets CARGO_TARGET_DIR as well: a checkout build
// reachable through it would satisfy the probe before PATH does and make the
// test pass on a developer machine for the wrong reason.
function runEngineDetect(sandbox) {
  return runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, { home: '/nonexistent-home' });
}

test('parity: tool.vibe-spec — a binary found on PATH is reported present (seam-free)', () => {
  const sandbox = makeHealthySandbox();
  const farm = path.join(sandbox.dir, 'farm');
  mkdirSync(farm, { recursive: true });
  symlinkSync(sandbox.specBin, path.join(farm, 'vibe-spec'));
  const pathValue = `${farm}:/usr/bin:/bin`;
  try {
    const result = withEnv({ VIBE_SPEC_BIN: undefined, CARGO_TARGET_DIR: undefined }, () => {
      const oracleResult = runCommand('bash', [sandbox.scriptPath], {
        env: { HOME: '/nonexistent-home', PATH: pathValue },
        unsetEnv: ['VIBE_SPEC_BIN'],
      });
      const engineResult = withEnv({ PATH: pathValue }, () => runEngineDetect(sandbox));
      return { oracleResult, engineResult };
    });
    assertEqual(result.oracleResult.code, 0);
    assertEqual(result.engineResult.code, 0);
    assertEqual(result.engineResult.stdout, result.oracleResult.stdout);
    assertIncludes(result.engineResult.stdout, `ok   tool.vibe-spec vibe-spec present (${farm}/vibe-spec)`);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: tool.vibe-spec — a binary found through $VIBE_SPEC_BIN is reported present (seam-free)', () => {
  const sandbox = makeHealthySandbox();
  const pathValue = noSpecBinPath();
  try {
    const result = withEnv(
      { VIBE_SPEC_BIN: sandbox.specBin, CARGO_TARGET_DIR: undefined },
      () => {
        const oracleResult = runCommand('bash', [sandbox.scriptPath], {
          env: { HOME: '/nonexistent-home', PATH: pathValue, VIBE_SPEC_BIN: sandbox.specBin },
        });
        const engineResult = withEnv({ PATH: pathValue }, () => runEngineDetect(sandbox));
        return { oracleResult, engineResult };
      },
    );
    assertEqual(result.engineResult.stdout, result.oracleResult.stdout);
    assertIncludes(result.engineResult.stdout, `ok   tool.vibe-spec vibe-spec present (${sandbox.specBin})`);
  } finally {
    sandbox.cleanup();
  }
});

// POSIX: a zero-length PATH entry is the current directory. Bash's `command -v`
// resolves it AND prints it as `./vibe-spec`; an engine probe that skips empty
// entries reports "not installed" for a PATH the user's own shell runs.
test('parity: tool.vibe-spec — an empty PATH entry resolves to the cwd (./vibe-spec)', () => {
  const sandbox = makeHealthySandbox();
  const cwdDir = mkTempRoot('vibe-doctor-relcwd-');
  const stub = path.join(cwdDir, 'vibe-spec');
  writeFileSync(stub, '#!/bin/sh\necho "vibe-spec 0.4.0"\n');
  chmodSync(stub, 0o755);
  const pathValue = ':/usr/bin:/bin';
  try {
    const result = withEnv({ VIBE_SPEC_BIN: undefined, CARGO_TARGET_DIR: undefined }, () => {
      const oracleResult = runCommand('bash', [sandbox.scriptPath], {
        cwd: cwdDir,
        env: { HOME: '/nonexistent-home', PATH: pathValue },
        unsetEnv: ['VIBE_SPEC_BIN'],
      });
      const engineResult = withEnv({ PATH: pathValue }, () => withCwd(cwdDir, () => runEngineDetect(sandbox)));
      return { oracleResult, engineResult };
    });
    assertEqual(result.oracleResult.code, 0);
    assertEqual(result.engineResult.stdout, result.oracleResult.stdout);
    assertIncludes(result.engineResult.stdout, 'ok   tool.vibe-spec vibe-spec present (./vibe-spec)');
  } finally {
    sandbox.cleanup();
    rmSync(cwdDir, { recursive: true, force: true });
  }
});

// `[[ -x ]]` is true for a DIRECTORY, so a probe built on it alone reports an
// install that does not exist (the path cannot be run). Both sides must agree
// with the engine's regular-file test.
test('parity: tool.vibe-spec — a DIRECTORY at $VIBE_SPEC_BIN is not an install', () => {
  const sandbox = makeHealthySandbox();
  const dirAt = path.join(sandbox.dir, 'fake-bin', 'vibe-spec');
  mkdirSync(dirAt, { recursive: true });
  const pathValue = noSpecBinPath();
  try {
    const result = withEnv(
      { VIBE_SPEC_BIN: dirAt, CARGO_TARGET_DIR: undefined },
      () => {
        const oracleResult = runCommand('bash', [sandbox.scriptPath], {
          env: { HOME: '/nonexistent-home', PATH: pathValue, VIBE_SPEC_BIN: dirAt },
        });
        const engineResult = withEnv({ PATH: pathValue }, () => runEngineDetect(sandbox));
        return { oracleResult, engineResult };
      },
    );
    assertEqual(result.oracleResult.code, 0);
    assertEqual(result.engineResult.stdout, result.oracleResult.stdout);
    assertMatch(result.engineResult.stdout, /warn tool\.vibe-spec vibe-spec not installed/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: header line names the resolved root', () => {
  const sandbox = makeHealthySandbox();
  try {
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout.split('\n')[0], `# vibe doctor — ${sandbox.dir}`);
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// core.spec / core.vibe — check_link_or_dir matrix. Each case would fail on
// a shortcut (e.g. one that only ever checks fs.existsSync would not
// distinguish "broken symlink" from "absent").
// ---------------------------------------------------------------------------

for (const mode of ['realdir', 'symlink', 'broken-symlink', 'absent']) {
  test(`parity: core.spec — ${mode}`, () => {
    const sandbox = makeHealthySandbox();
    try {
      addSpecSkill(sandbox, mode); // overwrite the healthy default
      const oracleResult = runOracle(sandbox);
      const engineResult = runEngine(sandbox);
      assertEqual(engineResult.stdout, oracleResult.stdout);
      const verdict = mode === 'realdir' || mode === 'symlink' ? 'ok  ' : 'warn';
      assertMatch(engineResult.stdout, new RegExp(`\\n${verdict.trimEnd()}\\s+core\\.spec `));
    } finally {
      sandbox.cleanup();
    }
  });
}

test('parity: core.vibe absent — cascades to machine/cursor/deps all reporting missing, never throws', () => {
  const dir = mkTempRoot('vibe-doctor-novibe-');
  mkdirSync(path.join(dir, '.spec'), { recursive: true });
  const scriptsDir = path.join(dir, 'flow', 'scripts');
  mkdirSync(scriptsDir, { recursive: true });
  const scriptPath = path.join(scriptsDir, 'doctor.sh');
  copyFileSync(ORACLE_SRC, scriptPath);
  const skillsDir = path.join(dir, '.agents', 'skills');
  mkdirSync(skillsDir, { recursive: true });
  // Deliberately no .agents/skills/vibe at all.
  const vibeDir = path.join(skillsDir, 'vibe');
  try {
    const oracleResult = runCommand('bash', [scriptPath], { env: { HOME: '/nonexistent-home' } });
    const engineResult = runDoctor(dir, vibeDir, skillsDir, { home: '/nonexistent-home' });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn core\.vibe /);
    assertMatch(engineResult.stdout, /warn machine state-machine\.json missing/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// machine — missing, invalid JSON, valid.
// ---------------------------------------------------------------------------

test('parity: machine — missing state-machine.json', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.vibeDir, 'state-machine.json'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn machine state-machine\.json missing at .* — flow harness incomplete/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: machine — present but not valid JSON (jq present required for this to differ)', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH — the no-jq variant is pinned separately below');
  const sandbox = makeHealthySandbox();
  try {
    addMachine(sandbox, '{ this is not json');
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn machine state-machine\.json is present but not valid JSON/);
  } finally {
    sandbox.cleanup();
  }
});

test('divergence pin: machine — invalid JSON but jq absent still reports ok (documented oracle shortcut)', () => {
  const sandbox = makeHealthySandbox();
  try {
    addMachine(sandbox, '{ this is not json');
    const oracleResult = runCommand('bash', [sandbox.scriptPath], {
      env: { HOME: '/nonexistent-home', PATH: noJqPath() },
      // The shim carries neither jq nor vibe-spec, but the ENGINE below reads
      // this process's real environment — so its verdict is PINNED absent
      // instead of detected. Otherwise a developer (or CI) with a vibe-spec on
      // PATH, or a $CARGO_TARGET_DIR holding a checkout build, would make this
      // leg compare the shim's machine against the runner's.
      unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'],
    });
    const engineResult = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
      home: '/nonexistent-home',
      jqPresent: false,
      specBin: undefined,
    });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}machine state-machine\.json present/, 'no-jq path never validates, always ok');
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Review round 2 regressions — both introduced by round 1's loadMachine()
// rewrite, both would FAIL against the round-1 code (verified by hand
// before this fix): dropping the isRegularFile() gate lost the
// directory-at-the-path case (loadMachine() throws EISDIR, not ENOENT, so
// the "missing" branch never fired), and dropping the explicit
// null/false check lost the top-level-false case (destructuring `false`
// does not throw).
// ---------------------------------------------------------------------------

test('regression pin: machine — a DIRECTORY at state-machine.json\'s path reports missing, not invalid JSON', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.vibeDir, 'state-machine.json'), { force: true });
    mkdirSync(path.join(sandbox.vibeDir, 'state-machine.json'), { recursive: true }); // a directory, not a file
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(oracleResult.stdout, /warn machine state-machine\.json missing at .* — flow harness incomplete/, 'oracle sanity');
    assertMatch(engineResult.stdout, /warn machine state-machine\.json missing at .* — flow harness incomplete/);
  } finally {
    sandbox.cleanup();
  }
});

test('regression pin: machine — a top-level `false` document reports not valid JSON, jq present', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    addMachine(sandbox, 'false\n');
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(oracleResult.stdout, /warn machine state-machine\.json is present but not valid JSON/, 'oracle sanity');
    assertMatch(engineResult.stdout, /warn machine state-machine\.json is present but not valid JSON/);
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// cursor — absent, invalid, missing/non-executable validate-state.sh,
// valid with various flow/phase/feature shapes.
// ---------------------------------------------------------------------------

test('parity: cursor — absent cursor is idle, ok', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.vibeDir, 'state.json'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}cursor no flow cursor \(idle\)/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: cursor — invalid (unparseable) JSON, jq present', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    addCursor(sandbox, '{ not json at all');
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn cursor flow cursor present but invalid/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: cursor — missing validate-state.sh degrades to invalid, jq present', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.vibeDir, 'scripts', 'validate-state.sh'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn cursor flow cursor present but invalid/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: cursor — non-executable validate-state.sh degrades to invalid, jq present', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    addValidateState(sandbox, { executable: false });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn cursor flow cursor present but invalid/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: cursor — valid, with a feature set', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    addCursor(sandbox, { flow: 'feature', phase: 'impl', feature: 'widget', updated: '2026-01-01T00:00:00Z' });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}cursor flow cursor valid \(feature\.impl feature=widget\)/);
  } finally {
    sandbox.cleanup();
  }
});

test('divergence pin: cursor — present without jq is unverified-ok, never runs validate-state.sh', () => {
  const sandbox = makeHealthySandbox();
  try {
    addCursor(sandbox, '{ not even json'); // would be invalid if validated
    const oracleResult = runCommand('bash', [sandbox.scriptPath], {
      env: { HOME: '/nonexistent-home', PATH: noJqPath() },
      // The shim carries neither jq nor vibe-spec, but the ENGINE below reads
      // this process's real environment — so its verdict is PINNED absent
      // instead of detected. Otherwise a developer (or CI) with a vibe-spec on
      // PATH, or a $CARGO_TARGET_DIR holding a checkout build, would make this
      // leg compare the shim's machine against the runner's.
      unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'],
    });
    const engineResult = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
      home: '/nonexistent-home',
      jqPresent: false,
      specBin: undefined,
    });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}cursor flow cursor present \(unverified/);
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Claude adapter wiring — missing hook scripts, settings.json present but
// not wiring one, settings.json entirely absent (both sub-cases).
// ---------------------------------------------------------------------------

test('parity: adapter — a missing hook script warns for that script only', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.dir, '.claude', 'hooks', 'stop-gate.sh'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn adapter\.script\.stop-gate\.sh/);
    assertMatch(engineResult.stdout, /ok {3}adapter\.script\.session-start-doctrine\.sh/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: adapter — settings.json present but missing one hook name (issue #12 gap)', () => {
  const sandbox = makeHealthySandbox();
  try {
    addSettings(sandbox, HOOK_SCRIPTS.filter((n) => n !== 'pre-tool-use-guard.sh'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn adapter\.activation hooks present but NOT wired.*pre-tool-use-guard\.sh/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: adapter — settings.json present but missing TWO hook names joins with a single space (review round 1, Finding 4)', () => {
  // A single-missing-hook fixture cannot discriminate `join(' ')` (matches
  // bash's `${_unwired[*]}`) from a mutated `join(', ')` — both produce the
  // same one-element string. Two missing names make them diverge.
  const sandbox = makeHealthySandbox();
  try {
    addSettings(sandbox, HOOK_SCRIPTS.filter((n) => n !== 'pre-tool-use-guard.sh' && n !== 'stop-gate.sh'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /warn adapter\.activation hooks present but NOT wired in \.claude\/settings\.json \(issue #12 gap: pre-tool-use-guard\.sh stop-gate\.sh\) — re-run install\.sh/,
    );
    assert(!engineResult.stdout.includes('pre-tool-use-guard.sh, stop-gate.sh'), 'must join with a single space, not a comma');
  } finally {
    sandbox.cleanup();
  }
});

test('parity: adapter — settings.json absent, all scripts present', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.dir, '.claude', 'settings.json'));
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn adapter\.activation \.claude\/settings\.json absent — hooks not activated/);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: adapter — settings.json absent AND scripts missing', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /warn adapter\.activation \.claude\/settings\.json absent and hook scripts missing/,
    );
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// instruction.coverage — three carriers, independently and combined.
// ---------------------------------------------------------------------------

// Task 4.3 — adapter.delegate-returned. The plan names the check
// `adapter.subagent-stop`; the carrier chosen in Task 4.1 is PostToolUse
// (matcher Agent|Task), so the id names the engine command instead.
const HOSTS_WITHOUT_HOOK = ['opencode', 'codex', 'droid'];

function delegateLines(stdout) {
  return stdout.split('\n').filter((l) => l.includes('adapter.delegate-returned'));
}

test('Task 4.3: adapter.delegate-returned ok when script present and wired, and matches the oracle', () => {
  const sandbox = makeHealthySandbox();
  try {
    const e = runEngine(sandbox);
    const o = runOracle(sandbox);
    assertEqual(e.code, 0);
    const lines = delegateLines(e.stdout);
    assertEqual(lines[0], 'ok   adapter.delegate-returned PostToolUse Agent|Task wired in .claude/settings.json');
    assertEqual(lines.length, 4);
    for (const h of HOSTS_WITHOUT_HOOK) {
      assert(
        lines.includes(`info adapter.delegate-returned.${h} skipped (no equivalent hook)`),
        `missing skipped line for ${h}:\n${lines.join('\n')}`,
      );
    }
    assertEqual(e.stdout, o.stdout);
  } finally {
    cleanupAll(sandbox);
  }
});

test('Task 4.3: adapter.delegate-returned warns when the script is present but not wired', () => {
  const sandbox = makeBaseSandbox();
  addSpecSkill(sandbox, 'realdir');
  addHooks(sandbox);
  addSettings(sandbox, HOOK_SCRIPTS);
  addDelegateHook(sandbox, { script: true, wired: false });
  try {
    const e = runEngine(sandbox);
    const o = runOracle(sandbox);
    assertEqual(e.code, 0);
    assertEqual(
      delegateLines(e.stdout)[0],
      'warn adapter.delegate-returned hook present but NOT wired in .claude/settings.json (PostToolUse Agent|Task) — re-run install.sh',
    );
    assertEqual(e.stdout, o.stdout);
  } finally {
    cleanupAll(sandbox);
  }
});

test('Task 4.3: adapter.delegate-returned warns re-run install.sh when the script is absent', () => {
  const sandbox = makeBaseSandbox();
  addSpecSkill(sandbox, 'realdir');
  addHooks(sandbox);
  addSettings(sandbox, HOOK_SCRIPTS);
  try {
    const e = runEngine(sandbox);
    const o = runOracle(sandbox);
    assertEqual(e.code, 0);
    assertEqual(
      delegateLines(e.stdout)[0],
      'warn adapter.delegate-returned .claude/hooks/delegate-returned.sh missing — re-run install.sh',
    );
    assertEqual(e.stdout, o.stdout);
  } finally {
    cleanupAll(sandbox);
  }
});

test('Task 4.3: host lines are informational, never warn or fail', () => {
  const sandbox = makeBaseSandbox();
  try {
    const e = runEngine(sandbox);
    assertEqual(e.code, 0);
    for (const h of HOSTS_WITHOUT_HOOK) {
      const line = delegateLines(e.stdout).find((l) => l.includes(`.${h} `));
      assertEqual(line, `info adapter.delegate-returned.${h} skipped (no equivalent hook)`);
    }
  } finally {
    cleanupAll(sandbox);
  }
});

test('parity: instruction.coverage — no carriers at all warns', () => {
  const sandbox = makeHealthySandbox();
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn instruction\.coverage no doctrine coverage/);
    // #156: the advice must name an installer form that exists today.
    // `install.sh` is a release bootstrapper and rejects `--local`/`--global`
    // (exit 1); `vibe install (--local or --global)` is the live command.
    assertIncludes(
      engineResult.stdout,
      'run vibe install (--local or --global) / setup.apply',
    );
  } finally {
    sandbox.cleanup();
  }
});

test('parity: instruction.coverage — doctrine block only', () => {
  const sandbox = makeHealthySandbox();
  try {
    addSkillMd(sandbox, ['<!-- vibe:doctrine -->', 'text', '<!-- /vibe:doctrine -->', ''].join('\n'));
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}instruction\.coverage doctrine reaches the agent via: doctrine block$/m);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: instruction.coverage — SessionStart wired only (no doctrine block, settings present)', () => {
  const sandbox = makeHealthySandbox();
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    // addSettings already wired session-start-doctrine.sh via the healthy default.
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /ok {3}instruction\.coverage doctrine reaches the agent via: SessionStart hook$/m,
    );
  } finally {
    sandbox.cleanup();
  }
});

test('parity: instruction.coverage — per-user plugin only, discovered via a case-insensitive nested plugin.json', () => {
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-plugin-');
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    const pluginDir = path.join(home, '.claude', 'plugins', 'someorg', 'VIBE-plugin');
    mkdirSync(pluginDir, { recursive: true });
    writeFileSync(path.join(pluginDir, 'plugin.json'), '{}\n');

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}instruction\.coverage doctrine reaches the agent via: per-user plugin$/m);
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
  }
});

test('parity: instruction.coverage — all three carriers combine in the listed order', () => {
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-allcarriers-');
  try {
    const pluginDir = path.join(home, '.claude', 'plugins', 'vibe-plugin');
    mkdirSync(pluginDir, { recursive: true });
    writeFileSync(path.join(pluginDir, 'plugin.json'), '{}\n');

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /doctrine reaches the agent via: doctrine block, SessionStart hook, per-user plugin$/m,
    );
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
  }
});

// maxdepth boundary for findPluginJson (review round 1, Finding 5) — the
// deps side already pins this (below, "six levels deep... maxdepth 5");
// this makes instruction.coverage's own -maxdepth 6 symmetric: exactly at
// the boundary (found) vs one level past it (not found). A mutation from 6
// to 4 (or any off-by-one) fails one of this pair.
test('parity: instruction.coverage — plugin.json exactly at the maxdepth-6 boundary is found', () => {
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-plugin-depth6-');
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    // pluginsDir(level0)/a/b/c/d/e(level5)/plugin.json -> entry at level 6.
    const deepDir = path.join(home, '.claude', 'plugins', 'a', 'b', 'c', 'd', 'vibe-e');
    mkdirSync(deepDir, { recursive: true });
    writeFileSync(path.join(deepDir, 'plugin.json'), '{}\n');

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(oracleResult.stdout, /doctrine reaches the agent via: .*per-user plugin/, 'oracle sanity: found at the boundary');
    assertMatch(engineResult.stdout, /doctrine reaches the agent via: .*per-user plugin/);
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
  }
});

test('parity: instruction.coverage — plugin.json one level past maxdepth 6 is NOT found', () => {
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-plugin-depth7-');
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    // One directory deeper than the boundary test above -> entry at level 7.
    const deepDir = path.join(home, '.claude', 'plugins', 'a', 'b', 'c', 'd', 'e', 'vibe-f');
    mkdirSync(deepDir, { recursive: true });
    writeFileSync(path.join(deepDir, 'plugin.json'), '{}\n');

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn instruction\.coverage no doctrine coverage/);
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
  }
});

// Symlinked $HOME/.claude/plugins (review round 1, Finding 1): find's
// default -P never follows a symlinked STARTING POINT, so nothing inside it
// is ever seen; a shortcut using a plain recursive readdir would wrongly
// find matches through the symlink.
test('parity: instruction.coverage — a symlinked $HOME/.claude/plugins is never descended into', () => {
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-pluginsymlink-');
  const realPlugins = mkTempRoot('vibe-doctor-realplugins-');
  try {
    addSkillMd(sandbox, '# vibe skill\n\nno doctrine marker here\n');
    rmSync(path.join(sandbox.dir, '.claude'), { recursive: true, force: true });
    const pluginDir = path.join(realPlugins, 'vibe-plugin');
    mkdirSync(pluginDir, { recursive: true });
    writeFileSync(path.join(pluginDir, 'plugin.json'), '{}\n');
    mkdirSync(path.join(home, '.claude'), { recursive: true });
    symlinkSync(realPlugins, path.join(home, '.claude', 'plugins'));

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn instruction\.coverage no doctrine coverage/, 'a symlinked plugins dir must not be traversed');
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
    rmSync(realPlugins, { recursive: true, force: true });
  }
});

test('parity: deps — a dependency reachable only through a symlinked $HOME/.claude/plugins is NOT found', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = mkTempRoot('vibe-doctor-home-depsymlink-');
  const realPlugins = mkTempRoot('vibe-doctor-realplugins-deps-');
  try {
    mkdirSync(path.join(realPlugins, 'superpowers'), { recursive: true });
    mkdirSync(path.join(home, '.claude'), { recursive: true });
    symlinkSync(realPlugins, path.join(home, '.claude', 'plugins'));

    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn dep\.superpowers skill-collection 'superpowers' not found/);
  } finally {
    sandbox.cleanup();
    rmSync(home, { recursive: true, force: true });
    rmSync(realPlugins, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// deps.manifest + per-dep presence.
// ---------------------------------------------------------------------------

test('parity: deps.manifest — missing deps.json', () => {
  const sandbox = makeHealthySandbox();
  try {
    rmSync(path.join(sandbox.vibeDir, 'reference'), { recursive: true, force: true });
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn deps\.manifest deps\.json missing at /);
  } finally {
    sandbox.cleanup();
  }
});

test('parity: deps.manifest — invalid JSON, jq present', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  try {
    addDeps(sandbox, '{ not json');
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn deps\.manifest deps\.json is not valid JSON/);
  } finally {
    sandbox.cleanup();
  }
});

test('divergence pin: deps.manifest — jq absent warns "unavailable", never reads the list', () => {
  const sandbox = makeHealthySandbox();
  try {
    const oracleResult = runCommand('bash', [sandbox.scriptPath], {
      env: { HOME: '/nonexistent-home', PATH: noJqPath() },
      // The shim carries neither jq nor vibe-spec, but the ENGINE below reads
      // this process's real environment — so its verdict is PINNED absent
      // instead of detected. Otherwise a developer (or CI) with a vibe-spec on
      // PATH, or a $CARGO_TARGET_DIR holding a checkout build, would make this
      // leg compare the shim's machine against the runner's.
      unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'],
    });
    const engineResult = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
      home: '/nonexistent-home',
      jqPresent: false,
      specBin: undefined,
    });
    assertEqual(oracleResult.code, 0);
    assertEqual(engineResult.code, 0);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn deps\.manifest deps\.json present but jq unavailable/);
    assert(!engineResult.stdout.includes('dep.superpowers'), 'no per-dep lines when jq is unavailable');
  } finally {
    sandbox.cleanup();
  }
});

test('parity: deps — a dependency present via $HOME/.claude/skills/<name>', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture({ skills: ['superpowers'] });
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}dep\.superpowers skill-collection 'superpowers' present on disk/);
    assertMatch(engineResult.stdout, /warn dep\.feature-dev subagent-collection 'feature-dev' not found/);
  } finally {
    cleanupAll(sandbox, home);
  }
});

test('parity: deps — a dependency present via a case-insensitive nested match under $HOME/.claude/plugins', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture({ plugins: [path.join('vendor', 'sub', 'SUPERPOWERS')] });
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /ok {3}dep\.superpowers skill-collection 'superpowers' present on disk/);
  } finally {
    cleanupAll(sandbox, home);
  }
});

test('parity: deps — absent dependency reports the manifest degrade text verbatim', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture();
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /warn dep\.feature-dev subagent-collection 'feature-dev' not found — degrade: the orchestrator performs the explore \/ architect \/ review step inline/,
    );
  } finally {
    cleanupAll(sandbox, home);
  }
});

// The "six levels deep, not found" test below alone cannot discriminate
// maxDepth=5 from a mutated maxDepth=3 (or 1, or 0) — anything smaller than
// 6 also reports "not found" for that fixture. Pin the OTHER edge too: a
// dependency exactly at the maxdepth-5 boundary must still be found. Only
// the pair together pins 5 exactly (review round 2, folded-in finding —
// symmetric with findPluginJson's own boundary pair from round 1).
test('parity: deps — a dependency exactly five levels deep IS found (maxdepth boundary)', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture({ plugins: [path.join('a', 'b', 'c', 'd', 'superpowers')] });
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(oracleResult.stdout, /ok {3}dep\.superpowers skill-collection 'superpowers' present on disk/, 'oracle sanity: found at the boundary');
    assertMatch(engineResult.stdout, /ok {3}dep\.superpowers skill-collection 'superpowers' present on disk/);
  } finally {
    cleanupAll(sandbox, home);
  }
});

test('parity: deps — a dependency six levels deep under $HOME\\/.claude\\/plugins is NOT found (maxdepth 5)', () => {
  if (!JQ_PRESENT) skip('requires jq on PATH');
  const sandbox = makeHealthySandbox();
  const home = makeHomeFixture({ plugins: [path.join('a', 'b', 'c', 'd', 'e', 'superpowers')] });
  try {
    const oracleResult = runOracle(sandbox, { home });
    const engineResult = runEngine(sandbox, { home });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(engineResult.stdout, /warn dep\.superpowers skill-collection 'superpowers' not found/);
  } finally {
    cleanupAll(sandbox, home);
  }
});

// ---------------------------------------------------------------------------
// tool.jq — reflects whatever this machine's ambient PATH actually has.
// ---------------------------------------------------------------------------

test('parity: tool.jq reflects ambient jq presence', () => {
  const sandbox = makeHealthySandbox();
  try {
    const oracleResult = runOracle(sandbox);
    const engineResult = runEngine(sandbox);
    assertEqual(engineResult.stdout, oracleResult.stdout);
    if (JQ_PRESENT) {
      assertMatch(engineResult.stdout, /ok {3}tool\.jq jq present \(/);
    } else {
      assertMatch(engineResult.stdout, /warn tool\.jq jq not installed/);
    }
  } finally {
    sandbox.cleanup();
  }
});

test('divergence pin: tool.jq — genuinely no jq on PATH', () => {
  const sandbox = makeHealthySandbox();
  try {
    const oracleResult = runCommand('bash', [sandbox.scriptPath], {
      env: { HOME: '/nonexistent-home', PATH: noJqPath() },
      // The shim carries neither jq nor vibe-spec, but the ENGINE below reads
      // this process's real environment — so its verdict is PINNED absent
      // instead of detected. Otherwise a developer (or CI) with a vibe-spec on
      // PATH, or a $CARGO_TARGET_DIR holding a checkout build, would make this
      // leg compare the shim's machine against the runner's.
      unsetEnv: ['VIBE_SPEC_BIN', 'CARGO_TARGET_DIR'],
    });
    const engineResult = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir, {
      home: '/nonexistent-home',
      jqPresent: false,
      specBin: undefined,
    });
    assertEqual(engineResult.stdout, oracleResult.stdout);
    assertMatch(
      engineResult.stdout,
      /warn tool\.jq jq not installed \(recommended, not required\) — set-state writes the cursor via printf, the guard extracts paths via sed, state reads degrade to idle; cursor \+ manifest checks unverified/,
    );
  } finally {
    sandbox.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Never-throws contract for malformed argument shapes (review lesson from
// js-core/4 & /5).
// ---------------------------------------------------------------------------

test('runDoctor never throws: root is undefined', () => {
  const sandbox = makeHealthySandbox();
  try {
    let threw = false;
    let result;
    try {
      result = runDoctor(undefined, sandbox.vibeDir, sandbox.skillsDir, { home: '/nonexistent-home' });
    } catch {
      threw = true;
    }
    assert(!threw, 'runDoctor must not throw when root is undefined');
    assertEqual(result.code, 0);
  } finally {
    sandbox.cleanup();
  }
});

test('runDoctor never throws: vibeDir is null', () => {
  const sandbox = makeHealthySandbox();
  try {
    let threw = false;
    let result;
    try {
      result = runDoctor(sandbox.dir, null, sandbox.skillsDir, { home: '/nonexistent-home' });
    } catch {
      threw = true;
    }
    assert(!threw, 'runDoctor must not throw when vibeDir is null');
    assertEqual(result.code, 0);
    assertMatch(result.stdout, /warn core\.vibe null is absent/);
  } finally {
    sandbox.cleanup();
  }
});

test('runDoctor never throws: skillsDir is a number', () => {
  const sandbox = makeHealthySandbox();
  try {
    let threw = false;
    let result;
    try {
      result = runDoctor(sandbox.dir, sandbox.vibeDir, 42, { home: '/nonexistent-home' });
    } catch {
      threw = true;
    }
    assert(!threw, 'runDoctor must not throw when skillsDir is a number');
    assertEqual(result.code, 0);
  } finally {
    sandbox.cleanup();
  }
});

test('runDoctor never throws: opts is undefined', () => {
  const sandbox = makeHealthySandbox();
  try {
    let threw = false;
    let result;
    try {
      result = runDoctor(sandbox.dir, sandbox.vibeDir, sandbox.skillsDir);
    } catch {
      threw = true;
    }
    assert(!threw, 'runDoctor must not throw when opts is omitted');
    assertEqual(result.code, 0);
  } finally {
    sandbox.cleanup();
  }
});

test('runDoctor never throws: everything malformed at once (kitchen sink), still exit 0', () => {
  let threw = false;
  let result;
  try {
    result = runDoctor(123, [], { not: 'a string' }, { home: 456, jqPresent: 'not-a-boolean' });
  } catch {
    threw = true;
  }
  assert(!threw, 'runDoctor must not throw on a pile of malformed arguments');
  assertEqual(result.code, 0);
  assertEqual(typeof result.stdout, 'string');
});

// ---------------------------------------------------------------------------
// CLI end-to-end wiring on a fresh non-git install-layout fixture (same
// pattern as orders.test.mjs / doctrine.test.mjs / state.test.mjs).
// ---------------------------------------------------------------------------

test('CLI: `vibe doctor` on a fresh non-git install-layout fixture exits 0 and reports the install', () => {
  const installRoot = mkTempRoot('vibe-doctor-cli-fresh-');
  const vibeDir = path.join(installRoot, '.agents', 'skills', 'vibe');
  const engineDir = path.join(vibeDir, 'engine');
  mkdirSync(vibeDir, { recursive: true });
  cpSync(path.join(REPO_ROOT, 'flow', 'engine'), engineDir, {
    recursive: true,
    filter: (src) => !src.includes(`${path.sep}tests${path.sep}`) && !src.endsWith(`${path.sep}tests`),
  });
  copyFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), path.join(vibeDir, 'SKILL.md'));
  copyFileSync(path.join(REPO_ROOT, 'flow', 'state-machine.json'), path.join(vibeDir, 'state-machine.json'));
  // Deliberately no state.json, no .claude/, no reference/deps.json, no
  // .agents/skills/spec — the "stranger eval" shape: absence must degrade
  // to warns/idle-ok, never a crash.

  const unrelatedCwd = mkTempRoot('vibe-doctor-cli-fresh-cwd-');
  const prevEnv = process.env.CLAUDE_PROJECT_DIR;
  delete process.env.CLAUDE_PROJECT_DIR;

  try {
    const result = runCommand(process.execPath, [path.join(engineDir, 'cli.mjs'), 'doctor'], {
      cwd: unrelatedCwd,
      env: { HOME: '/nonexistent-home' },
    });
    assertEqual(result.code, 0, `stderr: ${result.stderr}`);
    assertMatch(result.stdout, new RegExp(`^# vibe doctor — ${installRoot.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\n`));
    assertMatch(result.stdout, /ok {3}cursor no flow cursor \(idle\)/);
    assertMatch(result.stdout, /warn deps\.manifest deps\.json missing at /);
  } finally {
    rmSync(installRoot, { recursive: true, force: true });
    rmSync(unrelatedCwd, { recursive: true, force: true });
    if (prevEnv !== undefined) process.env.CLAUDE_PROJECT_DIR = prevEnv;
  }
});

test('CLI: `vibe doctor` with CLAUDE_PROJECT_DIR set to this repo matches the real oracle end-to-end', () => {
  const prevEnv = process.env.CLAUDE_PROJECT_DIR;
  process.env.CLAUDE_PROJECT_DIR = REPO_ROOT;
  try {
    const oracleResult = runCommand('bash', [ORACLE_SRC], { cwd: REPO_ROOT, env: { CLAUDE_PROJECT_DIR: REPO_ROOT } });
    const engineResult = runCommand(process.execPath, [path.join(REPO_ROOT, 'flow', 'engine', 'cli.mjs'), 'doctor'], {
      cwd: REPO_ROOT,
      env: { CLAUDE_PROJECT_DIR: REPO_ROOT },
    });
    assertEqual(engineResult.code, 0, `stderr: ${engineResult.stderr}`);
    assertEqual(engineResult.stdout, oracleResult.stdout);
  } finally {
    if (prevEnv === undefined) delete process.env.CLAUDE_PROJECT_DIR;
    else process.env.CLAUDE_PROJECT_DIR = prevEnv;
  }
});

// Review round 1, Finding 3 — the actual bug: an ordinary vendored install
// (<installRoot>/.agents/skills/vibe/engine) run under a MISMATCHED
// CLAUDE_PROJECT_DIR (pointing at a different project). Before the
// rootForReport() fix, resolveRoot(opts) would win and every root-based
// line (the header, .claude/hooks/**, .claude/settings.json) would be
// computed against the wrong tree while core.spec/core.vibe/machine/cursor/
// deps (vibeDir/skillsDir-based) stayed correct — an internally
// inconsistent report. Pinned here so a regression back to bare
// resolveRoot(opts) fails loudly.
test('CLI: a vendored install ignores a mismatched CLAUDE_PROJECT_DIR for the root-based report lines', () => {
  const installRoot = mkTempRoot('vibe-doctor-cli-vendored-');
  const vibeDir = path.join(installRoot, '.agents', 'skills', 'vibe');
  const engineDir = path.join(vibeDir, 'engine');
  mkdirSync(vibeDir, { recursive: true });
  cpSync(path.join(REPO_ROOT, 'flow', 'engine'), engineDir, {
    recursive: true,
    filter: (src) => !src.includes(`${path.sep}tests${path.sep}`) && !src.endsWith(`${path.sep}tests`),
  });
  copyFileSync(path.join(REPO_ROOT, 'flow', 'SKILL.md'), path.join(vibeDir, 'SKILL.md'));
  copyFileSync(path.join(REPO_ROOT, 'flow', 'state-machine.json'), path.join(vibeDir, 'state-machine.json'));
  mkdirSync(path.join(installRoot, '.agents', 'skills', 'spec'), { recursive: true });

  const otherProject = mkTempRoot('vibe-doctor-cli-otherproject-');
  const unrelatedCwd = mkTempRoot('vibe-doctor-cli-vendored-cwd-');
  const prevEnv = process.env.CLAUDE_PROJECT_DIR;

  try {
    const result = runCommand(process.execPath, [path.join(engineDir, 'cli.mjs'), 'doctor'], {
      cwd: unrelatedCwd,
      env: { HOME: '/nonexistent-home', CLAUDE_PROJECT_DIR: otherProject },
    });
    assertEqual(result.code, 0, `stderr: ${result.stderr}`);
    assertMatch(
      result.stdout,
      new RegExp(`^# vibe doctor — ${installRoot.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\n`),
      'header must report the vendored install root, not CLAUDE_PROJECT_DIR',
    );
    assert(!result.stdout.includes(otherProject), 'must never leak the mismatched CLAUDE_PROJECT_DIR into the report');
  } finally {
    rmSync(installRoot, { recursive: true, force: true });
    rmSync(otherProject, { recursive: true, force: true });
    rmSync(unrelatedCwd, { recursive: true, force: true });
    if (prevEnv !== undefined) process.env.CLAUDE_PROJECT_DIR = prevEnv;
    else delete process.env.CLAUDE_PROJECT_DIR;
  }
});

// Review round 1, Finding 7 — pin the (accepted, per the coordinator's
// ruling on concern 1) silent ignoring of doctor.sh's `[<repo-root>]`
// positional override: today's resolvers have no opts.root leg, so an
// explicit CLI argument cannot be honoured without re-deriving the
// `.agents/skills/vibe` join. Documented here as intended behaviour, not
// left silent.
// CONTRACT CHANGED (review): a positional root used to be SILENTLY IGNORED, and
// this test pinned that. doctor.sh takes `doctor.sh [<repo-root>]`, so
// `vibe doctor /some/other/root` printed a clean report about the self-located
// tree and exited 0 — an answer that looked like it was about the path given.
// The port still does not SUPPORT the argument (that would mean re-deriving the
// `.agents/skills/vibe` join, which root.mjs owns); it refuses it instead. The
// no-report half of the old assertion is what carried the value, and it is kept.
test('CLI: a positional root argument is REFUSED, never answered for a different tree', () => {
  const prevEnv = process.env.CLAUDE_PROJECT_DIR;
  delete process.env.CLAUDE_PROJECT_DIR;
  try {
    const result = runCommand(process.execPath, [path.join(REPO_ROOT, 'flow', 'engine', 'cli.mjs'), 'doctor', '/some/other/root'], {
      cwd: REPO_ROOT,
    });
    assertEqual(result.code, 1, `stderr: ${result.stderr}`);
    assertEqual(result.stdout, '', 'a refusal prints no report at all');
    assertIncludes(result.stderr, 'takes no arguments');
    assert(!result.stdout.includes('/some/other/root'), 'the positional argument must not appear in a report');
  } finally {
    if (prevEnv !== undefined) process.env.CLAUDE_PROJECT_DIR = prevEnv;
  }
});


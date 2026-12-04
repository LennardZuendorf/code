// vibe-spec: literal-file
// engine/tests/dispatch.test.mjs — engine/commands/dispatch.mjs (conductor-role
// Task 2.4). The verb prints the subagent prompt for the current state:
// `orders:` (verbatim), `model:` and `write surface:`.

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { copyFileSync, readFileSync } from 'node:fs';
import { test, assert, assertEqual, assertIncludes, makeHookSandbox, runCommand } from './run.mjs';
import { runDispatch } from '../commands/dispatch.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const STAMP = '2026-01-01T00:00:00Z';
// Shared with crates/vibe-flow/tests/cli.rs (conductor-role Task 2.5): one set
// of golden bytes, read by both suites.
const FIXTURES = path.join(REPO_ROOT, 'crates', 'vibe-flow', 'tests', 'fixtures', 'conductor');
const fixture = (name) => readFileSync(path.join(FIXTURES, name), 'utf8');

// state -> [feature, tier, write surface with <feature> interpolated]
const GOLDEN = {
  'setup.apply': [null, 'none', '.agents/**, CLAUDE.md#active-rules, AGENTS.md#active-rules, docs/spec/lessons.md, docs/spec/product.md, docs/spec/tech.md, docs/spec/design.md, docs/spec/plan.md'],
  'strategy.brainstorm': [null, 'sonnet', 'none'],
  'strategy.spec': [null, 'sonnet', 'docs/spec/product.md, docs/spec/tech.md, docs/spec/design.md, docs/spec/plan.md, docs/spec/lessons.md'],
  'feature.design': ['widget', 'opus', 'docs/superpowers/specs/*-widget-design.md, docs/spec/questions/tension-*.md'],
  'feature.plan': ['widget', 'sonnet', 'docs/superpowers/plans/*-widget.md'],
  'feature.impl': ['widget', 'sonnet', 'src/**, tests/**'],
  'feature.verify': ['widget', 'opus', '.vibe/run/flow/evidence/feature-widget.md, evidence: review notes'],
  'feature.compound': ['widget', 'opus', 'docs/spec/lessons.md, docs/spec/tech.md, CLAUDE.md#active-rules, AGENTS.md#active-rules, AGENTS.md#lessons'],
  'quick.triage': [null, 'opus', 'none'],
  'quick.fix': [null, 'sonnet', 'src/**, docs/spec/quick/<slug>.md'],
  'quick.verify': [null, 'opus', '.vibe/run/flow/evidence/quick.md, docs/spec/lessons.md, AGENTS.md#lessons'],
};

function sandboxFor(state, feature) {
  const [flow, phase] = state === 'idle' ? ['idle', 'idle'] : state.split('.');
  return makeHookSandbox({ cursor: { flow, phase, feature, updated: STAMP } });
}

function dispatchOf(sb) {
  const result = runDispatch(sb.vibeDir, sb.skillsDir, { root: sb.dir });
  assertEqual(result.code, 0, 'dispatch always exits 0');
  return result.stdout;
}


for (const [state, [feature, tier, writes]] of Object.entries(GOLDEN)) {
  test(`conductor/2.4: dispatch golden for ${state}`, () => {
    const sb = sandboxFor(state, feature);
    try {
      const out = dispatchOf(sb);
      const lines = out.split('\n');
      assertEqual(lines[0], 'orders:');
      assertEqual(lines[lines.length - 3], `model: ${tier}`);
      assertEqual(lines[lines.length - 2], `write surface: ${writes}`);
      assertEqual(lines[lines.length - 1], '');
      assertEqual(lines.length, 5, 'one orders line between the labels');
      assertEqual(out, fixture(`dispatch-${state}.txt`), 'shared golden');
    } finally {
      sb.cleanup();
    }
  });
}

test('conductor/2.4: idle and delegate-less states print "no delegate for <state>" and exit 0', () => {
  for (const state of ['idle', 'setup.detect']) {
    const sb = sandboxFor(state, null);
    try {
      assertEqual(dispatchOf(sb), `no delegate for ${state}\n`);
      assertEqual(dispatchOf(sb), fixture(`dispatch-${state}.txt`), 'shared golden');
    } finally {
      sb.cleanup();
    }
  }
});

test('conductor/2.4: <feature> interpolates into the orders and the write surface', () => {
  const sb = sandboxFor('feature.design', 'widget');
  try {
    const out = dispatchOf(sb);
    assertIncludes(out, 'topic=widget');
    assert(!out.includes('<feature>'), 'no unresolved <feature> placeholder');
  } finally {
    sb.cleanup();
  }
});

test('conductor/2.4: the orders section is byte-equal to orders.sh for every delegating state (single source)', () => {
  for (const [state, [feature]] of Object.entries(GOLDEN)) {
    const sb = sandboxFor(state, feature);
    try {
      // The script self-locates, so run a copy inside the sandbox: it then
      // reads the sandbox cursor and SKILL.md, never the live ones.
      copyFileSync(path.join(REPO_ROOT, 'flow', 'scripts', 'orders.sh'), path.join(sb.scriptsDir, 'orders.sh'));
      copyFileSync(path.join(REPO_ROOT, 'flow', 'scripts', 'runtime-state.sh'), path.join(sb.scriptsDir, 'runtime-state.sh'));
      const want = runCommand('bash', [path.join(sb.scriptsDir, 'orders.sh')], { cwd: sb.dir }).stdout;
      assertEqual(dispatchOf(sb).split('\n')[1], want.replace(/\n$/, ''), `orders drifted for ${state}`);
    } finally {
      sb.cleanup();
    }
  }
});

test('conductor/2.4: dispatch never invents a confirm token', () => {
  for (const [state, [feature]] of Object.entries(GOLDEN)) {
    const sb = sandboxFor(state, feature);
    try {
      const out = dispatchOf(sb);
      const orders = out.split('\n')[1];
      const rest = out.split('\n').slice(2).join('\n');
      assert(!rest.includes('confirm'), `${state}: confirm outside the orders`);
      assertEqual(out.split('confirm').length, orders.split('confirm').length, `${state}: confirm count differs from the orders`);
    } finally {
      sb.cleanup();
    }
  }
});

test('conductor/2.4: the CLI verb runs and exits 0', () => {
  const result = runCommand('node', [path.join(REPO_ROOT, 'flow', 'engine', 'cli.mjs'), 'dispatch'], { cwd: REPO_ROOT });
  assertEqual(result.code, 0);
  assert(result.stdout.startsWith('orders:\n') || result.stdout.startsWith('no delegate for'), result.stdout);
});

// vibe-spec: literal-file
// engine/tests/status.test.mjs — engine/commands/status.mjs (conductor-role
// Task 2.3). A golden `key: value` block per state in the real machine, plus
// the absent / invalid cursor, artifact and evidence cases.

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { mkdirSync, writeFileSync, rmSync, readFileSync } from 'node:fs';
import { test, assert, assertEqual, assertIncludes, makeHookSandbox, runCommand } from './run.mjs';
import { runStatus } from '../commands/status.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const STAMP = '2026-01-01T00:00:00Z';
// Shared with crates/vibe-flow/tests/cli.rs (conductor-role Task 2.5): one set
// of golden bytes, read by both suites.
const FIXTURES = path.join(REPO_ROOT, 'crates', 'vibe-flow', 'tests', 'fixtures', 'conductor');
const fixture = (name) => readFileSync(path.join(FIXTURES, name), 'utf8');

// state -> [feature, next, delegate, tier, artifact]; evidence is `none` in a
// fresh sandbox for every state.
const GOLDEN = {
  idle: [null, 'setup.detect,strategy.brainstorm,feature.design,quick.triage', 'none', 'none', 'n/a'],
  'setup.detect': [null, 'setup.apply,idle', 'none', 'none', 'n/a'],
  'setup.apply': [null, 'idle', 'spec', 'none', 'present'],
  'strategy.brainstorm': [null, 'strategy.spec,idle', 'superpowers:brainstorming', 'sonnet', 'n/a'],
  'strategy.spec': [null, 'strategy.brainstorm,idle', 'spec', 'sonnet', 'absent'],
  'feature.design': ['widget', 'feature.plan,idle', 'superpowers:brainstorming', 'opus', 'absent'],
  'feature.plan': ['widget', 'feature.impl,feature.design,idle', 'superpowers:writing-plans', 'sonnet', 'absent'],
  'feature.impl': ['widget', 'feature.verify,idle', 'superpowers:executing-plans', 'sonnet', 'absent'],
  'feature.verify': ['widget', 'feature.compound,feature.impl,feature.plan,idle', 'superpowers:verification-before-completion', 'opus', 'absent'],
  'feature.compound': ['widget', 'idle', 'superpowers:finishing-a-development-branch', 'opus', 'absent'],
  'quick.triage': [null, 'quick.fix,feature.design,idle', 'superpowers:systematic-debugging', 'opus', 'n/a'],
  'quick.fix': [null, 'quick.verify,idle', 'superpowers:test-driven-development', 'sonnet', 'absent'],
  'quick.verify': [null, 'quick.fix,idle', 'superpowers:verification-before-completion', 'opus', 'absent'],
};

function cursorFor(state, feature) {
  const [flow, phase] = state === 'idle' ? ['idle', 'idle'] : state.split('.');
  return { flow, phase, feature, updated: STAMP };
}

function statusOf(sb) {
  const result = runStatus(sb.vibeDir, sb.skillsDir, { root: sb.dir });
  assertEqual(result.code, 0, 'status always exits 0');
  return result.stdout;
}

for (const [state, [feature, next, delegate, tier, artifact]] of Object.entries(GOLDEN)) {
  test(`conductor/2.3: status golden for ${state}`, () => {
    const sb = makeHookSandbox({ cursor: cursorFor(state, feature) });
    try {
      const want = [
        `state: ${state}`,
        `feature: ${feature ?? 'none'}`,
        `next: ${next}`,
        `delegate: ${delegate}`,
        `tier: ${tier}`,
        `artifact: ${artifact}`,
        'evidence: none',
        '',
      ].join('\n');
      assertEqual(statusOf(sb), want);
      assertEqual(statusOf(sb), fixture(`status-${state}.txt`), 'shared golden');
    } finally {
      sb.cleanup();
    }
  });
}

test('conductor/2.3: an absent cursor prints state: idle', () => {
  const sb = makeHookSandbox();
  try {
    rmSync(sb.cursorPath);
    assertEqual(statusOf(sb), fixture('status-idle.txt'), 'shared golden');
  } finally {
    sb.cleanup();
  }
});

test('conductor/2.3: a present invalid cursor is reported as invalid, not idle', () => {
  const sb = makeHookSandbox();
  try {
    writeFileSync(sb.cursorPath, '{not json');
    const out = statusOf(sb);
    assert(out.startsWith('state: invalid\nreason: '), `got: ${out}`);
    assert(!out.includes('state: idle'), 'a corrupt cursor must not read as idle');
  } finally {
    sb.cleanup();
  }
});

test('conductor/2.3: artifact flips from absent to present once the design doc exists', () => {
  const sb = makeHookSandbox({ cursor: cursorFor('feature.design', 'widget') });
  try {
    assertIncludes(statusOf(sb), 'artifact: absent\n');
    const dir = path.join(sb.dir, 'docs', 'superpowers', 'specs');
    mkdirSync(dir, { recursive: true });
    writeFileSync(path.join(dir, '2026-01-01-widget-design.md'), '# d\n');
    assertIncludes(statusOf(sb), 'artifact: present\n');
  } finally {
    sb.cleanup();
  }
});

test('conductor/2.3: evidence reports the receipt verdict in feature.verify', () => {
  const sb = makeHookSandbox({ cursor: cursorFor('feature.verify', 'widget') });
  try {
    const dir = path.join(sb.dir, '.vibe', 'run', 'flow', 'evidence');
    mkdirSync(dir, { recursive: true });
    writeFileSync(path.join(dir, 'feature-widget.md'), '---\nverdict: gaps_found\n---\nbody\n');
    const out = statusOf(sb);
    assertIncludes(out, 'artifact: present\n');
    assertIncludes(out, 'evidence: gaps_found\n');
  } finally {
    sb.cleanup();
  }
});

test('conductor/2.3: the CLI verb prints the seven keys and exits 0', () => {
  const result = runCommand('node', [path.join(REPO_ROOT, 'flow', 'engine', 'cli.mjs'), 'status'], { cwd: REPO_ROOT });
  assertEqual(result.code, 0);
  const keys = result.stdout.trim().split('\n').map((l) => l.split(':')[0]);
  assertEqual(keys, ['state', 'feature', 'next', 'delegate', 'tier', 'artifact', 'evidence']);
});

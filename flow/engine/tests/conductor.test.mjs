// vibe-spec: literal-file
// engine/tests/conductor.test.mjs — conductor-role (Task 1.1): the injected
// level channel must stay byte-identical while the doctrine and orders prose
// change around it.

import path from 'node:path';
import { cpSync, mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, assert, assertEqual, makeHookSandbox } from './run.mjs';
import { renderChannel, loadContent } from '../content.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');

const LEVEL_BASELINE = {
  idle: 'state=idle · transition: set-state.sh setup.detect | set-state.sh strategy.brainstorm | set-state.sh feature.design | set-state.sh quick.triage\n',
  'feature.impl': 'state=feature.impl · transition: set-state.sh feature.verify | set-state.sh idle\n',
  'quick.fix': 'state=quick.fix · transition: set-state.sh quick.verify | set-state.sh idle\n',
};

const CURSORS = {
  idle: { flow: 'idle', phase: 'idle', feature: null, updated: '2026-01-01T00:00:00Z' },
  'feature.impl': { flow: 'feature', phase: 'impl', feature: 'widget', updated: '2026-01-01T00:00:00Z' },
  'quick.fix': { flow: 'quick', phase: 'fix', feature: null, updated: '2026-01-01T00:00:00Z' },
  'setup.detect': { flow: 'setup', phase: 'detect', feature: null, updated: '2026-01-01T00:00:00Z' },
  'setup.apply': { flow: 'setup', phase: 'apply', feature: null, updated: '2026-01-01T00:00:00Z' },
  'quick.triage': { flow: 'quick', phase: 'triage', feature: null, updated: '2026-01-01T00:00:00Z' },
  'quick.verify': { flow: 'quick', phase: 'verify', feature: null, updated: '2026-01-01T00:00:00Z' },
  'feature.design': { flow: 'feature', phase: 'design', feature: 'widget', updated: '2026-01-01T00:00:00Z' },
  'feature.verify': { flow: 'feature', phase: 'verify', feature: 'widget', updated: '2026-01-01T00:00:00Z' },
};

function renderLevel(state) {
  const sb = makeHookSandbox({ cursor: CURSORS[state] });
  try {
    cpSync(path.join(REPO_ROOT, 'flow', 'content'), path.join(sb.vibeDir, 'content'), { recursive: true });
    const ctx = { root: sb.dir, vibeDir: sb.vibeDir, skillsDir: sb.skillsDir };
    const result = renderChannel('user-prompt.level', ctx);
    assertEqual(result.errors, [], result.errors.join('; '));
    return result.text;
  } finally {
    sb.cleanup();
  }
}

test('conductor/1.1: level channel is byte-identical for idle, feature.impl, quick.fix', () => {
  for (const state of Object.keys(LEVEL_BASELINE)) {
    assertEqual(renderLevel(state), LEVEL_BASELINE[state], `level channel drifted for ${state}`);
  }
});

const RUBRIC = 'conduct: dispatch → accept → advance';

function renderEdge(state, lessons = 0) {
  const sb = makeHookSandbox({ cursor: CURSORS[state] });
  try {
    cpSync(path.join(REPO_ROOT, 'flow', 'content'), path.join(sb.vibeDir, 'content'), { recursive: true });
    if (lessons > 0) {
      mkdirSync(path.join(sb.dir, 'docs', 'spec'), { recursive: true });
      let body = '';
      for (let i = 0; i < lessons; i += 1) body += `### Lesson ${i}\n**Tags:** ${state}\n\n`;
      writeFileSync(path.join(sb.dir, 'docs', 'spec', 'lessons.md'), body);
    }
    const ctx = { root: sb.dir, vibeDir: sb.vibeDir, skillsDir: sb.skillsDir };
    return renderChannel('user-prompt.edge', ctx);
  } finally {
    sb.cleanup();
  }
}

const lineCount = (text) => text.replace(/\n$/, '').split('\n').length;

test('conductor/2.2: the edge channel carries the conduct rubric after the orders, in at most 15 lines', () => {
  const result = renderEdge('feature.impl');
  assertEqual(result.errors, [], result.errors.join('; '));
  assert(result.text.includes(RUBRIC), 'the edge payload must carry the conduct rubric');
  assert(lineCount(result.text) <= 15, `edge payload is ${lineCount(result.text)} lines`);
  assert(result.text.indexOf('skill=vibe') < result.text.indexOf(RUBRIC), 'orders come before the rubric');
  assert(!/(feature|strategy|setup|quick)\.[a-z]+/.test(result.text.slice(result.text.indexOf(RUBRIC))), 'the rubric names no state key');
});

test('conductor/2.2: the rubric survives the maximum lessons the 15-line budget admits', () => {
  const full = renderEdge('feature.impl', 12);
  assertEqual(full.errors, [], full.errors.join('; '));
  assert(lineCount(full.text) <= 15, `edge payload with 12 lessons is ${lineCount(full.text)} lines`);
  assert(full.text.includes(RUBRIC), 'the rubric survives 12 tagged lessons');
  assert(renderEdge('feature.impl', 30).text.includes(RUBRIC), 'the rubric is never truncated away by lessons');
});

test('conductor/2.2: level channel config is untouched and the edge channel lists both blocks', () => {
  const content = loadContent(REPO_ROOT, path.join(REPO_ROOT, 'flow'));
  assertEqual(content.channels['user-prompt.level'].blocks, ['flow.level']);
  assertEqual(content.channels['user-prompt.edge'].blocks, ['flow.edge', 'flow.conduct']);
});

test('receipt nit 2: the rubric rides only edges where a delegate is dispatched, never idle, setup or quick fix', () => {
  for (const state of ['idle', 'setup.detect', 'setup.apply', 'quick.fix']) {
    const result = renderEdge(state);
    assertEqual(result.errors, [], result.errors.join('; '));
    assert(!result.text.includes(RUBRIC), `the rubric must not ride the ${state} edge`);
  }
  for (const state of ['feature.design', 'feature.impl', 'feature.verify', 'quick.triage', 'quick.verify']) {
    assert(renderEdge(state).text.includes(RUBRIC), `the rubric must ride the ${state} edge`);
  }
});

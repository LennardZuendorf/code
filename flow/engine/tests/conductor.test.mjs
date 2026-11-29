// vibe-spec: literal-file
// engine/tests/conductor.test.mjs — conductor-role (Task 1.1): the injected
// level channel must stay byte-identical while the doctrine and orders prose
// change around it.

import path from 'node:path';
import { cpSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, assertEqual, makeHookSandbox } from './run.mjs';
import { renderChannel } from '../content.mjs';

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

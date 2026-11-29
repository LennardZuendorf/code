// engine/commands/dispatch.mjs — `vibe dispatch`: the subagent prompt for the
// current state (conductor-role Task 2.4). Three labelled sections: `orders:`
// (the resolved block, verbatim), `model:` (the tier the block names) and
// `write surface:` (the state's `writes` from the machine, <feature>
// interpolated). A state with no delegate prints `no delegate for <state>`.
// Read-only, always exits 0. Shares statusFacts with status.mjs, so the orders
// text has one source: runOrders.

import { resolveVibeDir, resolveSkillsDir } from '../root.mjs';
import { statusFacts, interpolate } from './status.mjs';

export function runDispatch(vibeDir, skillsDir, opts = {}) {
  const facts = statusFacts(vibeDir, skillsDir, opts);
  if (facts.invalid !== undefined) {
    return { code: 0, stdout: `cannot dispatch: invalid cursor: ${facts.invalid}\n`, stderr: '' };
  }
  if (facts.delegate === 'none') {
    return { code: 0, stdout: `no delegate for ${facts.state}\n`, stderr: '' };
  }
  const feature = facts.feature === 'none' ? null : facts.feature;
  const surface = facts.writes.length > 0
    ? facts.writes.map((w) => interpolate(w, feature)).join(', ')
    : 'none';
  const stdout = `orders:\n${facts.orders}\nmodel: ${facts.tier}\nwrite surface: ${surface}\n`;
  return { code: 0, stdout, stderr: '' };
}

export default async function run(argv, opts = {}) {
  const vibeDir = resolveVibeDir(opts);
  const skillsDir = resolveSkillsDir(opts);
  const result = runDispatch(vibeDir, skillsDir, opts);
  if (result.stdout) process.stdout.write(result.stdout);
  return result.code;
}

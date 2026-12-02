// engine/commands/status.mjs — `vibe status`: a read-only, line-oriented
// snapshot of the conductor's position (conductor-role Task 2.3).
//
// Output (`key: value`, stable order): state, feature, next, delegate, tier,
// artifact, evidence. Always exits 0. An absent cursor is idle; a PRESENT but
// invalid cursor is reported as `state: invalid` plus the reason — only
// absence means idle.
//
// Built on the existing primitives only: resolveVibeDir/resolveSkillsDir
// (root.mjs), readCursor (cursor.mjs), loadMachine/stateOf (machine.mjs) and
// runOrders (commands/orders.mjs). `statusFacts` is shared with dispatch.mjs.

import fs from 'node:fs';
import path from 'node:path';
import { resolveRoot, resolveVibeDir, resolveSkillsDir, resolveCursorRoot } from '../root.mjs';
import { readCursor } from '../cursor.mjs';
import { loadMachine, stateOf } from '../machine.mjs';
import { runOrders } from './orders.mjs';

const TIER_RE = /\((haiku|sonnet|opus)\b/;
const EVIDENCE_RE = /(\.vibe\/run\/flow\/evidence\/[^\s)]+\.md)/;
const WALK_LIMIT = 5000;

export function interpolate(text, feature) {
  return feature ? text.split('<feature>').join(feature) : text;
}

export function tierOf(orders) {
  const match = TIER_RE.exec(orders);
  return match ? match[1] : 'none';
}

function globToRegExp(pattern) {
  let out = '';
  for (let i = 0; i < pattern.length; i += 1) {
    const ch = pattern[i];
    if (ch === '*') {
      if (pattern[i + 1] === '*') {
        i += 1;
        if (pattern[i + 1] === '/') { i += 1; out += '(?:.*/)?'; } else out += '.*';
      } else out += '[^/]*';
    } else if (ch === '?') out += '[^/]';
    else out += ch.replace(/[.+^${}()|[\]\\]/g, '\\$&');
  }
  return new RegExp(`^${out}$`);
}

function walk(dir, rel, visit, budget) {
  let entries;
  try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { return; }
  for (const entry of entries) {
    if (budget.n <= 0) return;
    budget.n -= 1;
    if (entry.name.startsWith('.') || entry.name === 'node_modules') continue;
    const childRel = rel ? `${rel}/${entry.name}` : entry.name;
    if (visit(childRel) === true) return;
    if (entry.isDirectory()) walk(path.join(dir, entry.name), childRel, visit, budget);
  }
}

function artifactPresent(root, pattern) {
  const clean = pattern.split('#')[0];
  if (!/[*?]/.test(clean)) return fs.existsSync(path.join(root, clean));
  const segments = clean.split('/');
  const fixed = [];
  for (const seg of segments) {
    if (/[*?]/.test(seg)) break;
    fixed.push(seg);
  }
  const base = fixed.join('/');
  const re = globToRegExp(clean);
  const stripped = clean.replace(/\/\*\*$/, '');
  let found = false;
  walk(path.join(root, base), base, (rel) => {
    if (re.test(rel) || (stripped !== clean && rel.startsWith(`${stripped}/`))) { found = true; return true; }
    return false;
  }, { n: WALK_LIMIT });
  return found;
}

function receiptVerdict(root, vibeDir, receiptRel) {
  const candidates = [
    path.join(root, receiptRel),
    path.join(vibeDir, 'evidence', path.basename(receiptRel)),
  ];
  for (const file of candidates) {
    let text;
    try { text = fs.readFileSync(file, 'utf8'); } catch { continue; }
    const fm = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text);
    if (!fm) continue;
    const match = /^verdict:\s*(\S+)/m.exec(fm[1]);
    if (match) return match[1];
  }
  return 'none';
}

// Pure: returns {state, feature, next, delegate, tier, artifact, evidence,
// orders} for the resolved cursor, or {invalid: reason} for a present invalid
// cursor. Never throws.
export function statusFacts(vibeDir, skillsDir, opts = {}) {
  let cursor;
  try {
    cursor = readCursor(vibeDir);
  } catch (err) {
    return { invalid: err && err.message ? err.message : String(err) };
  }
  const state = cursor.state;
  const feature = typeof cursor.feature === 'string' && cursor.feature ? cursor.feature : null;

  let machine;
  try { machine = loadMachine(vibeDir); } catch { machine = undefined; }
  const entry = machine ? stateOf(machine, state) : undefined;

  const orders = runOrders(vibeDir, skillsDir, []).stdout.replace(/\n$/, '');
  const delegates = entry && Array.isArray(entry.delegates) ? entry.delegates : [];
  const next = entry && Array.isArray(entry.next) ? entry.next : [];
  const writes = entry && Array.isArray(entry.writes) ? entry.writes : [];

  let artifact = 'n/a';
  if (writes.length > 0) {
    const root = opts.root ?? resolveCursorRoot(vibeDir) ?? resolveRoot(opts);
    artifact = artifactPresent(root, interpolate(writes[0], feature)) ? 'present' : 'absent';
  }

  let evidence = 'none';
  const receipt = EVIDENCE_RE.exec(orders);
  if (receipt) {
    const root = opts.root ?? resolveCursorRoot(vibeDir) ?? resolveRoot(opts);
    evidence = receiptVerdict(root, vibeDir, receipt[1]);
  }

  return {
    state,
    feature: feature ?? 'none',
    next,
    delegate: delegates.length > 0 ? delegates[0] : 'none',
    tier: tierOf(orders),
    artifact,
    evidence,
    orders,
    writes,
    machine: entry,
  };
}

export function runStatus(vibeDir, skillsDir, opts = {}) {
  const facts = statusFacts(vibeDir, skillsDir, opts);
  if (facts.invalid !== undefined) {
    return { code: 0, stdout: `state: invalid\nreason: ${facts.invalid}\n`, stderr: '' };
  }
  const lines = [
    `state: ${facts.state}`,
    `feature: ${facts.feature}`,
    `next: ${facts.next.length > 0 ? facts.next.join(',') : 'none'}`,
    `delegate: ${facts.delegate}`,
    `tier: ${facts.tier}`,
    `artifact: ${facts.artifact}`,
    `evidence: ${facts.evidence}`,
  ];
  return { code: 0, stdout: `${lines.join('\n')}\n`, stderr: '' };
}

export default async function run(argv, opts = {}) {
  const vibeDir = resolveVibeDir(opts);
  const skillsDir = resolveSkillsDir(opts);
  const result = runStatus(vibeDir, skillsDir, opts);
  if (result.stdout) process.stdout.write(result.stdout);
  return result.code;
}

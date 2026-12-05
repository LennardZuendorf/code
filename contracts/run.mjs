// vibe-spec: literal-file
// Validates contracts/: every schema is usable and states the compatibility
// rule; every Spec JSON golden validates (valid/) or fails (invalid/); the
// exit-code sets are exact; population floors hold.
// Usage: node contracts/run.mjs [--dir <contracts dir>]
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkSchema, validate } from './lib/schema.mjs';

const COMPAT = 'additive-within-major; readers-ignore-unknown-fields';
const QUERIES = ['root', 'lessons-for', 'plan', 'feature', 'validate', 'trace', 'check-drift', 'promote', 'openspec', 'setup', 'init', 'migrate'];
// .spec/tech-spec.md "Root and discovery", steps 1-5; step 6 repeats 4-5 per parent (`depth`).
const ROOT_SOURCES = ['flag', 'env', 'config', 'docs-spec', 'dot-spec'];
// Required sets are part of the v1 contract: dropping one breaks readers (additive-only).
const REQUIRED = {
  root: ['root', 'source', 'v'],
  'lessons-for': ['lessons', 'tags', 'v'],
  lesson: ['rule', 'tags', 'title'],
  plan: ['feature', 'rows', 'v'],
  'plan-row': ['id', 'status'],
  feature: ['docs', 'feature', 'layer', 'v'],
  trace: ['cited', 'history', 'orphans', 'uncited', 'units', 'v'],
  orphan: ['source', 'unit'],
  'check-drift': ['errors', 'findings', 'pre_merge', 'root', 'v', 'warnings'],
  'drift-feature': ['name', 'status'],
  'drift-finding': ['message', 'severity'],
  promote: ['artifacts', 'deleted', 'dry_run', 'feature', 'v'],
  'promote-change': ['applied', 'name', 'op'],
  'promote-item': ['target', 'what'],
  openspec: ['dir', 'direction', 'v', 'written'],
  setup: ['skipped', 'v', 'written'],
  init: ['created', 'root', 'skipped', 'v'],
  migrate: ['created', 'dry_run', 'from', 'markers', 'moves', 'rewrites', 'to', 'v'],
  'migrate-move': ['from', 'to'],
  'migrate-rewrite': ['file', 'line', 'new', 'old'],
  doc: ['kind', 'path'],
  validate: ['checks', 'errors', 'examined', 'findings', 'layout', 'root', 'strict', 'v', 'warnings'],
  'check-level': ['id', 'level'],
  finding: ['check', 'message', 'severity'],
};
const STORE_DEFS = ['store', 'mcp', 'state', 'sync'];
// Required sets of vibe-store.schema.json; `mcp` is the mcp.json file, which carries no "v".
const REQUIRED_STORE = {
  store: ['v'],
  mcp: ['mcpServers'],
  state: ['owned', 'store_hash', 'targets', 'v'],
  sync: ['changes', 'dry_run', 'failed', 'notes', 'v'],
};
const TASK_DEFS = ['status'];
// Required sets of task-status.schema.json. `workspace` and `repo` are nested rows, pinned without goldens of their own.
const REQUIRED_TASK = {
  status: ['v', 'workspaces'],
  workspace: ['age_days', 'feature', 'flow', 'id', 'phase', 'problems', 'repos', 'stale', 'state', 'transitions', 'uncommitted'],
  repo: ['ahead', 'behind', 'branch', 'name', 'uncommitted'],
};
// Required sets and enums of review.schema.json; the severity and verdict sets are the contract the engine derives from.
const REVIEW_REQUIRED = {
  review: ['candidate', 'findings', 'host', 'run_id', 'stages', 'v', 'verdict'],
  'review-candidate': ['base', 'digest'],
  'review-stage': ['id', 'outcome'],
  'review-finding': ['category', 'evidence', 'id', 'severity', 'stage', 'summary', 'verdict'],
  'review-evidence': ['file', 'line'],
};
const REVIEW_SEVERITY = ['must_fix', 'should_fix', 'could_fix'];
const REVIEW_VERDICT = ['passed', 'gaps_found', 'human_needed'];
const EXIT_CODES = { cli: ['0', '1', '2'], 'vibe-spec-query': ['3'], hook: ['0', '2'], review: ['0', '1', '2', '3'] };
const FLOOR = { schemas: 3, validPerQuery: 2, invalidPerQuery: 2 };

const at = process.argv.indexOf('--dir');
const dir = at > 0 ? process.argv[at + 1] : dirname(fileURLToPath(import.meta.url));
const errors = [];
const readJson = (p) => {
  try { return JSON.parse(readFileSync(p, 'utf8')); } catch (err) { errors.push(`${p}: ${err.message}`); return undefined; }
};
const jsonFiles = (p) => (existsSync(p) ? readdirSync(p).filter((f) => f.endsWith('.json')).sort() : []);

const schemaFiles = jsonFiles(dir).filter((f) => f.endsWith('.schema.json'));
if (schemaFiles.length < FLOOR.schemas) errors.push(`only ${schemaFiles.length} schema(s) (floor ${FLOOR.schemas})`);
const schemas = {};
for (const f of schemaFiles) {
  const s = readJson(join(dir, f));
  if (s === undefined) continue;
  schemas[f] = s;
  errors.push(...checkSchema(s).map((e) => `${f}: ${e}`));
  if (s['x-vibe-compat'] !== COMPAT) errors.push(`${f}: x-vibe-compat must be "${COMPAT}"`);
}

let valid = 0;
let invalid = 0;
const spec = schemas['spec-json.schema.json'];
if (!spec) errors.push('spec-json.schema.json missing');
for (const q of spec ? QUERIES : []) {
  const def = spec.$defs?.[q];
  if (!def) { errors.push(`spec-json: $defs.${q} missing`); continue; }
  if (def.properties?.v?.const !== 1 || !def.required?.includes('v')) errors.push(`spec-json: ${q} must require "v" with const 1`);
  const base = join(dir, 'fixtures', 'spec-json', q);
  const goods = jsonFiles(join(base, 'valid'));
  const bads = jsonFiles(join(base, 'invalid'));
  if (goods.length < FLOOR.validPerQuery) errors.push(`${q}: ${goods.length} valid golden(s) (floor ${FLOOR.validPerQuery})`);
  if (bads.length < FLOOR.invalidPerQuery) errors.push(`${q}: ${bads.length} invalid golden(s) (floor ${FLOOR.invalidPerQuery})`);
  if (!goods.includes('unknown-field.json')) errors.push(`${q}: valid/unknown-field.json missing`);
  for (const f of goods) {
    const v = readJson(join(base, 'valid', f));
    if (v === undefined) continue;
    valid += 1;
    const e = validate(spec, def, v);
    if (e.length) errors.push(`${q}/valid/${f}: ${e.join('; ')}`);
    if (f === 'unknown-field.json' && !Object.keys(v ?? {}).some((k) => !(k in (def.properties ?? {})))) {
      errors.push(`${q}/valid/unknown-field.json: holds no field outside the schema`);
    }
  }
  for (const f of bads) {
    const v = readJson(join(base, 'invalid', f));
    if (v === undefined) continue;
    invalid += 1;
    if (validate(spec, def, v).length === 0) errors.push(`${q}/invalid/${f}: validates, but must fail`);
  }
}
const sources = spec?.$defs?.root?.properties?.source?.enum;
if (spec && JSON.stringify(sources) !== JSON.stringify(ROOT_SOURCES)) {
  errors.push(`spec-json: root.source is ${JSON.stringify(sources)}, discovery order is ${JSON.stringify(ROOT_SOURCES)}`);
}

for (const [name, want] of Object.entries(REQUIRED)) {
  if (!spec) break;
  const def = spec.$defs?.[name];
  if (!def) { if (!QUERIES.includes(name)) errors.push(`spec-json: $defs.${name} missing`); continue; }
  const got = [...(def.required ?? [])].sort();
  if (JSON.stringify(got) !== JSON.stringify(want)) errors.push(`spec-json: ${name} requires ${JSON.stringify(got)}, contract pins ${JSON.stringify(want)}`);
}

const store = schemas['vibe-store.schema.json'];
if (!store) errors.push('vibe-store.schema.json missing');
for (const q of store ? STORE_DEFS : []) {
  const def = store.$defs?.[q];
  if (!def) { errors.push(`vibe-store: $defs.${q} missing`); continue; }
  if (q !== 'mcp' && (def.properties?.v?.const !== 1 || !def.required?.includes('v'))) errors.push(`vibe-store: ${q} must require "v" with const 1`);
  const got = [...(def.required ?? [])].sort();
  if (JSON.stringify(got) !== JSON.stringify(REQUIRED_STORE[q])) errors.push(`vibe-store: ${q} requires ${JSON.stringify(got)}, contract pins ${JSON.stringify(REQUIRED_STORE[q])}`);
  const base = join(dir, 'fixtures', 'vibe-store', q);
  const goods = jsonFiles(join(base, 'valid'));
  const bads = jsonFiles(join(base, 'invalid'));
  if (goods.length < FLOOR.validPerQuery) errors.push(`vibe-store ${q}: ${goods.length} valid golden(s) (floor ${FLOOR.validPerQuery})`);
  if (bads.length < FLOOR.invalidPerQuery) errors.push(`vibe-store ${q}: ${bads.length} invalid golden(s) (floor ${FLOOR.invalidPerQuery})`);
  if (!goods.includes('unknown-field.json')) errors.push(`vibe-store ${q}: valid/unknown-field.json missing`);
  for (const f of goods) {
    const v = readJson(join(base, 'valid', f));
    if (v === undefined) continue;
    valid += 1;
    const e = validate(store, def, v);
    if (e.length) errors.push(`vibe-store ${q}/valid/${f}: ${e.join('; ')}`);
    if (f === 'unknown-field.json' && !Object.keys(v ?? {}).some((k) => !(k in (def.properties ?? {})))) {
      errors.push(`vibe-store ${q}/valid/unknown-field.json: holds no field outside the schema`);
    }
  }
  for (const f of bads) {
    const v = readJson(join(base, 'invalid', f));
    if (v === undefined) continue;
    invalid += 1;
    if (validate(store, def, v).length === 0) errors.push(`vibe-store ${q}/invalid/${f}: validates, but must fail`);
  }
}

const task = schemas['task-status.schema.json'];
if (!task) errors.push('task-status.schema.json missing');
for (const [name, want] of Object.entries(REQUIRED_TASK)) {
  if (!task) break;
  const def = task.$defs?.[name];
  if (!def) { errors.push(`task-status: $defs.${name} missing`); continue; }
  const got = [...(def.required ?? [])].sort();
  if (JSON.stringify(got) !== JSON.stringify(want)) errors.push(`task-status: ${name} requires ${JSON.stringify(got)}, contract pins ${JSON.stringify(want)}`);
}
for (const q of task ? TASK_DEFS : []) {
  const def = task.$defs?.[q];
  if (!def) continue;
  if (def.properties?.v?.const !== 1 || !def.required?.includes('v')) errors.push(`task-status: ${q} must require "v" with const 1`);
  const base = join(dir, 'fixtures', 'task-status', q);
  const goods = jsonFiles(join(base, 'valid'));
  const bads = jsonFiles(join(base, 'invalid'));
  if (goods.length < FLOOR.validPerQuery) errors.push(`task-status ${q}: ${goods.length} valid golden(s) (floor ${FLOOR.validPerQuery})`);
  if (bads.length < FLOOR.invalidPerQuery) errors.push(`task-status ${q}: ${bads.length} invalid golden(s) (floor ${FLOOR.invalidPerQuery})`);
  if (!goods.includes('unknown-field.json')) errors.push(`task-status ${q}: valid/unknown-field.json missing`);
  for (const f of goods) {
    const v = readJson(join(base, 'valid', f));
    if (v === undefined) continue;
    valid += 1;
    const e = validate(task, def, v);
    if (e.length) errors.push(`task-status ${q}/valid/${f}: ${e.join('; ')}`);
    if (f === 'unknown-field.json' && !Object.keys(v ?? {}).some((k) => !(k in (def.properties ?? {})))) {
      errors.push(`task-status ${q}/valid/unknown-field.json: holds no field outside the schema`);
    }
  }
  for (const f of bads) {
    const v = readJson(join(base, 'invalid', f));
    if (v === undefined) continue;
    invalid += 1;
    if (validate(task, def, v).length === 0) errors.push(`task-status ${q}/invalid/${f}: validates, but must fail`);
  }
}

const review = schemas['review.schema.json'];
if (!review) errors.push('review.schema.json missing');
else {
  for (const [name, want] of Object.entries(REVIEW_REQUIRED)) {
    const got = [...(review.$defs?.[name]?.required ?? [])].sort();
    if (JSON.stringify(got) !== JSON.stringify(want)) errors.push(`review: ${name} requires ${JSON.stringify(got)}, contract pins ${JSON.stringify(want)}`);
  }
  const sev = review.$defs?.['review-finding']?.properties?.severity?.enum;
  if (JSON.stringify(sev) !== JSON.stringify(REVIEW_SEVERITY)) errors.push(`review severity is ${JSON.stringify(sev)}, contract pins ${JSON.stringify(REVIEW_SEVERITY)}`);
  const verdicts = review.$defs?.review?.properties?.verdict?.enum;
  if (JSON.stringify(verdicts) !== JSON.stringify(REVIEW_VERDICT)) errors.push(`review verdict is ${JSON.stringify(verdicts)}, contract pins ${JSON.stringify(REVIEW_VERDICT)}`);
  const def = review.$defs?.review;
  if (!def) errors.push('review: $defs.review missing');
  else {
    if (def.properties?.v?.const !== 1 || !def.required?.includes('v')) errors.push('review must require "v" with const 1');
    const base = join(dir, 'fixtures', 'review', 'review');
    const goods = jsonFiles(join(base, 'valid'));
    const bads = jsonFiles(join(base, 'invalid'));
    if (goods.length < FLOOR.validPerQuery) errors.push(`review: ${goods.length} valid golden(s) (floor ${FLOOR.validPerQuery})`);
    if (bads.length < FLOOR.invalidPerQuery) errors.push(`review: ${bads.length} invalid golden(s) (floor ${FLOOR.invalidPerQuery})`);
    if (!goods.includes('unknown-field.json')) errors.push('review: valid/unknown-field.json missing');
    for (const f of goods) {
      const v = readJson(join(base, 'valid', f));
      if (v === undefined) continue;
      valid += 1;
      const e = validate(review, def, v);
      if (e.length) errors.push(`review/valid/${f}: ${e.join('; ')}`);
      if (f === 'unknown-field.json' && !Object.keys(v ?? {}).some((k) => !(k in (def.properties ?? {})))) {
        errors.push(`review/valid/unknown-field.json: holds no field outside the schema`);
      }
    }
    for (const f of bads) {
      const v = readJson(join(base, 'invalid', f));
      if (v === undefined) continue;
      invalid += 1;
      if (validate(review, def, v).length === 0) errors.push(`review/invalid/${f}: validates, but must fail`);
    }
  }
}

const exitSchema = schemas['exit-codes.schema.json'];
const codes = existsSync(join(dir, 'exit-codes.json')) ? readJson(join(dir, 'exit-codes.json')) : undefined;
if (!exitSchema || codes === undefined) errors.push('exit-codes.json or exit-codes.schema.json missing');
else {
  errors.push(...validate(exitSchema, exitSchema, codes).map((e) => `exit-codes.json: ${e}`));
  for (const [ctx, want] of Object.entries(EXIT_CODES)) {
    const got = Object.keys(codes.contexts?.[ctx] ?? {}).sort();
    if (JSON.stringify(got) !== JSON.stringify(want)) errors.push(`exit-codes.json: ${ctx} has ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
  }
}

for (const e of errors) console.error(`contracts: ${e}`);
console.log(`contracts: ${schemaFiles.length} schemas, ${valid} valid + ${invalid} invalid goldens — ${errors.length ? 'FAIL' : 'OK'}`);
process.exit(errors.length ? 1 : 0);

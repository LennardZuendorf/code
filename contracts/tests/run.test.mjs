// Discriminating tests for contracts/run.mjs: a clean copy passes; each
// planted defect fails with its own message. Run: node contracts/tests/run.test.mjs
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const CONTRACTS = join(dirname(fileURLToPath(import.meta.url)), '..');
let passed = 0;
let failed = 0;

function check(name, mutate, wantExit, wantText) {
  const dir = mkdtempSync(join(tmpdir(), 'contracts-'));
  try {
    cpSync(CONTRACTS, dir, { recursive: true });
    mutate(dir);
    const r = spawnSync(process.execPath, [join(CONTRACTS, 'run.mjs'), '--dir', dir], { encoding: 'utf8' });
    assert.equal(r.status, wantExit, `exit ${r.status}\n${r.stdout}${r.stderr}`);
    if (wantText) assert.match(r.stdout + r.stderr, wantText);
    passed += 1;
    console.log(`  PASS ${name}`);
  } catch (err) {
    failed += 1;
    console.log(`  FAIL ${name}\n    ${err.message.split('\n').join('\n    ')}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const edit = (dir, rel, fn) => {
  const p = join(dir, rel);
  writeFileSync(p, `${JSON.stringify(fn(JSON.parse(readFileSync(p, 'utf8'))), null, 2)}\n`);
};
const SPEC = 'spec-json.schema.json';
const FX = 'fixtures/spec-json';

check('a clean copy passes', () => {}, 0, /OK$/m);
check('a valid golden missing "v" fails', (d) => edit(d, `${FX}/root/valid/dot-spec.json`, ({ v, ...rest }) => rest), 1, /missing required "v"/);
check('additionalProperties false fails', (d) => edit(d, SPEC, (s) => { s.$defs.plan.additionalProperties = false; return s; }), 1, /additionalProperties must be absent or true/);
check('an unsupported keyword fails', (d) => edit(d, SPEC, (s) => { s.$defs.root.oneOf = []; return s; }), 1, /unsupported keyword "oneOf"/);
check('a missing compat statement fails', (d) => edit(d, 'exit-codes.schema.json', ({ ['x-vibe-compat']: _, ...rest }) => rest), 1, /x-vibe-compat must be/);
check('an invalid golden that validates fails', (d) => writeFileSync(join(d, `${FX}/plan/invalid/row-without-status.json`), '{ "v": 1, "feature": "auth", "rows": [] }\n'), 1, /validates, but must fail/);
check('too few invalid goldens fails the floor', (d) => unlinkSync(join(d, `${FX}/feature/invalid/wrong-major.json`)), 1, /feature: 1 invalid golden\(s\) \(floor 2\)/);
check('an unknown-field golden without one fails', (d) => writeFileSync(join(d, `${FX}/plan/valid/unknown-field.json`), '{ "v": 1, "feature": "auth", "rows": [] }\n'), 1, /holds no field outside the schema/);
check('a reordered root.source enum fails', (d) => edit(d, SPEC, (s) => { s.$defs.root.properties.source.enum.reverse(); return s; }), 1, /discovery order/);
check('an extra cli exit code fails', (d) => edit(d, 'exit-codes.json', (c) => { c.contexts.cli['4'] = 'new'; return c; }), 1, /cli has/);
check('a missing query def fails', (d) => edit(d, SPEC, (s) => { delete s.$defs.feature; return s; }), 1, /\$defs\.feature missing/);
check('a dropped required field fails', (d) => edit(d, SPEC, (s) => { s.$defs.root.required = ['v', 'source']; return s; }), 1, /requires/);
check('unparseable JSON fails', (d) => writeFileSync(join(d, `${FX}/root/valid/dot-spec.json`), '{ nope'), 1, /dot-spec\.json/);

const STORE = 'vibe-store.schema.json';
const SFX = 'fixtures/vibe-store';
check('a missing vibe-store schema fails', (d) => unlinkSync(join(d, STORE)), 1, /vibe-store\.schema\.json missing/);
check('a vibe-store schema without compat fails', (d) => edit(d, STORE, ({ ['x-vibe-compat']: _, ...rest }) => rest), 1, /vibe-store\.schema\.json: x-vibe-compat must be/);
check('an invalid store golden that validates fails', (d) => writeFileSync(join(d, `${SFX}/state/invalid/v2.json`), readFileSync(join(d, `${SFX}/state/valid/full.json`))), 1, /state\/invalid\/v2\.json: validates, but must fail/);
check('a store unknown-field golden without one fails', (d) => writeFileSync(join(d, `${SFX}/store/valid/unknown-field.json`), '{ "v": 1 }\n'), 1, /store\/valid\/unknown-field\.json: holds no field outside/);
check('a dropped store-state required field fails', (d) => edit(d, STORE, (s) => { s.$defs.state.required = ['v', 'targets', 'owned']; return s; }), 1, /state requires/);
check('a store def without v const fails', (d) => edit(d, STORE, (s) => { s.$defs.sync.properties.v.const = 2; return s; }), 1, /sync must require "v"/);
check('too few invalid mcp goldens fails the floor', (d) => unlinkSync(join(d, `${SFX}/mcp/invalid/servers-array.json`)), 1, /vibe-store mcp: 1 invalid golden\(s\) \(floor 2\)/);
check('an empty store_hash golden fails when the pattern is strict', (d) => edit(d, STORE, (s) => { s.$defs.state.properties.store_hash.pattern = '^[0-9a-f]{16}$'; return s; }), 1, /state\/valid\/empty-store-hash\.json/);
const TASK = 'task-status.schema.json';
const TFX = 'fixtures/task-status';
check('a dropped task-status row field fails', (d) => edit(d, TASK, (s) => { s.$defs.workspace.required = s.$defs.workspace.required.filter((k) => k !== 'problems'); return s; }), 1, /workspace requires/);
check('a task-status def without v const fails', (d) => edit(d, TASK, (s) => { s.$defs.status.properties.v.const = 2; return s; }), 1, /status must require "v"/);
check('an invalid task-status golden that validates fails', (d) => writeFileSync(join(d, `${TFX}/status/invalid/v2.json`), readFileSync(join(d, `${TFX}/status/valid/full.json`))), 1, /status\/invalid\/v2\.json: validates, but must fail/);
check('too few invalid task-status goldens fails the floor', (d) => { for (const f of ['v2', 'workspaces-not-array', 'missing-transitions', 'unknown-state']) unlinkSync(join(d, `${TFX}/status/invalid/${f}.json`)); }, 1, /task-status status: 1 invalid golden\(s\) \(floor 2\)/);

const REVIEW = 'review.schema.json';
const RFX = 'fixtures/review/review';
check('a missing review schema fails', (d) => unlinkSync(join(d, REVIEW)), 1, /review\.schema\.json missing/);
check('a review schema without compat fails', (d) => edit(d, REVIEW, ({ ['x-vibe-compat']: _, ...rest }) => rest), 1, /review\.schema\.json: x-vibe-compat must be/);
check('an extra review exit code fails', (d) => edit(d, 'exit-codes.json', (c) => { c.contexts.review['4'] = 'new'; return c; }), 1, /review has/);
check('a dropped review exit code fails', (d) => edit(d, 'exit-codes.json', (c) => { delete c.contexts.review['3']; return c; }), 1, /review has/);
check('a finding that no longer requires evidence fails', (d) => edit(d, REVIEW, (s) => { s.$defs['review-finding'].required = s.$defs['review-finding'].required.filter((k) => k !== 'evidence'); return s; }), 1, /review-finding requires/);
check('an evidence list that may be empty fails', (d) => edit(d, REVIEW, (s) => { delete s.$defs['review-finding'].properties.evidence.minItems; return s; }), 1, /finding-without-evidence\.json: validates, but must fail/);
check('a widened severity enum fails', (d) => edit(d, REVIEW, (s) => { s.$defs['review-finding'].properties.severity.enum.push('blocker'); return s; }), 1, /review severity is/);
check('a widened verdict enum fails', (d) => edit(d, REVIEW, (s) => { s.$defs.review.properties.verdict.enum.push('maybe'); return s; }), 1, /review verdict is/);
check('a review def without v const fails', (d) => edit(d, REVIEW, (s) => { s.$defs.review.properties.v.const = 2; return s; }), 1, /review must require "v"/);
check('a review unknown-field golden without one fails', (d) => writeFileSync(join(d, `${RFX}/valid/unknown-field.json`), readFileSync(join(d, `${RFX}/valid/minimal.json`))), 1, /review\/valid\/unknown-field\.json: holds no field outside/);
check('an invalid review golden that validates fails', (d) => writeFileSync(join(d, `${RFX}/invalid/v2.json`), readFileSync(join(d, `${RFX}/valid/minimal.json`))), 1, /review\/invalid\/v2\.json: validates, but must fail/);
check('too few invalid review goldens fails the floor', (d) => { for (const f of ['v2', 'bad-severity', 'bad-stage-outcome', 'bad-verdict', 'finding-without-evidence']) unlinkSync(join(d, `${RFX}/invalid/${f}.json`)); }, 1, /review: 1 invalid golden\(s\) \(floor 2\)/);
check('a bad review tier in store settings is rejected', (d) => writeFileSync(join(d, `${SFX}/store/invalid/review-bad-tier.json`), readFileSync(join(d, `${SFX}/store/valid/review.json`))), 1, /store\/invalid\/review-bad-tier\.json: validates, but must fail/);

console.log(`\n=== results: ${passed} passed, ${failed} failed ===`);
process.exit(failed === 0 ? 0 : 1);

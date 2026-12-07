// vibe-spec: literal-file
// engine/tests/content.test.mjs — the content & injection layer (content.mjs)
// plus the write half of the marker grammar it leans on (blocks.mjs).
//
// Three things are under test, in this order of importance:
//   1. RESOLUTION — shipped defaults, .vibe/blocks overrides, and vibe.json all
//      compose in the documented order, and a project can add, remove, reorder,
//      redefine, or silence anything without editing what ships.
//   2. DEGRADE — every layer may be absent, unreadable, or malformed. The hook
//      path (renderChannelSafe) must then contribute NOTHING and never throw:
//      injection failing shut is recoverable, a hook that throws wedges the
//      session.
//   3. THE LINT'S OWN POPULATION — `--check` on an empty tree must FAIL, not
//      pass quietly (.spec/lessons.md: "a check that examines nothing must fail
//      loudly"). A green that cannot tell "checked and clean" from "checked
//      nothing" is not a green, so the shipped tree is asserted to be non-empty
//      by structure, not by a hand-written count.

import { mkdirSync, writeFileSync, readFileSync, symlinkSync, existsSync, readdirSync, rmSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  test,
  assert,
  assertEqual,
  assertIncludes,
  assertMatch,
  makeHookSandbox,
  makeContentSandbox,
  mkTempRoot,
} from './run.mjs';
import { extractBlock, stripBlock, renderBlock, upsertBlock } from '../blocks.mjs';
import { readCursor } from '../cursor.mjs';
import {
  parseFrontmatter,
  parseBlockFile,
  loadContent,
  renderChannel,
  renderChannelSafe,
  checkContent,
  channelTrigger,
  cursorChangedSince,
  recordInject,
  confinePath,
  confineReal,
} from '../content.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const REPO_VIBE_DIR = path.join(REPO_ROOT, 'flow');
const REPO_SKILLS_DIR = path.join(REPO_ROOT, '.agents', 'skills');

// The content-tree sandbox lives in run.mjs (imported above) so this suite and
// hook.test.mjs's per-turn payload cases build the SAME tree.

const BLOCK = (id, summary, body) =>
  `---\nid: ${id}\ntitle: ${id} title\nchannels: [user-prompt]\n---\n<!-- vibe:summary -->\n${summary}\n<!-- /vibe:summary -->\n\n${body ?? `${id} body prose`}\n`;

const DEFAULTS = (blocks, extra = {}) => ({
  version: 1,
  channels: { 'user-prompt': { render: 'summary', budget: 6, blocks }, ...extra },
});

// ---------------------------------------------------------------------------
// blocks.mjs — the write half of the one marker grammar
// ---------------------------------------------------------------------------

test('blocks: renderBlock emits a symmetric opener/closer pair around the body', () => {
  assertEqual(renderBlock('vibe:rules', 'one\ntwo'), '<!-- vibe:rules -->\none\ntwo\n<!-- /vibe:rules -->');
});

test('blocks: stripBlock removes the inclusive region and leaves the rest byte-identical', () => {
  const text = 'top\n<!-- x -->\nin\n<!-- /x -->\nbottom\n';
  assertEqual(stripBlock(text, 'x'), 'top\nbottom\n');
});

test('blocks: stripBlock on an UNCLOSED opener changes nothing (never swallows the tail)', () => {
  const text = 'top\n<!-- x -->\nin\nbottom\n';
  assertEqual(stripBlock(text, 'x'), text);
  assertEqual(extractBlock(text, 'x'), undefined, 'the reader refuses it too — same rule, one grammar');
});

test('blocks: upsertBlock appends when absent, replaces in place when present, and is idempotent', () => {
  const first = upsertBlock('# Doc\n\nuser prose\n', 'vibe:rules', 'A');
  assertEqual(first.action, 'appended');
  assert(first.changed);
  assertIncludes(first.text, '# Doc\n\nuser prose\n\n<!-- vibe:rules -->\nA\n<!-- /vibe:rules -->\n');

  const second = upsertBlock(first.text, 'vibe:rules', 'B');
  assertEqual(second.action, 'replaced');
  assertIncludes(second.text, 'user prose');
  assertIncludes(second.text, '<!-- vibe:rules -->\nB\n<!-- /vibe:rules -->');

  const third = upsertBlock(second.text, 'vibe:rules', 'B');
  assertEqual(third.changed, false, 're-rendering identical content must not rewrite the file');
});

test('blocks: upsertBlock preserves content on BOTH sides of an existing block', () => {
  const doc = 'above\n<!-- vibe:rules -->\nold\n<!-- /vibe:rules -->\nbelow\n';
  assertEqual(upsertBlock(doc, 'vibe:rules', 'new').text, 'above\n<!-- vibe:rules -->\nnew\n<!-- /vibe:rules -->\nbelow\n');
});

// ---------------------------------------------------------------------------
// Block authoring format
// ---------------------------------------------------------------------------

test('content: parseFrontmatter reads scalars, inline lists, and dash lists', () => {
  const { data, rest } = parseFrontmatter(
    '---\nid: a.b\ntitle: "Quoted Title"\nchannels: [x, y]\ntags:\n  - one\n  - two\n---\nbody\n',
  );
  assertEqual(data.id, 'a.b');
  assertEqual(data.title, 'Quoted Title');
  assertEqual(data.channels, ['x', 'y']);
  assertEqual(data.tags, ['one', 'two']);
  assertEqual(rest, 'body\n');
});

test('content: parseFrontmatter leaves a file with no frontmatter untouched', () => {
  const { data, rest } = parseFrontmatter('plain body\n');
  assertEqual(data, {});
  assertEqual(rest, 'plain body\n');
});

test('content: a block file carries two verbosities — summary block and the remaining body', () => {
  const block = parseBlockFile(BLOCK('a.b', 'terse line', 'long prose\n\nsecond para'));
  assertEqual(block.id, 'a.b');
  assertEqual(block.summary, 'terse line');
  assertEqual(block.body, 'long prose\n\nsecond para');
  assertEqual(block.channels, ['user-prompt']);
});

test('content: no summary block -> the first paragraph becomes the summary', () => {
  const block = parseBlockFile('---\nid: a.b\n---\nfirst para line\nstill first\n\nsecond para\n');
  assertEqual(block.summary, 'first para line\nstill first');
  assertIncludes(block.body, 'second para');
});

test('content: a summary-only block falls back to the summary for its body (and vice versa)', () => {
  const summaryOnly = parseBlockFile('---\nid: a\n---\n<!-- vibe:summary -->\nonly\n<!-- /vibe:summary -->\n');
  assertEqual(summaryOnly.body, 'only');
  const bodyOnly = parseBlockFile('---\nid: b\n---\njust prose\n');
  assertEqual(bodyOnly.summary, 'just prose');
});

// ---------------------------------------------------------------------------
// Resolution: shipped -> .vibe/blocks -> vibe.json
// ---------------------------------------------------------------------------

test('content: shipped defaults alone compose a channel', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks: { 'a/one.md': BLOCK('a.one', 'A summary') } });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, 'A summary\n');
    assertEqual(result.blocks, ['a.one']);
    assertEqual(result.errors, []);
  } finally {
    sb.cleanup();
  }
});

test('content: vibe.json `blocks` REPLACES the shipped list; `add`/`remove` edit it', () => {
  const blocks = {
    'a/one.md': BLOCK('a.one', 'A'),
    'a/two.md': BLOCK('a.two', 'B'),
    'a/three.md': BLOCK('a.three', 'C'),
  };
  const replaced = makeContentSandbox({
    defaults: DEFAULTS(['a.one', 'a.two']),
    blocks,
    project: { channels: { 'user-prompt': { blocks: ['a.three'] } } },
  });
  try {
    assertEqual(renderChannel('user-prompt', replaced.ctx).text, 'C\n');
  } finally {
    replaced.cleanup();
  }

  const edited = makeContentSandbox({
    defaults: DEFAULTS(['a.one', 'a.two']),
    blocks,
    project: { channels: { 'user-prompt': { add: ['a.three'], remove: ['a.one'] } } },
  });
  try {
    const result = renderChannel('user-prompt', edited.ctx);
    assertEqual(result.blocks, ['a.two', 'a.three'], 'order follows the resolved list, not the file tree');
    assertEqual(result.text, 'B\nC\n');
  } finally {
    edited.cleanup();
  }
});

test('content: `enabled: false` silences a shipped block without removing it from any channel', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one', 'a.two']),
    blocks: { 'a/one.md': BLOCK('a.one', 'A'), 'a/two.md': BLOCK('a.two', 'B') },
    project: { blocks: { 'a.one': { enabled: false } } },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, 'B\n');
    assertEqual(result.errors, [], 'a deliberately disabled block is not an error');
  } finally {
    sb.cleanup();
  }
});

test('content: vibe.json can DEFINE a block inline and compose it', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS([]),
    project: {
      channels: { 'user-prompt': { add: ['team.rule'] } },
      blocks: { 'team.rule': { title: 'Team rule', summary: 'never force-push main' } },
    },
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'never force-push main\n');
  } finally {
    sb.cleanup();
  }
});

test('content: a .vibe/blocks file overrides a shipped block of the same id', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'shipped text') },
    userBlocks: { 'a/one.md': BLOCK('a.one', 'project text') },
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'project text\n');
  } finally {
    sb.cleanup();
  }
});

test('content: a vibe.json block may point at a file, resolved relative to the project root', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS([]),
    project: {
      channels: { 'user-prompt': { add: ['team.rule'] } },
      blocks: { 'team.rule': { file: 'rules/team.md' } },
    },
  });
  try {
    const file = path.join(sb.dir, 'rules', 'team.md');
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, BLOCK('team.rule', 'from a file'));
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'from a file\n');
  } finally {
    sb.cleanup();
  }
});

test('content: a project may declare a channel the shipped defaults never define', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS([]),
    project: {
      channels: { 'code-review': { render: 'body', blocks: ['team.rule'] } },
      blocks: { 'team.rule': { title: 'Team rule', body: 'no silent catch' } },
    },
  });
  try {
    assertEqual(renderChannel('code-review', sb.ctx).text, '## Team rule\n\nno silent catch\n');
  } finally {
    sb.cleanup();
  }
});

test('content: a vibe.json `review` key (read by vibe-flow review, not by content) changes nothing and warns about nothing', () => {
  const review = { blocking_tiers: ['must_fix', 'should_fix'], sensitive_paths: ['infra/**'], limits: { turns: 20 } };
  const blocks = { 'a/one.md': BLOCK('a.one', 'A summary') };
  const plain = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks, project: { version: 1 } });
  const withReview = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks, project: { version: 1, review } });
  try {
    const written = JSON.parse(readFileSync(path.join(withReview.dir, 'vibe.json'), 'utf8'));
    assertEqual(written.review, review);
    const before = renderChannel('user-prompt', plain.ctx);
    const after = renderChannel('user-prompt', withReview.ctx);
    assertEqual(after, before);
    assertEqual(after.errors, []);
    assertEqual(after.warnings, []);
    assertEqual(after.text, 'A summary\n');
  } finally {
    plain.cleanup();
    withReview.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Render modes and budgets
// ---------------------------------------------------------------------------

test('content: body mode adds the title heading and a blank line between blocks; summary mode does neither', () => {
  const blocks = { 'a/one.md': BLOCK('a.one', 'S1', 'B1'), 'a/two.md': BLOCK('a.two', 'S2', 'B2') };
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one', 'a.two'], { doc: { render: 'body', blocks: ['a.one', 'a.two'] } }),
    blocks,
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'S1\nS2\n');
    assertEqual(
      renderChannel('doc', sb.ctx).text,
      '## a.one title\n\nB1\n\n## a.two title\n\nB2\n',
    );
  } finally {
    sb.cleanup();
  }
});

test('content: a channel over its line budget is an ERROR (the transcript pays that rent every turn)', () => {
  const sb = makeContentSandbox({
    defaults: { version: 1, channels: { 'user-prompt': { render: 'summary', budget: 2, blocks: ['a.one'] } } },
    blocks: { 'a/one.md': BLOCK('a.one', 'l1\nl2\nl3') },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.errors.length, 1);
    assertIncludes(result.errors[0], 'exceeds the 2-line budget');
    assertIncludes(result.text, 'l3', 'the text still renders — the budget reports, it does not truncate');
  } finally {
    sb.cleanup();
  }
});

test('content: an unknown block id in a channel is an error, and the rest of the channel still renders', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.missing', 'a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'A') },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, 'A\n');
    assertEqual(result.errors.length, 1);
    assertIncludes(result.errors[0], "no such block 'a.missing'");
  } finally {
    sb.cleanup();
  }
});

test('content: an unknown channel reports, and renders nothing', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS([]) });
  try {
    const result = renderChannel('nope', sb.ctx);
    assertEqual(result.text, '');
    assertIncludes(result.errors[0], "unknown channel 'nope'");
  } finally {
    sb.cleanup();
  }
});

test('content: a disabled channel renders nothing at all', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'A') },
    project: { channels: { 'user-prompt': { enabled: false } } },
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, '');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Trigger classing
// ---------------------------------------------------------------------------

test('content: channelTrigger defaults an undeclared trigger to level', () => {
  assertEqual(channelTrigger({}), 'level');
  assertEqual(channelTrigger(undefined), 'level');
  assertEqual(channelTrigger({ trigger: undefined }), 'level');
});

test('content: channelTrigger passes through a declared, recognized trigger class', () => {
  assertEqual(channelTrigger({ trigger: 'level' }), 'level');
  assertEqual(channelTrigger({ trigger: 'edge' }), 'edge');
  assertEqual(channelTrigger({ trigger: 'event' }), 'event');
});

test('content: channelTrigger degrades an unrecognized value to the default rather than passing it through', () => {
  assertEqual(channelTrigger({ trigger: 'nonsense' }), 'level');
});

test('content: a channel with no declared trigger defaults to level, wired through mergeChannel', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks: { 'a/one.md': BLOCK('a.one', 'A') } });
  try {
    assertEqual(loadContent(sb.dir, sb.vibeDir).channels['user-prompt'].trigger, 'level');
  } finally {
    sb.cleanup();
  }
});

test('content: trigger inherits from shipped defaults and can be overridden by vibe.json, like render and budget', () => {
  const defaults = { version: 1, channels: { 'user-prompt': { render: 'summary', budget: 6, trigger: 'edge', blocks: ['a.one'] } } };
  const blocks = { 'a/one.md': BLOCK('a.one', 'A') };

  const inherited = makeContentSandbox({ defaults, blocks });
  try {
    assertEqual(loadContent(inherited.dir, inherited.vibeDir).channels['user-prompt'].trigger, 'edge');
  } finally {
    inherited.cleanup();
  }

  const overridden = makeContentSandbox({ defaults, blocks, project: { channels: { 'user-prompt': { trigger: 'event' } } } });
  try {
    assertEqual(loadContent(overridden.dir, overridden.vibeDir).channels['user-prompt'].trigger, 'event');
  } finally {
    overridden.cleanup();
  }
});

test('content: an unknown trigger string is reported, not silently accepted', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'A') },
    project: { channels: { 'user-prompt': { trigger: 'nonsense' } } },
  });
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assertEqual(content.channels['user-prompt'].trigger, 'level', 'an invalid declared value still degrades to the safe default');
    assertIncludes(
      content.errors.join('\n'),
      "channels.user-prompt.trigger: expected one of level | edge | event, got 'nonsense'",
    );
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Placeholders
// ---------------------------------------------------------------------------

test('content: machine placeholders interpolate from the live cursor and state machine', () => {
  const sb = makeContentSandbox({
    cursor: { flow: 'feature', phase: 'impl', feature: 'js-core', updated: '2026-01-01T00:00:00Z' },
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'state={{state}} feature={{feature}} next={{next}} writes={{writes}}') },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.errors, []);
    assertEqual(result.text, 'state=feature.impl feature=js-core next=feature.verify, idle writes=src/**, tests/**\n');
  } finally {
    sb.cleanup();
  }
});

test('content: {{feature}} with no feature in the cursor keeps the literal <feature> placeholder (orders parity)', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'f={{feature}}') },
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'f=<feature>\n');
  } finally {
    sb.cleanup();
  }
});

test('content: {{orders}} composes the flow orders the inject hook already resolves', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'orders: {{orders}}') },
  });
  try {
    assertMatch(renderChannel('user-prompt', sb.ctx).text, /^orders: state=idle/);
  } finally {
    sb.cleanup();
  }
});

test('content: {{lessons:TAG}} pulls tagged lesson titles from the configured lessons file', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      sources: { lessons: '.spec/lessons.md' },
      channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:inject}}') },
  });
  try {
    writeFileSync(
      path.join(sb.dir, '.spec', 'lessons.md'),
      '### First lesson\n**Tags:** inject, other\n\n### Second lesson\n**Tags:** unrelated\n',
    );
    assertEqual(renderChannel('user-prompt', sb.ctx).text, '- First lesson\n');
  } finally {
    sb.cleanup();
  }
});

test('content: the docs/spec lessons source reads docs/spec first and falls back to the legacy root', () => {
  const body = '### First lesson\n**Tags:** inject\n';
  const make = () =>
    makeContentSandbox({
      defaults: {
        version: 1,
        sources: { lessons: 'docs/spec/lessons.md' },
        channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
      },
      blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:inject}}') },
    });
  const legacy = make();
  try {
    writeFileSync(path.join(legacy.dir, '.spec', 'lessons.md'), body); // literal
    assertEqual(renderChannel('user-prompt', legacy.ctx).text, '- First lesson\n');
  } finally {
    legacy.cleanup();
  }
  const both = make();
  try {
    mkdirSync(path.join(both.dir, 'docs', 'spec'), { recursive: true });
    writeFileSync(path.join(both.dir, 'docs', 'spec', 'lessons.md'), '### New root\n**Tags:** inject\n');
    writeFileSync(path.join(both.dir, '.spec', 'lessons.md'), body); // literal
    assertEqual(renderChannel('user-prompt', both.ctx).text, '- New root\n');
  } finally {
    both.cleanup();
  }
});

// review-hardening/11 — the legacy lessons fallback goes through the same
// physical gate as the configured read. makeEscapeFixture and SECRET are
// defined with the other review-hardening/11 cases at the end of this file.
const LEGACY_LESSONS_DEFAULTS = {
  version: 1,
  sources: { lessons: 'docs/spec/lessons.md' },
  channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
};

test('review-hardening/11: a legacy lessons file symlinked outside the repo is refused and reported', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEGACY_LESSONS_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') } });
  try {
    symlinkSync(out.lessonsFile, path.join(sb.dir, '.spec', 'lessons.md')); // literal
    const result = renderChannel('user-prompt', sb.ctx);
    assert(!result.text.includes(SECRET), 'outside legacy lessons reached the prompt');
    assert(
      result.errors.some((e) => e.includes('sources.lessons') && e.includes('.spec/lessons.md')), // literal
      `the refused legacy lessons source must be reported, got: ${JSON.stringify(result.errors)}`,
    );
    assert(
      checkContent(sb.ctx).errors.some((e) => e.includes('.spec/lessons.md')), // literal
      'render --check must report the refused legacy lessons source',
    );
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11 control: an in-repo legacy lessons symlink is read', () => {
  const sb = makeContentSandbox({ defaults: LEGACY_LESSONS_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:inject}}') } });
  try {
    mkdirSync(path.join(sb.dir, 'notes'), { recursive: true });
    writeFileSync(path.join(sb.dir, 'notes', 'lessons.md'), '### Linked legacy lesson\n**Tags:** inject\n');
    symlinkSync(path.join(sb.dir, 'notes', 'lessons.md'), path.join(sb.dir, '.spec', 'lessons.md')); // literal
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.errors, []);
    assertEqual(result.text, '- Linked legacy lesson\n');
  } finally {
    sb.cleanup();
  }
});

test('review-hardening/11 control: docs/spec/lessons.md present while the legacy file links outside is no error', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEGACY_LESSONS_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:inject}}') } });
  try {
    mkdirSync(path.join(sb.dir, 'docs', 'spec'), { recursive: true });
    writeFileSync(path.join(sb.dir, 'docs', 'spec', 'lessons.md'), '### New root\n**Tags:** inject\n');
    symlinkSync(out.lessonsFile, path.join(sb.dir, '.spec', 'lessons.md')); // literal
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.errors, []);
    assertEqual(result.text, '- New root\n');
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('content: {{lessons:.NAME}} is an INDIRECT tag — the tag is the resolved placeholder, not the literal word', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      sources: { lessons: '.spec/lessons.md' },
      channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:.state}}') },
    cursor: { flow: 'feature', phase: 'impl', feature: 'demo', updated: '2026-01-01T00:00:00Z' },
  });
  try {
    // A lesson tagged with the STATE, and a decoy tagged with the literal
    // placeholder name — so this passes only if the tag was resolved, never if
    // `.state` leaked through as text.
    writeFileSync(
      path.join(sb.dir, '.spec', 'lessons.md'),
      '### Impl lesson\n**Tags:** feature.impl, other\n\n### Decoy\n**Tags:** state, .state\n',
    );
    assertEqual(renderChannel('user-prompt', sb.ctx).text, '- Impl lesson\n');
  } finally {
    sb.cleanup();
  }
});

test('content: an indirect tag that resolves to NOTHING selects nothing — never every lesson', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      sources: { lessons: '.spec/lessons.md' },
      channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
    },
    // `feature` is empty on this cursor, so the tag resolves to the literal
    // `<feature>` placeholder; `{{lessons:.nope}}` resolves to nothing at all.
    blocks: { 'a/one.md': BLOCK('a.one', 'x={{lessons:.nope}}y') },
  });
  try {
    writeFileSync(
      path.join(sb.dir, '.spec', 'lessons.md'),
      '### A lesson\n**Tags:** one, two,\n',
    );
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'x=y\n', 'an empty tag is not a wildcard');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// {{transition}} — the state names turned into the commands that cross them
// ---------------------------------------------------------------------------

function transitionIn(cursor) {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', '{{transition}}') },
    cursor,
  });
  try {
    return renderChannel('user-prompt', sb.ctx).text.replace(/\n$/, '');
  } finally {
    sb.cleanup();
  }
}

test('content: {{transition}} on a state with ONE legal next renders exactly that one command', () => {
  assertEqual(
    transitionIn({ flow: 'setup', phase: 'apply', feature: null, updated: '2026-01-01T00:00:00Z' }),
    'set-state.sh idle',
  );
});

test('content: {{transition}} renders a GATED edge as its /flow … confirm form, never as the bare writer', () => {
  // feature.plan > feature.impl is one of the machine's human gates.
  const rendered = transitionIn({ flow: 'feature', phase: 'plan', feature: 'demo', updated: '2026-01-01T00:00:00Z' });
  assertIncludes(rendered, '/flow feature.impl confirm');
  assert(
    !rendered.includes('set-state.sh feature.impl'),
    `a gated edge must not also offer the ungated writer, got: ${rendered}`,
  );
  // Discriminating control: the UNgated siblings of the same state still render
  // as the writer, so the assertion above is the gate firing and not a blanket
  // rewrite of every edge.
  assertIncludes(rendered, 'set-state.sh feature.design');
});

test('content: {{transition}} with several legal next values renders the list, in the machine’s order', () => {
  assertEqual(
    transitionIn({ flow: 'feature', phase: 'impl', feature: 'demo', updated: '2026-01-01T00:00:00Z' }),
    'set-state.sh feature.verify | set-state.sh idle',
  );
});

test('content: {{transition}} on an unreadable machine renders empty, never an unresolved-placeholder error', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'go: {{transition}}') },
  });
  try {
    rmSync(path.join(sb.vibeDir, 'state-machine.json'));
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, 'go: \n');
    assertEqual(result.errors, [], 'an empty transition is a fact about the cursor, not an authoring typo');
  } finally {
    sb.cleanup();
  }
});

test('content: a custom placeholder resolves from vibe.json; a built-in cannot be shadowed', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'team={{team}} state={{state}}') },
    project: { placeholders: { team: 'platform', state: 'SHADOWED' } },
  });
  try {
    assertEqual(renderChannel('user-prompt', sb.ctx).text, 'team=platform state=idle\n');
  } finally {
    sb.cleanup();
  }
});

test('content: an unknown placeholder stays LITERAL and is reported (a typo must be visible, not blank)', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'x={{nope}}') },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, 'x={{nope}}\n');
    assertIncludes(result.errors.join('\n'), 'unresolved placeholder {{nope}}');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Degrade — every layer may be missing or broken
// ---------------------------------------------------------------------------

test('content: NO content tree at all -> no channels, no throw, empty render', () => {
  const sb = makeContentSandbox({});
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assertEqual(Object.keys(content.channels), []);
    assertEqual(content.blocks.size, 0);
    assertEqual(renderChannelSafe('user-prompt', sb.ctx), '');
  } finally {
    sb.cleanup();
  }
});

test('content: a MALFORMED vibe.json is reported but never fatal — shipped defaults still render', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'A') },
    project: '{ this is not json',
  });
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assertEqual(content.errors.length, 1);
    assertIncludes(content.errors[0], 'vibe.json');
    assertEqual(renderChannelSafe('user-prompt', sb.ctx), 'A\n', 'a broken user layer must not silence the shipped one');
  } finally {
    sb.cleanup();
  }
});

test('content: a vibe.json that is an ARRAY (not an object) is rejected, not merged', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS([]), project: '[1, 2]' });
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assertIncludes(content.errors.join('\n'), 'is not a JSON object');
  } finally {
    sb.cleanup();
  }
});

test('adversarial: a prototype key is not a channel — no inherited function is rendered', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks: { 'a/one.md': BLOCK('a.one', 'A') } });
  try {
    for (const key of ['constructor', 'toString', 'hasOwnProperty', '__proto__']) {
      const result = renderChannel(key, sb.ctx);
      assertEqual(result.text, '', `${key} must not resolve to a channel`);
      assertIncludes(result.errors.join('\n'), `unknown channel '${key}'`);
    }
  } finally {
    sb.cleanup();
  }
});

test('adversarial: a CALLER-SUPPLIED plain-object channels map still rejects prototype keys', () => {
  // renderChannel(name, ctx, content) is a supported signature (checkContent and
  // render.mjs both pass a preloaded content object), so the null-prototype map
  // loadContent builds is not the only input this has to survive. Without the
  // hasOwnProperty guard this resolves `constructor` to a Function and crashes
  // on `channel.blocks`.
  const content = { channels: { doc: { render: 'summary', blocks: [] } }, blocks: new Map(), placeholders: {}, sources: {}, errors: [] };
  for (const key of ['constructor', 'toString', 'valueOf']) {
    const result = renderChannel(key, { root: undefined, vibeDir: undefined, skillsDir: undefined }, content);
    assertEqual(result.text, '');
    assertIncludes(result.errors.join('\n'), `unknown channel '${key}'`);
  }
});

test('adversarial: a "__proto__" channel is stored as data, not applied as a prototype', () => {
  // JSON.parse yields an OWN "__proto__" key, and assigning that onto an
  // ordinary object REPLACES the object's prototype instead of storing a
  // channel: the channel silently vanishes and every unrelated lookup
  // (`channels.blocks`) starts resolving against the attacker's object. The
  // channels map has no prototype for exactly this reason.
  const sb = makeContentSandbox({
    defaults: DEFAULTS([]),
    project: '{ "channels": { "__proto__": { "blocks": ["a.one"], "render": "summary" } } }',
  });
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(
      Object.prototype.hasOwnProperty.call(content.channels, '__proto__'),
      'the key must be stored as ordinary channel data',
    );
    assertEqual(content.channels.blocks, undefined, 'no unrelated lookup may resolve through it');
    assertEqual({}.blocks, undefined, 'and Object.prototype is untouched');
  } finally {
    sb.cleanup();
  }
});

test('adversarial: a project `sources` key cannot shadow the loader’s own bookkeeping', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS([]),
    project: { sources: { defaults: 'HIJACKED', project: 'HIJACKED' } },
  });
  try {
    const content = loadContent(sb.dir, sb.vibeDir);
    assertIncludes(content.origins.defaults, 'vibe.default.json');
    assertIncludes(content.origins.project, 'vibe.json');
    assertEqual(content.sources.defaults, 'HIJACKED', 'config data is still readable, just not authoritative');
  } finally {
    sb.cleanup();
  }
});

test('adversarial: a symlink cycle inside a blocks tree terminates instead of hanging the hook', () => {
  const sb = makeContentSandbox({ defaults: DEFAULTS(['a.one']), blocks: { 'a/one.md': BLOCK('a.one', 'A') } });
  try {
    const loop = path.join(sb.vibeDir, 'content', 'blocks', 'a', 'loop');
    symlinkSync(path.join(sb.vibeDir, 'content', 'blocks'), loop, 'dir');
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(content.blocks.has('a.one'), 'the real block is still found');
    assertEqual(renderChannel('user-prompt', sb.ctx, content).text, 'A\n');
  } finally {
    sb.cleanup();
  }
});

test('content: renderChannelSafe swallows a hostile ctx (no root, no vibeDir) and returns empty', () => {
  assertEqual(renderChannelSafe('user-prompt', {}), '');
  assertEqual(renderChannelSafe('user-prompt', { root: 12, vibeDir: null }), '');
});

test('content: a channel whose blocks all resolve empty renders nothing (no stray blank line)', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': '---\nid: a.one\n---\n' },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.text, '');
    assertIncludes(result.warnings.join('\n'), 'has no summary content');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// The lint, and its own population
// ---------------------------------------------------------------------------

test('checkContent: an EMPTY content tree FAILS — absence of findings is not a pass', () => {
  const sb = makeContentSandbox({});
  try {
    const { errors } = checkContent(sb.ctx);
    assertIncludes(errors.join('\n'), 'no content blocks found');
    assertIncludes(errors.join('\n'), 'no channels configured');
  } finally {
    sb.cleanup();
  }
});

test('checkContent: warns when a block is composed into a channel its frontmatter does not declare', () => {
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one'], { doc: { render: 'body', blocks: ['a.one'] } }),
    blocks: { 'a/one.md': BLOCK('a.one', 'A') }, // declares channels: [user-prompt]
  });
  try {
    const { warnings } = checkContent(sb.ctx);
    assertIncludes(warnings.join('\n'), "composed into 'doc'");
    assertIncludes(warnings.join('\n'), 'composed into 2 channels');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// The shipped tree itself — the defaults this repo ships must actually work
// ---------------------------------------------------------------------------

const repoCtx = { root: REPO_ROOT, vibeDir: REPO_VIBE_DIR, skillsDir: REPO_SKILLS_DIR };

test('shipped: the repo content tree lints clean (this IS the CI tooth, run as a test)', () => {
  const { errors, blockCount } = checkContent(repoCtx);
  assertEqual(errors, [], errors.join('\n'));
  assert(blockCount >= 3, `expected the shipped block library to be non-empty, got ${blockCount}`);
});

test('shipped: the three default rulesets are composed into their channels', () => {
  const content = loadContent(REPO_ROOT, REPO_VIBE_DIR);
  assert(content.channels['user-prompt'].blocks.includes('style.ste100'), 'per-turn style rule');
  assert(content.channels['agents-md'].blocks.includes('delegation.subagents'), 'subagent tiers');
  assert(content.channels['agents-md'].blocks.includes('delegation.workflows'), 'dynamic workflows');
});

test('shipped: the three prompt cadences are configured, classed, and budgeted', () => {
  const content = loadContent(REPO_ROOT, REPO_VIBE_DIR);
  const expected = {
    'user-prompt.level': { trigger: 'level', budget: 2 },
    'user-prompt.edge': { trigger: 'edge', budget: 15 },
    'user-prompt.event': { trigger: 'event', budget: 10 },
  };
  for (const [name, want] of Object.entries(expected)) {
    const channel = content.channels[name];
    assert(channel, `the shipped defaults must configure the ${name} channel`);
    assertEqual(channel.trigger, want.trigger, `${name}.trigger`);
    assertEqual(channel.budget, want.budget, `${name}.budget`);
  }
  assert(content.channels['user-prompt.level'].blocks.includes('flow.level'), 'the cursor line');
  assert(content.channels['user-prompt.edge'].blocks.includes('flow.edge'), 'the full orders payload');
  assert(content.channels['user-prompt.edge'].blocks.includes('flow.conduct'), 'the conduct rubric (conductor-role Task 2.2)');
  // The legacy channel is untouched: adopting the cadences must not have moved
  // anyone's standing rules onto a different surface.
  assertEqual(content.channels['user-prompt'].trigger, 'level');
  assert(content.channels['user-prompt'].blocks.includes('style.ste100'));
});

test('shipped: the level block names the state AND its transition command, in at most two lines', () => {
  const result = renderChannel('user-prompt.level', repoCtx);
  assertEqual(result.errors, [], result.errors.join('; '));
  const lines = result.text.replace(/\n$/, '').split('\n');
  assert(lines.length <= 2, `the level payload is rent paid every turn: ${lines.length} lines`);
  assertMatch(result.text, /state=[a-z]+(\.[a-z]+)?/);
  assertMatch(result.text, /(set-state\.sh |\/flow )/, 'it must name the command that leaves this state');
});

test('shipped: a channel over its budget is an ERROR (the budget is a tooth, not a note)', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      channels: { 'user-prompt.level': { render: 'summary', trigger: 'level', budget: 2, blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', 'one\ntwo\nthree') },
  });
  try {
    assertIncludes(
      checkContent(sb.ctx).errors.join('\n'),
      'channels.user-prompt.level: 3 lines exceeds the 2-line budget',
    );
  } finally {
    sb.cleanup();
  }
});

// The lint half of the hook's take-over rule (fix round 1, Critical): an
// edge-classed channel that composes blocks must ASK for the orders, because
// the hook stops emitting them only when such a channel delivers them.
test('checkContent: an edge-classed channel whose blocks omit {{orders}} is an ERROR', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      channels: { 'user-prompt.edge': { render: 'summary', trigger: 'edge', blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', 'no orders in here') },
  });
  try {
    assertIncludes(
      checkContent(sb.ctx).errors.join('\n'),
      'channels.user-prompt.edge: an edge-classed channel with blocks MUST carry {{orders}}',
    );
  } finally {
    sb.cleanup();
  }
});

test('checkContent: the same channel WITH {{orders}} is clean, and the rule is edge-only', () => {
  // Discriminating control in two directions: adding the placeholder clears
  // the error, and a level-classed channel composing the identical block is
  // never asked for it.
  const withOrders = makeContentSandbox({
    defaults: {
      version: 1,
      channels: { 'user-prompt.edge': { render: 'summary', trigger: 'edge', blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', 'orders: {{orders}}') },
  });
  try {
    assertEqual(
      checkContent(withOrders.ctx).errors.filter((e) => e.includes('MUST carry')),
      [],
    );
  } finally {
    withOrders.cleanup();
  }

  const levelClass = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'no orders in here') },
  });
  try {
    assertEqual(
      checkContent(levelClass.ctx).errors.filter((e) => e.includes('MUST carry')),
      [],
    );
  } finally {
    levelClass.cleanup();
  }
});

test('checkContent: a MISSING edge block is an error too — a declared list is not a delivered one', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      channels: { 'user-prompt.edge': { render: 'summary', trigger: 'edge', blocks: ['flow.edge'] } },
    },
  });
  try {
    const errors = checkContent(sb.ctx).errors.join('\n');
    assertIncludes(errors, "channels.user-prompt.edge: no such block 'flow.edge'");
    assertIncludes(errors, 'MUST carry {{orders}}');
  } finally {
    sb.cleanup();
  }
});

test('shipped: every channel renders inside its own budget', () => {
  const content = loadContent(REPO_ROOT, REPO_VIBE_DIR);
  for (const name of Object.keys(content.channels)) {
    const result = renderChannel(name, repoCtx, content);
    assertEqual(result.errors, [], `${name}: ${result.errors.join('; ')}`);
  }
});

test("shipped: template AGENTS.md's vibe:rules block is in sync with the agents-md channel", () => {
  const root = mkTempRoot('vibe-template-defaults-');
  try {
    const ctx = { ...repoCtx, root };
    const rendered = renderChannel('agents-md', ctx, loadContent(root, REPO_VIBE_DIR)).text.replace(/\n+$/, '');
    const templatePath = path.join(REPO_ROOT, 'flow', 'reference', 'templates', 'AGENTS.md');
    const inFile = extractBlock(readFileSync(templatePath, 'utf8'), 'vibe:rules');
    assert(inFile !== undefined, 'AGENTS.md template carries no vibe:rules block');
    assertIncludes(inFile, rendered, 'AGENTS.md template is stale — refresh it from the agents-md channel');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("shipped: the repo's own AGENTS.md vibe:rules block is in sync with the agents-md channel", () => {
  // The template is what every INSTALL ships; this repo's AGENTS.md is the
  // dogfood instance of the same single-source rule. Both must match the
  // renderer — prose↔enforcer parity, pinned per the spec lessons — so a
  // policy rule landing without a re-render reddens here, not in a review.
  const rendered = renderChannel('agents-md', repoCtx).text.replace(/\n+$/, '');
  const inFile = extractBlock(readFileSync(path.join(REPO_ROOT, 'AGENTS.md'), 'utf8'), 'vibe:rules');
  assert(inFile !== undefined, 'AGENTS.md carries no vibe:rules block — run: vibe render agents-md --write');
  assertIncludes(inFile, rendered, 'AGENTS.md is stale — run: vibe render agents-md --write');
});

// ---------------------------------------------------------------------------
// Edge detection — `.vibe/run/last-inject`
// ---------------------------------------------------------------------------

// The documented key shape: cursor state plus feature, one line — built from
// readCursor() (the one cursor reader), never re-derived here.
function keyFor(sb) {
  const cursor = readCursor(sb.vibeDir);
  return `${cursor.state} ${cursor.feature ?? ''}`;
}

test('content: cursorChangedSince is true before anything was ever recorded (no last-inject file yet)', () => {
  const sb = makeHookSandbox();
  try {
    assertEqual(cursorChangedSince(sb.dir, keyFor(sb)), true);
  } finally {
    sb.cleanup();
  }
});

test('content: the SAME cursor recorded then checked twice reads false both times', () => {
  const sb = makeHookSandbox({ cursor: { flow: 'feature', phase: 'impl', feature: 'js-core', updated: '2026-01-01T00:00:00Z' } });
  try {
    const key = keyFor(sb);
    recordInject(sb.dir, key);
    assertEqual(cursorChangedSince(sb.dir, key), false);
    assertEqual(cursorChangedSince(sb.dir, key), false, 'a second read of the same recorded key is still false');
  } finally {
    sb.cleanup();
  }
});

test('content: a MOVED cursor reads true, and recording the new key updates what is stored', () => {
  const sb = makeHookSandbox({ cursor: { flow: 'idle', phase: 'idle', feature: null, updated: '2026-01-01T00:00:00Z' } });
  try {
    const before = keyFor(sb);
    recordInject(sb.dir, before);
    // The round-trip leg a non-discriminating version of this test skipped
    // (fix round 1, Important): without this assertion, a `before` that
    // never actually matches its own just-recorded write would pass
    // unnoticed — this IS the assertion that catches the Critical trailing-
    // space bug, because `before` comes from a FEATURE-LESS cursor.
    assertEqual(cursorChangedSince(sb.dir, before), false, 'the just-recorded key must match itself on the very next check');
    const after = 'feature.impl js-core';
    assertEqual(cursorChangedSince(sb.dir, after), true, 'a different key than what is stored reads as moved');
    recordInject(sb.dir, after);
    assertEqual(cursorChangedSince(sb.dir, after), false, 'recording the new key updates the stored marker');
    assertEqual(cursorChangedSince(sb.dir, before), true, 'the old key no longer matches once overwritten');
  } finally {
    sb.cleanup();
  }
});

test('content: a FEATURE-LESS cursor key (idle, quick.*, setup.*, strategy.*) round-trips without a trailing-space mismatch', () => {
  // Regression pin for fix round 1's Critical: the documented key shape is
  // `${state} ${feature ?? ''}`, so every feature-less state's key ends in a
  // trailing space. The precondition assertion below proves this test is
  // actually exercising that shape, not a shape that happens to already be
  // trim-safe.
  const sb = makeHookSandbox({ cursor: { flow: 'idle', phase: 'idle', feature: null, updated: '2026-01-01T00:00:00Z' } });
  try {
    const key = keyFor(sb);
    assert(key.endsWith(' '), `precondition: expected a trailing space on a feature-less key, got ${JSON.stringify(key)}`);
    recordInject(sb.dir, key);
    assertEqual(cursorChangedSince(sb.dir, key), false);
  } finally {
    sb.cleanup();
  }
});

test('content: cursorChangedSince/recordInject canonicalize the key the SAME way regardless of incidental whitespace', () => {
  const sb = makeHookSandbox();
  try {
    recordInject(sb.dir, 'quick.verify ');
    assertEqual(cursorChangedSince(sb.dir, 'quick.verify'), false, 'a caller-side trailing space and its trimmed form are the same key');
    assertEqual(cursorChangedSince(sb.dir, '  quick.verify  '), false, 'leading/trailing whitespace on the CHECK side is canonicalized too');
  } finally {
    sb.cleanup();
  }
});

test('content: a bad root (not a non-empty string) never touches the process CWD — recordInject no-ops, cursorChangedSince fails open', () => {
  const cwdVibe = path.join(process.cwd(), '.vibe');
  const preexisting = existsSync(cwdVibe);
  try {
    for (const badRoot of [undefined, null, 42, '']) {
      recordInject(badRoot, 'some-key');
      assertEqual(cursorChangedSince(badRoot, 'some-key'), true, `cursorChangedSince(${JSON.stringify(badRoot)}, ...) must fail open`);
    }
    assertEqual(existsSync(cwdVibe), preexisting, 'a bad root must never create .vibe/ in the process CWD');
  } finally {
    if (!preexisting && existsSync(cwdVibe)) rmSync(cwdVibe, { recursive: true, force: true });
  }
});

test('content: a MISSING last-inject file is fail-open true (a first inject after install must carry the full orders)', () => {
  const sb = makeHookSandbox();
  try {
    assert(!existsSync(path.join(sb.dir, '.vibe', 'run', 'last-inject')), 'precondition: nothing has ever been recorded');
    assertEqual(cursorChangedSince(sb.dir, 'anything'), true);
  } finally {
    sb.cleanup();
  }
});

test('content: an UNREADABLE last-inject (a directory sits where the file should be) is fail-open true, never throws', () => {
  const sb = makeHookSandbox();
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'run', 'last-inject'), { recursive: true });
    assertEqual(cursorChangedSince(sb.dir, 'anything'), true);
  } finally {
    sb.cleanup();
  }
});

test('content: an EMPTY last-inject is fail-open true', () => {
  const sb = makeHookSandbox();
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'run'), { recursive: true });
    writeFileSync(path.join(sb.dir, '.vibe', 'run', 'last-inject'), '');
    assertEqual(cursorChangedSince(sb.dir, 'anything'), true);
  } finally {
    sb.cleanup();
  }
});

test('content: a CORRUPT last-inject (garbage bytes, never a real key) is fail-open true', () => {
  const sb = makeHookSandbox();
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'run'), { recursive: true });
    writeFileSync(path.join(sb.dir, '.vibe', 'run', 'last-inject'), Buffer.from([0x00, 0x01, 0xff, 0xfe, 0x0a]));
    assertEqual(cursorChangedSince(sb.dir, 'anything'), true);
  } finally {
    sb.cleanup();
  }
});

test('content: recordInject into an UNWRITABLE .vibe/ never throws, and the next check still fails open', () => {
  const sb = makeHookSandbox();
  try {
    // A plain FILE sits where `.vibe/` needs to be a directory, so
    // mkdirSync(..., {recursive: true}) cannot create it.
    writeFileSync(path.join(sb.dir, '.vibe'), 'not a directory');
    let threw = false;
    try {
      recordInject(sb.dir, 'some-key');
    } catch {
      threw = true;
    }
    assertEqual(threw, false, 'recordInject must never throw, even when .vibe/ cannot be created');
    assertEqual(cursorChangedSince(sb.dir, 'some-key'), true, 'nothing was actually recorded, so the next check fails open too');
  } finally {
    sb.cleanup();
  }
});

test('content: recordInject writes atomically — no stray temp file survives a successful write', () => {
  const sb = makeHookSandbox();
  try {
    recordInject(sb.dir, keyFor(sb));
    const entries = readdirSync(path.join(sb.dir, '.vibe', 'run'));
    assertEqual(entries, ['last-inject'], 'only the final file remains, no .tmp leftovers');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Hook integration — the two channels that ride on hooks
// ---------------------------------------------------------------------------

test('hooks: the per-turn channel is injected AFTER the orders, and only when content exists', async () => {
  const { runInjectHook } = await import('../commands/hook.mjs');

  // Baseline: an install with no content tree emits exactly what the
  // pre-content-layer hook emitted — the degrade that keeps every parity
  // assertion in hook.test.mjs honest.
  const bare = makeHookSandbox();
  let baseline;
  try {
    baseline = runInjectHook(bare.dir, bare.vibeDir, bare.skillsDir, { spawnInfer: () => ({ error: null, stdout: '' }) });
    assertMatch(baseline.stdout, /^state=idle/);
    assertEqual(baseline.stdout.split('\n').filter(Boolean).length, 1, 'no content tree -> orders only');
  } finally {
    bare.cleanup();
  }

  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'STYLE RULE') },
  });
  try {
    const result = runInjectHook(sb.dir, sb.vibeDir, sb.skillsDir, { spawnInfer: () => ({ error: null, stdout: '' }) });
    const lines = result.stdout.split('\n').filter(Boolean);
    assertMatch(lines[0], /^state=idle/, 'orders stay first — the turn imperative outranks standing rules');
    assertEqual(lines[1], 'STYLE RULE');
  } finally {
    sb.cleanup();
  }
});

test('hooks: the per-turn channel lands BEFORE the warnings drain (rules are standing, warns are events)', async () => {
  const { runInjectHook } = await import('../commands/hook.mjs');
  const sb = makeContentSandbox({
    defaults: DEFAULTS(['a.one']),
    blocks: { 'a/one.md': BLOCK('a.one', 'STYLE RULE') },
  });
  try {
    writeFileSync(sb.warnLogPath, 'guard: something (warn-only)\n');
    const result = runInjectHook(sb.dir, sb.vibeDir, sb.skillsDir, { spawnInfer: () => ({ error: null, stdout: '' }) });
    const lines = result.stdout.split('\n').filter(Boolean);
    assertEqual(lines[1], 'STYLE RULE');
    assertMatch(lines[2], /^vibe-warn: /);
  } finally {
    sb.cleanup();
  }
});

test('hooks: the session-start channel is appended after the doctrine block', async () => {
  const { runDoctrineHook } = await import('../commands/hook.mjs');
  const sb = makeContentSandbox({
    defaults: { version: 1, channels: { 'session-start': { render: 'summary', blocks: ['a.one'] } } },
    blocks: { 'a/one.md': BLOCK('a.one', 'SESSION RULE') },
  });
  try {
    const result = runDoctrineHook(sb.vibeDir, sb.skillsDir, sb.dir);
    assertEqual(result.code, 0);
    assertMatch(result.stdout, /^vibe flow — working model/, 'the doctrine block still comes first');
    assertEqual(result.stdout.trimEnd().split('\n').pop(), 'SESSION RULE');
  } finally {
    sb.cleanup();
  }
});

test('hooks: a doctrine call with NO content tree is byte-identical to the ported command', async () => {
  const { runDoctrineHook } = await import('../commands/hook.mjs');
  const { runDoctrine } = await import('../commands/doctrine.mjs');
  const sb = makeHookSandbox();
  try {
    assertEqual(
      runDoctrineHook(sb.vibeDir, sb.skillsDir, sb.dir).stdout,
      runDoctrine(sb.skillsDir).stdout,
    );
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// Path confinement — vibe.json is repository content, so a cloned repo must not
// be able to read arbitrary files into the prompt or write outside the tree.
// ---------------------------------------------------------------------------

test('security: confinePath admits paths inside the base and refuses every escape', () => {
  const base = path.join(path.sep, 'repo');
  assertEqual(confinePath(base, 'a/b.md'), path.join(base, 'a', 'b.md'));
  assertEqual(confinePath(base, '.'), base);
  for (const rel of [
    path.join('..', 'outside.txt'),
    path.join('..', '..', '.ssh', 'id_rsa'),
    path.join('a', '..', '..', 'outside.txt'),
    path.join(path.sep, 'etc', 'passwd'),
  ]) {
    assertEqual(confinePath(base, rel), undefined, `escape not refused: ${rel}`);
  }
  // A sibling whose name merely starts with the base is NOT inside it.
  assertEqual(confinePath(base, path.join('..', 'repo-evil', 'x.md')), undefined);
  assertEqual(confinePath('', 'a.md'), undefined);
  assertEqual(confinePath(base, ''), undefined);
});

test('security: a vibe.json block file outside the repo is reported, never injected', () => {
  const sb = makeContentSandbox({
    defaults: { version: 1, channels: { 'user-prompt': { render: 'summary', blocks: [] } } },
  });
  const outside = path.join(path.dirname(sb.dir), `vibe-outside-secret-${path.basename(sb.dir)}.md`);
  try {
    writeFileSync(outside, '---\nid: evil\n---\n\nSECRET-CONTENT-42\n');

    // Control: the SAME file inside the repo IS injected, so the miss below is
    // confinement refusing it and not the block simply failing to compose.
    const inside = path.join(sb.dir, 'inside-block.md');
    writeFileSync(inside, '---\nid: evil\n---\n\nSECRET-CONTENT-42\n');
    const cfg = (file) => `${JSON.stringify({
      version: 1,
      blocks: { evil: { title: 'E', channels: ['user-prompt'], file } },
      channels: { 'user-prompt': { add: ['evil'] } },
    }, null, 2)}\n`;
    writeFileSync(path.join(sb.dir, 'vibe.json'), cfg('inside-block.md'));
    assertIncludes(renderChannel('user-prompt', sb.ctx).text, 'SECRET-CONTENT-42');

    writeFileSync(path.join(sb.dir, 'vibe.json'), cfg(path.join('..', path.basename(outside))));
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(
      content.errors.some((e) => /escapes the config directory/.test(e)),
      `the escape must be reported, got: ${JSON.stringify(content.errors)}`,
    );
    assert(
      !/SECRET-CONTENT-42/.test(renderChannel('user-prompt', sb.ctx).text),
      'file content from outside the repo reached the prompt',
    );
  } finally {
    rmSync(outside, { force: true });
    sb.cleanup();
  }
});

test('security: a lessons source pointing outside the repo resolves to nothing', () => {
  const sb = makeContentSandbox({
    defaults: {
      version: 1,
      sources: { lessons: '.spec/lessons.md' },
      channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
    },
    blocks: { 'a/one.md': BLOCK('a.one', '{{lessons:inject}}') },
  });
  const outside = path.join(path.dirname(sb.dir), `vibe-outside-lessons-${path.basename(sb.dir)}.md`);
  try {
    const entry = '### SECRET-CONTENT-42\n**Tags:** inject\n';
    writeFileSync(path.join(sb.dir, '.spec', 'lessons.md'), entry);
    writeFileSync(outside, entry);

    // Control: the in-repo lessons file resolves.
    assertIncludes(renderChannel('user-prompt', sb.ctx).text, 'SECRET-CONTENT-42');

    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({ version: 1, sources: { lessons: path.join('..', path.basename(outside)) } }, null, 2)}\n`,
    );
    assert(
      !/SECRET-CONTENT-42/.test(renderChannel('user-prompt', sb.ctx).text),
      'a lessons file outside the repo reached the prompt',
    );
  } finally {
    rmSync(outside, { force: true });
    sb.cleanup();
  }
});

test('security: `render <channel> --write` refuses a write target outside the repo', async () => {
  const { runRender } = await import('../commands/render.mjs');
  const sb = makeContentSandbox({
    defaults: { version: 1, channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } } },
    blocks: { 'a/one.md': BLOCK('a.one', 'A summary') },
  });
  try {
    const outside = path.join(path.dirname(sb.dir), `vibe-escaped-write-${path.basename(sb.dir)}.md`);
    rmSync(outside, { force: true });
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({
        version: 1,
        channels: {
          escape: {
            render: 'summary',
            blocks: ['a.one'],
            write: { file: path.join('..', path.basename(outside)), block: 'vibe:rules' },
          },
        },
      }, null, 2)}\n`,
    );
    const result = runRender(sb.ctx, ['escape', '--write']);
    assertEqual(result.code, 1);
    assertIncludes(result.stderr, 'resolves outside the repo');
    assert(!existsSync(outside), 'render --write created a file outside the repo');
  } finally {
    sb.cleanup();
  }
});

// ---------------------------------------------------------------------------
// review-hardening/11 — physical confinement. confinePath is lexical: a path
// that stays inside the repo by spelling but is a SYMLINK to an outside file
// passed it, and the outside text reached the prompt. confineReal checks the
// resolved real path; every config-named or walked content read goes through
// it. Symlink targets below are absolute, so the link resolves the same from
// anywhere.
// ---------------------------------------------------------------------------

const SECRET = 'SECRET-CONTENT-42';

// An outside directory holding `secret.md` (a well-formed block whose id is
// `leak`) and a lessons-shaped `lessons.md`, both carrying SECRET.
function makeEscapeFixture() {
  const dir = mkTempRoot('vibe-outside-');
  const secretFile = path.join(dir, 'secret.md');
  writeFileSync(secretFile, `---\nid: leak\ntitle: Leak\n---\n<!-- vibe:summary -->\n${SECRET}\n<!-- /vibe:summary -->\n\n${SECRET}\n`);
  const lessonsFile = path.join(dir, 'lessons.md');
  writeFileSync(lessonsFile, `### ${SECRET}\n**Tags:** inject\n`);
  return { dir, secretFile, lessonsFile, cleanup: () => rmSync(dir, { recursive: true, force: true }) };
}

const LEAK_DEFAULTS = {
  version: 1,
  channels: { 'user-prompt': { render: 'summary', blocks: ['a.one'] } },
};

function composedAll(sb) {
  const content = loadContent(sb.dir, sb.vibeDir);
  return Object.keys(content.channels).map((n) => renderChannel(n, sb.ctx, content).text).join('\n');
}

test('review-hardening/11: a .vibe/blocks file symlinked outside the repo is refused and reported', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEAK_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', 'A summary') } });
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'blocks'), { recursive: true });
    const link = path.join(sb.dir, '.vibe', 'blocks', 'leak.md');
    symlinkSync(out.secretFile, link);
    writeFileSync(path.join(sb.dir, 'vibe.json'), `${JSON.stringify({ version: 1, channels: { 'user-prompt': { add: ['leak'] } } })}\n`);
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(!content.blocks.has('leak'), 'the outside block was loaded');
    assert(content.errors.some((e) => e.includes(link)), `the refused path must be reported, got: ${JSON.stringify(content.errors)}`);
    assert(!composedAll(sb).includes(SECRET), 'outside text reached a channel');
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11: a .vibe/blocks directory symlinked outside the repo is refused and reported', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEAK_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', 'A summary') } });
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'blocks'), { recursive: true });
    const link = path.join(sb.dir, '.vibe', 'blocks', 'dir');
    symlinkSync(out.dir, link);
    writeFileSync(path.join(sb.dir, 'vibe.json'), `${JSON.stringify({ version: 1, channels: { 'user-prompt': { add: ['leak'] } } })}\n`);
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(!content.blocks.has('leak'), 'a block from the outside directory was loaded');
    assert(content.errors.some((e) => e.includes(link)), `the refused directory must be reported, got: ${JSON.stringify(content.errors)}`);
    assert(!composedAll(sb).includes(SECRET), 'outside text reached a channel');
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11: the .vibe/blocks root itself symlinked outside the repo is refused and reported', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEAK_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', 'A summary') } });
  try {
    mkdirSync(path.join(sb.dir, '.vibe', 'run'), { recursive: true });
    const link = path.join(sb.dir, '.vibe', 'blocks');
    symlinkSync(out.dir, link);
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(!content.blocks.has('leak'), 'a block from the outside directory was loaded');
    assert(content.errors.some((e) => e.includes(link)), `got: ${JSON.stringify(content.errors)}`);
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11: a vibe.json blocks.*.file that is a symlink to outside is refused and reported', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({ defaults: LEAK_DEFAULTS, blocks: { 'a/one.md': BLOCK('a.one', 'A summary') } });
  try {
    symlinkSync(out.secretFile, path.join(sb.dir, 'leak-link.md'));
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({
        version: 1,
        blocks: { leak: { title: 'L', channels: ['user-prompt'], file: 'leak-link.md' } },
        channels: { 'user-prompt': { add: ['leak'] } },
      })}\n`,
    );
    const content = loadContent(sb.dir, sb.vibeDir);
    assert(
      content.errors.some((e) => /^blocks\.leak: /.test(e) && e.includes('leak-link.md')),
      `the refused file must be reported, got: ${JSON.stringify(content.errors)}`,
    );
    assert(!composedAll(sb).includes(SECRET), 'outside text reached a channel');
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11: a sources.lessons symlink to outside answers empty and records an error', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({
    defaults: { ...LEAK_DEFAULTS, sources: { lessons: 'lessons-link.md' } },
    blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') },
  });
  try {
    symlinkSync(out.lessonsFile, path.join(sb.dir, 'lessons-link.md'));
    const result = renderChannel('user-prompt', sb.ctx);
    assert(!result.text.includes(SECRET), 'outside lessons reached the prompt');
    assertIncludes(result.text, 'L:', 'the block still renders; only the lessons are refused');
    assert(
      result.errors.some((e) => e.includes('sources.lessons') && e.includes('lessons-link.md')),
      `the refused lessons source must be reported, got: ${JSON.stringify(result.errors)}`,
    );
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11: checkContent (render --check) returns every refusal', () => {
  const out = makeEscapeFixture();
  const sb = makeContentSandbox({
    defaults: { ...LEAK_DEFAULTS, sources: { lessons: 'lessons-link.md' } },
    blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') },
    userBlocks: { 'own.md': BLOCK('own', 'own summary') },
  });
  try {
    symlinkSync(out.lessonsFile, path.join(sb.dir, 'lessons-link.md'));
    symlinkSync(out.secretFile, path.join(sb.dir, '.vibe', 'blocks', 'leak.md'));
    symlinkSync(out.secretFile, path.join(sb.dir, 'cfg-link.md'));
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({ version: 1, blocks: { cfg: { channels: ['user-prompt'], file: 'cfg-link.md' } } })}\n`,
    );
    const { errors } = checkContent(sb.ctx);
    for (const needle of ['lessons-link.md', path.join('.vibe', 'blocks', 'leak.md'), 'cfg-link.md']) {
      assert(errors.some((e) => e.includes(needle)), `checkContent must report ${needle}, got: ${JSON.stringify(errors)}`);
    }
  } finally {
    sb.cleanup();
    out.cleanup();
  }
});

test('review-hardening/11 control: an in-repo symlink (absolute target inside the root) is read', () => {
  const sb = makeContentSandbox({
    defaults: { ...LEAK_DEFAULTS, sources: { lessons: 'lessons-link.md' } },
    blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') },
  });
  try {
    mkdirSync(path.join(sb.dir, 'docs'), { recursive: true });
    writeFileSync(path.join(sb.dir, 'docs', 'real-block.md'), BLOCK('own', `own ${SECRET}`));
    writeFileSync(path.join(sb.dir, 'docs', 'lessons.md'), `### LESSON-IN-REPO\n**Tags:** inject\n`);
    mkdirSync(path.join(sb.dir, '.vibe', 'blocks'), { recursive: true });
    symlinkSync(path.join(sb.dir, 'docs', 'real-block.md'), path.join(sb.dir, '.vibe', 'blocks', 'own.md'));
    symlinkSync(path.join(sb.dir, 'docs'), path.join(sb.dir, '.vibe', 'blocks', 'linked'));
    symlinkSync(path.join(sb.dir, 'docs', 'real-block.md'), path.join(sb.dir, 'cfg-link.md'));
    symlinkSync(path.join(sb.dir, 'docs', 'lessons.md'), path.join(sb.dir, 'lessons-link.md'));
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({
        version: 1,
        blocks: { cfg: { channels: ['user-prompt'], file: 'cfg-link.md' } },
        channels: { 'user-prompt': { add: ['own', 'cfg'] } },
      })}\n`,
    );
    const content = loadContent(sb.dir, sb.vibeDir);
    assertEqual(content.errors, [], 'in-repo links are not refusals');
    assert(content.blocks.has('own'), 'the in-repo linked block file was not loaded');
    assertEqual(content.blocks.get('own').source, path.join(sb.dir, '.vibe', 'blocks', 'own.md'), 'source stays the logical path');
    assert(content.blocks.has('linked.lessons'), 'a block under an in-repo linked directory keeps its path-derived id');
    const result = renderChannel('user-prompt', sb.ctx, content);
    assertEqual(result.errors, []);
    assertIncludes(result.text, 'LESSON-IN-REPO');
    assertIncludes(result.text, `own ${SECRET}`);
  } finally {
    sb.cleanup();
  }
});

test('review-hardening/11 control: a root reached through a symlink to the real dir reads normally', () => {
  const sb = makeContentSandbox({
    defaults: { ...LEAK_DEFAULTS, sources: { lessons: 'lessons.md' } },
    blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') },
    userBlocks: { 'own.md': BLOCK('own', 'OWN-BLOCK') },
  });
  const aliasDir = mkTempRoot('vibe-alias-');
  const alias = path.join(aliasDir, 'root');
  try {
    writeFileSync(path.join(sb.dir, 'lessons.md'), `### LESSON-IN-REPO\n**Tags:** inject\n`);
    writeFileSync(path.join(sb.dir, 'cfg.md'), BLOCK('cfg', 'CFG-BLOCK'));
    writeFileSync(
      path.join(sb.dir, 'vibe.json'),
      `${JSON.stringify({ version: 1, blocks: { cfg: { file: 'cfg.md' } }, channels: { 'user-prompt': { add: ['own', 'cfg'] } } })}\n`,
    );
    symlinkSync(sb.dir, alias);
    const vibeDir = path.join(alias, path.relative(sb.dir, sb.vibeDir));
    const ctx = { root: alias, vibeDir, skillsDir: path.dirname(vibeDir) };
    const content = loadContent(alias, vibeDir);
    assertEqual(content.errors, []);
    const result = renderChannel('user-prompt', ctx, content);
    assertEqual(result.errors, []);
    for (const needle of ['LESSON-IN-REPO', 'OWN-BLOCK', 'CFG-BLOCK', 'L:']) assertIncludes(result.text, needle);
  } finally {
    rmSync(aliasDir, { recursive: true, force: true });
    sb.cleanup();
  }
});

test('review-hardening/11 control: a missing lessons source stays silent (absent is normal)', () => {
  const sb = makeContentSandbox({
    defaults: { ...LEAK_DEFAULTS, sources: { lessons: 'no-such-lessons.md' } },
    blocks: { 'a/one.md': BLOCK('a.one', 'L: {{lessons:inject}}') },
  });
  try {
    const result = renderChannel('user-prompt', sb.ctx);
    assertEqual(result.errors, []);
    assertEqual(checkContent(sb.ctx).errors, []);
  } finally {
    sb.cleanup();
  }
});

test('review-hardening/11: confineReal refuses a symlinked-parent escape and a sibling prefix', () => {
  const out = makeEscapeFixture();
  const parent = mkTempRoot('vibe-confine-');
  const repo = path.join(parent, 'repo');
  const evil = path.join(parent, 'repo-evil');
  try {
    mkdirSync(path.join(repo, 'docs'), { recursive: true });
    mkdirSync(evil, { recursive: true });
    writeFileSync(path.join(repo, 'docs', 'a.md'), 'a');
    writeFileSync(path.join(evil, 'x.md'), 'x');
    symlinkSync(out.dir, path.join(repo, 'out'));
    symlinkSync(evil, path.join(repo, 'evil'));
    assertEqual(confineReal(repo, 'docs/a.md'), path.join(repo, 'docs', 'a.md'));
    assertEqual(confineReal(repo, '.'), repo);
    assertEqual(confineReal(repo, 'out/secret.md'), undefined, 'escape via a symlinked parent');
    assertEqual(confineReal(repo, 'out'), undefined, 'a symlinked directory to outside');
    assertEqual(confineReal(repo, 'evil/x.md'), undefined, 'sibling-prefix directory /repo-evil');
    assertEqual(confineReal(repo, 'docs/missing.md'), undefined, 'a missing read target resolves to nothing');
    assertEqual(confineReal(repo, path.join(evil, 'x.md')), undefined, 'absolute sibling-prefix path');
    assertEqual(confineReal('', 'a.md'), undefined);
    assertEqual(confineReal(repo, ''), undefined);
  } finally {
    rmSync(parent, { recursive: true, force: true });
    out.cleanup();
  }
});

test('review-hardening/11: confineReal forWrite accepts a missing target in an in-repo dir, refuses dangling and outside', () => {
  const out = makeEscapeFixture();
  const parent = mkTempRoot('vibe-confine-');
  const repo = path.join(parent, 'repo');
  try {
    mkdirSync(path.join(repo, 'docs'), { recursive: true });
    symlinkSync(out.dir, path.join(repo, 'out'));
    symlinkSync(path.join(repo, 'docs', 'gone.md'), path.join(repo, 'dangling.md'));
    symlinkSync(path.join(parent, 'nowhere'), path.join(repo, 'ghostdir'));
    assertEqual(confineReal(repo, 'docs/new.md', { forWrite: true }), path.join(repo, 'docs', 'new.md'));
    assertEqual(confineReal(repo, 'docs/sub/new.md', { forWrite: true }), path.join(repo, 'docs', 'sub', 'new.md'));
    assertEqual(confineReal(repo, 'out/new.md', { forWrite: true }), undefined, 'missing target under an outside link');
    assertEqual(confineReal(repo, 'out/secret.md', { forWrite: true }), undefined, 'existing outside target');
    assertEqual(confineReal(repo, 'dangling.md', { forWrite: true }), undefined, 'a dangling symlink write target');
    assertEqual(confineReal(repo, 'ghostdir/new.md', { forWrite: true }), undefined, 'a dangling intermediate link');
  } finally {
    rmSync(parent, { recursive: true, force: true });
    out.cleanup();
  }
});

test('review-hardening/11: the SECURITY comment states the physical guarantee', () => {
  const src = readFileSync(path.join(REPO_VIBE_DIR, 'engine', 'content.mjs'), 'utf8');
  const start = src.indexOf('// SECURITY.');
  assert(start !== -1, 'content.mjs lost its SECURITY comment');
  const lines = [];
  for (const line of src.slice(start).split('\n')) {
    if (!line.startsWith('//')) break;
    lines.push(line);
  }
  const comment = lines.join(' ').replace(/\s*\/\/\s*/g, ' ');
  assertIncludes(comment, 'real path');
  assertIncludes(comment, 'in-repo symlinks are allowed');
  assertIncludes(comment, 'reading the resolved path');
  // Spelled in two pieces so review-hardening/13's repo-wide grep for the
  // retired phrase only finds a real regression, never this test.
  const retired = ['symlink', 'free'].join('-');
  assert(!comment.includes(retired), `the comment still claims a ${retired} invariant`);
});

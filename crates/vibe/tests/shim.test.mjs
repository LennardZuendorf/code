// Drives the OpenCode and OMP shims (payload/{opencode,omp}/vibe.ts) with fake host contexts and a
// MOCKED `vibe` binary (a shell script). Run: node --test crates/vibe/tests/shim.test.mjs
import test, { after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "payload");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "vibe-shim-"));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));

// The mock answers `hook <kind>` from MOCK_OUT_<KIND> / MOCK_CODE_<KIND> and logs argv + stdin.
const mock = path.join(tmp, "vibe");
fs.writeFileSync(
  mock,
  `#!/bin/sh
kind=$2
up=$(echo "$kind" | tr 'a-z-' 'A-Z_')
{ echo "ARGS $*"; cat; echo; } >> "$MOCK_LOG"
eval "out=\\$MOCK_OUT_$up; code=\\$MOCK_CODE_$up"
[ -n "$out" ] && printf '%s' "$out"
exit \${code:-0}
`,
  { mode: 0o755 },
);
const logFile = path.join(tmp, "calls.log");
process.env.MOCK_LOG = logFile;

// The OpenCode shim reads the store at runtime; point it at a temp store, never the real one.
const store = path.join(tmp, "store");
fs.mkdirSync(store);
fs.writeFileSync(path.join(store, "AGENTS.md"), "STORE-RULES\n");
fs.writeFileSync(
  path.join(store, "mcp.json"),
  JSON.stringify({
    mcpServers: {
      local: { command: "srv", args: ["--x", "${HOME}"], env: { K: "v" } },
      remote: { type: "http", url: "https://example.test/mcp" },
      other: { command: "nope", harnesses: ["claude"] },
    },
  }),
);
process.env.VIBE_STORE = store;

function calls() {
  if (!fs.existsSync(logFile)) return [];
  const out = [];
  let args = null;
  for (const line of fs.readFileSync(logFile, "utf8").split("\n")) {
    if (line.startsWith("ARGS ")) args = line.slice(5);
    else if (line.startsWith("{")) out.push({ args, payload: JSON.parse(line) });
  }
  return out;
}

function mockEnv(vars) {
  for (const key of Object.keys(process.env)) if (key.startsWith("MOCK_OUT_") || key.startsWith("MOCK_CODE_")) delete process.env[key];
  for (const [k, v] of Object.entries(vars)) process.env[k] = v;
  fs.rmSync(logFile, { force: true });
}

let seq = 0;
async function load(host, vibeBin = mock) {
  const text = fs
    .readFileSync(path.join(root, host, "vibe.ts"), "utf8")
    .replaceAll("{{vibe}}", vibeBin)
    .replaceAll("{{host}}", host)
    .replaceAll("{{version}}", "0.0.0-test");
  assert.ok(!text.includes("{{"), "every placeholder is rendered");
  const file = path.join(tmp, `${host}-${seq++}.mjs`);
  fs.writeFileSync(file, text);
  return (await import(pathToFileURL(file).href)).default;
}

const block = JSON.stringify({ decision: "block", reason: "guard says no" });
const ctxOut = (text) => JSON.stringify({ hookSpecificOutput: { hookEventName: "X", additionalContext: text } });

// --- OpenCode ----------------------------------------------------------------------------

function ocCtx() {
  const hooks = {};
  const ctx = {
    location: { directory: "/work/proj" },
    mcp: { transform() {} },
    session: { hook: (name, fn) => (hooks[name] = fn) },
    tool: { hook: (name, fn) => (hooks[name] = fn) },
  };
  return { ctx, hooks };
}

async function ocSetup(vibeBin) {
  const plugin = await load("opencode", vibeBin);
  assert.equal(plugin.id, "vibe");
  const { ctx, hooks } = ocCtx();
  plugin.setup(ctx);
  return hooks;
}

test("shim_blocks_tool_when_vibe_exits_2", async () => {
  mockEnv({ MOCK_OUT_PRE_TOOL: block, MOCK_CODE_PRE_TOOL: "2" });
  const hooks = await ocSetup();
  await assert.rejects(
    hooks["execute.before"]({ tool: "write", sessionID: "s1", input: { path: "/work/proj/docs/spec/lessons.md", content: "x" } }),
    /guard says no/,
  );
  const [call] = calls();
  assert.equal(call.args, "hook pre-tool --host opencode");
  assert.equal(call.payload.hook_event_name, "PreToolUse");
  assert.equal(call.payload.tool_name, "write");
  assert.equal(call.payload.cwd, "/work/proj");
  assert.equal(call.payload.tool_input.file_path, "/work/proj/docs/spec/lessons.md");

  // OMP: the same contract, returned as { block: true, reason }.
  const omp = await load("omp");
  const handlers = {};
  omp({ on: (name, fn) => (handlers[name] = fn) });
  const out = await handlers.tool_call({ toolName: "write", input: { path: "/w/a.md", content: "x" } }, { cwd: "/w" });
  assert.deepEqual(out, { block: true, reason: "guard says no" });
});

test("shim_blocks_a_patch_by_the_files_its_text_names", async () => {
  // The mock blocks every pre-tool call; the first call must already carry the patched file.
  mockEnv({ MOCK_OUT_PRE_TOOL: block, MOCK_CODE_PRE_TOOL: "2" });
  const hooks = await ocSetup();
  const patch = "*** Begin Patch\n*** Update File: docs/spec/lessons.md\n@@\n-a\n+b\n*** End Patch";
  await assert.rejects(hooks["execute.before"]({ tool: "apply_patch", input: { patchText: patch } }), /guard says no/);
  assert.equal(calls()[0].payload.tool_input.file_path, "docs/spec/lessons.md");

  // Every file of a multi-file patch is asked about, not only the first.
  mockEnv({});
  const two = "*** Update File: a.md\n*** Add File: b.md\n";
  await hooks["execute.before"]({ tool: "apply_patch", input: { patchText: two } });
  assert.deepEqual(calls().map((c) => c.payload.tool_input.file_path), ["a.md", "b.md"]);
});

test("shim_injects_context", async () => {
  mockEnv({
    MOCK_OUT_SESSION_START: ctxOut("DOCTRINE"),
    MOCK_OUT_PROMPT: ctxOut("ORDERS"),
    MOCK_OUT_POST_TOOL: ctxOut("VALIDATE"),
  });
  const hooks = await ocSetup();
  await hooks.prompt({ sessionID: "s1", prompt: { text: "hello" } });
  const system = [];
  await hooks.context({ sessionID: "s1", system });
  const texts = system.map((s) => s.text);
  assert.deepEqual(texts.map((t) => t.trim()), ["STORE-RULES", "DOCTRINE", "ORDERS"]);
  const kinds = calls().map((c) => c.args);
  assert.deepEqual(kinds, ["hook session-start --host opencode", "hook prompt --host opencode"]);
  assert.equal(calls()[1].payload.prompt, "hello");

  // The next model call of the turn keeps both without spawning again.
  const again = [];
  await hooks.context({ sessionID: "s1", system: again });
  assert.deepEqual(again.map((s) => s.text.trim()), ["STORE-RULES", "DOCTRINE", "ORDERS"]);
  assert.equal(calls().length, 2);

  // post-tool context is queued into the next model call, once.
  await hooks["execute.after"]({ tool: "edit", sessionID: "s1", status: "completed", input: { path: "/w/a.rs" } });
  const after = [];
  await hooks.context({ sessionID: "s1", system: after });
  assert.deepEqual(after.map((s) => s.text.trim()), ["STORE-RULES", "DOCTRINE", "ORDERS", "VALIDATE"]);
  const last = calls().at(-1);
  assert.equal(last.payload.hook_event_name, "PostToolUse");
  assert.equal(last.payload.tool_response.success, true);
  const once = [];
  await hooks.context({ sessionID: "s1", system: once });
  assert.deepEqual(once.map((s) => s.text.trim()), ["STORE-RULES", "DOCTRINE", "ORDERS"]);

  // OMP: session context rides the first prompt; later prompts carry only their own.
  const omp = await load("omp");
  const handlers = {};
  omp({ on: (name, fn) => (handlers[name] = fn) });
  const ctx = { cwd: "/w", ui: { notify() {} } };
  await handlers.session_start({}, ctx);
  const first = await handlers.before_agent_start({ reason: "prompt", prompt: "hi" }, ctx);
  assert.deepEqual(first, { message: { customType: "vibe", content: "DOCTRINE\n\nORDERS", display: false } });
  const second = await handlers.before_agent_start({ reason: "prompt", prompt: "again" }, ctx);
  assert.equal(second.message.content, "ORDERS");
  const result = await handlers.tool_result({ toolName: "edit", input: { path: "/w/a.rs" }, isError: false }, ctx);
  assert.deepEqual(result, { additionalContext: "VALIDATE" });
  assert.equal(await handlers.before_agent_start({ reason: "revive", prompt: "" }, ctx), undefined);
});

test("shim_honors_the_omp_stop_contract", async () => {
  mockEnv({ MOCK_OUT_STOP: block, MOCK_CODE_STOP: "2" });
  const omp = await load("omp");
  const handlers = {};
  omp({ on: (name, fn) => (handlers[name] = fn) });
  const out = await handlers.session_stop({ session_id: "sid", stop_hook_active: false }, { cwd: "/w" });
  assert.deepEqual(out, { decision: "block", reason: "guard says no" });
  const [call] = calls();
  assert.equal(call.args, "hook stop --host omp");
  assert.equal(call.payload.stop_hook_active, false);
  assert.equal(call.payload.session_id, "sid");
  await handlers.session_stop({ session_id: "sid", stop_hook_active: true }, { cwd: "/w" });
  assert.equal(calls()[1].payload.stop_hook_active, true);
  // The synthetic prompt omp builds from the block reason is not user input: no `prompt` event.
  const before = calls().length;
  await handlers.before_agent_start({ reason: "prompt", prompt: "guard says no" }, { cwd: "/w" });
  assert.equal(calls().filter((c) => c.args === "hook prompt --host omp").length, 0);
  assert.ok(calls().length >= before);
});

test("shim_fails_open_when_binary_missing", async () => {
  mockEnv({});
  const missing = path.join(tmp, "no-such-vibe");
  const hooks = await ocSetup(missing);
  await hooks.prompt({ sessionID: "s1", prompt: { text: "hello" } });
  const system = [];
  await hooks.context({ sessionID: "s1", system });
  // The store's instructions do not depend on the binary; nothing else is injected.
  assert.deepEqual(system.map((s) => s.text.trim()), ["STORE-RULES"]);
  await hooks["execute.before"]({ tool: "write", input: { path: "/w/a.md" } });
  await hooks["execute.after"]({ tool: "write", status: "completed", input: { path: "/w/a.md" } });

  const omp = await load("omp", missing);
  const handlers = {};
  omp({ on: (name, fn) => (handlers[name] = fn) });
  const ctx = { cwd: "/w" };
  await handlers.session_start({}, ctx);
  assert.equal(await handlers.before_agent_start({ reason: "prompt", prompt: "x" }, ctx), undefined);
  assert.equal(await handlers.tool_call({ toolName: "bash", input: { command: "ls" } }, ctx), undefined);
  assert.equal(await handlers.tool_result({ toolName: "bash", input: {}, isError: false }, ctx), undefined);
  assert.equal(await handlers.session_stop({ session_id: "s", stop_hook_active: false }, ctx), undefined);
});

test("opencode_shim_registers_store_mcp_servers", async () => {
  mockEnv({});
  const plugin = await load("opencode");
  const { ctx, hooks } = ocCtx();
  let edit;
  ctx.mcp.transform = (fn) => (edit = fn);
  plugin.setup(ctx);
  const sets = {};
  edit({ get: (n) => (n === "existing" ? {} : undefined), set: (n, v) => (sets[n] = v) });
  assert.deepEqual(sets.local, { type: "local", command: ["srv", "--x", process.env.HOME], environment: { K: "v" } });
  assert.deepEqual(sets.remote, { type: "remote", url: "https://example.test/mcp" });
  assert.equal(sets.other, undefined);
  assert.ok(hooks);
});

test("shim_fails_open_on_a_crash_or_garbage", async () => {
  // exit 1, exit 0 with garbage, exit 3: none of them blocks or injects.
  for (const vars of [
    { MOCK_OUT_PRE_TOOL: "boom", MOCK_CODE_PRE_TOOL: "1" },
    { MOCK_OUT_PRE_TOOL: "not json", MOCK_CODE_PRE_TOOL: "0" },
    { MOCK_OUT_PRE_TOOL: block, MOCK_CODE_PRE_TOOL: "3" },
  ]) {
    mockEnv(vars);
    const hooks = await ocSetup();
    await hooks["execute.before"]({ tool: "write", input: { path: "/w/a.md" } });
  }
  // A block with an unreadable body is still a block (exit 2 is the contract).
  mockEnv({ MOCK_OUT_PRE_TOOL: "garbage", MOCK_CODE_PRE_TOOL: "2" });
  const hooks = await ocSetup();
  await assert.rejects(hooks["execute.before"]({ tool: "write", input: { path: "/w/a.md" } }), /blocked by vibe/);
});

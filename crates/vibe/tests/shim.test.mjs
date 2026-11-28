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

// --- the store duties (ported from the deleted V1 store-plugin tests) -------------------------

const dirs = [];
after(() => dirs.forEach((d) => fs.rmSync(d, { recursive: true, force: true })));
function tmpDir(prefix) {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  dirs.push(d);
  return d;
}
function storeDir(files = {}) {
  const dir = tmpDir("vibe-shim-store-");
  for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), text);
  process.env.VIBE_STORE = dir;
  return dir;
}
const mcpFile = (servers) => ({ "mcp.json": JSON.stringify({ mcpServers: servers }) });
async function withEnv(vars, fn) {
  const saved = {};
  for (const [k, v] of Object.entries(vars)) {
    saved[k] = process.env[k];
    process.env[k] = v;
  }
  try {
    return await fn();
  } finally {
    for (const [k, v] of Object.entries(saved)) if (v === undefined) delete process.env[k]; else process.env[k] = v;
  }
}
// The shim branches on `process.platform`; a test that means one branch must pin it.
async function withPlatform(platform, fn) {
  const saved = Object.getOwnPropertyDescriptor(process, "platform");
  Object.defineProperty(process, "platform", { value: platform });
  try {
    return await fn();
  } finally {
    Object.defineProperty(process, "platform", saved);
  }
}

/** A fake OpenCode context that keeps the MCP transform and the hooks. */
async function oc(existing = {}) {
  mockEnv({});
  const plugin = await load("opencode");
  const hooks = {};
  let transform = null;
  plugin.setup({
    location: { directory: "/work/proj" },
    mcp: { transform: (fn) => (transform = fn) },
    session: { hook: (name, fn) => (hooks[name] = fn) },
    tool: { hook: (name, fn) => (hooks[name] = fn) },
  });
  const sets = {};
  return {
    plugin,
    sets,
    hooks,
    runTransform() {
      assert.ok(transform, "transform registered");
      transform({ get: (n) => existing[n], set: (n, v) => (sets[n] = v) });
    },
    async system() {
      const system = [];
      await hooks.context({ sessionID: "s", system });
      return system;
    },
  };
}

test("module_default_export_has_id_and_setup", async () => {
  const f = await oc();
  assert.equal(f.plugin.id, "vibe");
  assert.equal(typeof f.plugin.setup, "function");
  assert.equal(Object.keys(f.plugin).sort().join(","), "id,setup");
});

test("registers_servers_set_if_absent", async () => {
  storeDir(mcpFile({ exa: { command: "exa-new" }, serena: { command: "uvx", args: ["serena"], env: { A: "1" } } }));
  const f = await oc({ exa: { type: "local", command: ["keep"] } });
  f.runTransform();
  assert.deepEqual(Object.keys(f.sets), ["serena"]);
  assert.deepEqual(f.sets.serena, { type: "local", command: ["uvx", "serena"], environment: { A: "1" } });
});

test("remote_server_shape", async () => {
  storeDir(
    mcpFile({
      ctx7: { type: "http", url: "https://c7.example/mcp", headers: { K: "v" } },
      bare: { type: "http", url: "https://b.example/mcp" },
    }),
  );
  const f = await oc();
  f.runTransform();
  assert.deepEqual(f.sets.ctx7, { type: "remote", url: "https://c7.example/mcp", headers: { K: "v" } });
  assert.deepEqual(f.sets.bare, { type: "remote", url: "https://b.example/mcp" });
});

test("unset_variable_skips_server", async () => {
  delete process.env.VIBE_T_UNSET;
  storeDir(
    mcpFile({
      a: { command: "x", args: ["${VIBE_T_UNSET}"] },
      b: { command: "x", env: { K: "${VIBE_T_UNSET}" } },
      c: { type: "http", url: "https://u/${VIBE_T_UNSET}" },
      d: { type: "http", url: "https://u", headers: { H: "${VIBE_T_UNSET}" } },
      ok: { command: "fine" },
    }),
  );
  const f = await oc();
  f.runTransform();
  assert.deepEqual(Object.keys(f.sets), ["ok"]);
});

test("resolved_variables_in_headers_and_env", async () => {
  await withEnv({ VIBE_T_KEY: "s3cret", VIBE_T_BIN: "mybin" }, async () => {
    storeDir(
      mcpFile({
        l: { command: "${VIBE_T_BIN}", args: ["--k", "${VIBE_T_KEY}"], env: { K: "x-${VIBE_T_KEY}" } },
        r: { type: "http", url: "https://h/${VIBE_T_KEY}", headers: { Authorization: "Bearer ${VIBE_T_KEY}" } },
      }),
    );
    const f = await oc();
    f.runTransform();
    assert.deepEqual(f.sets.l, { type: "local", command: ["mybin", "--k", "s3cret"], environment: { K: "x-s3cret" } });
    assert.deepEqual(f.sets.r, { type: "remote", url: "https://h/s3cret", headers: { Authorization: "Bearer s3cret" } });
  });
});

test("disabled_maps_to_disabled_true", async () => {
  storeDir(
    mcpFile({
      off: { command: "x", enabled: false },
      offr: { type: "http", url: "https://o", enabled: false },
      on: { command: "y", enabled: true },
    }),
  );
  const f = await oc();
  f.runTransform();
  assert.equal(f.sets.off.disabled, true);
  assert.equal(f.sets.offr.disabled, true);
  assert.equal("disabled" in f.sets.on, false);
});

test("harness_allow_list_respected", async () => {
  storeDir(
    mcpFile({
      only: { command: "a", harnesses: ["codex"] },
      both: { command: "b", harnesses: ["codex", "opencode"] },
      any: { command: "c" },
    }),
  );
  const f = await oc();
  f.runTransform();
  assert.deepEqual(Object.keys(f.sets).sort(), ["any", "both"]);
});

test("context_hook_pushes_agents_text_per_event", async () => {
  const dir = storeDir({ "AGENTS.md": "first rules\n" });
  const f = await oc();
  assert.deepEqual(await f.system(), [{ type: "text", text: "first rules\n" }]);
  fs.writeFileSync(path.join(dir, "AGENTS.md"), "second rules\n");
  assert.deepEqual(await f.system(), [{ type: "text", text: "second rules\n" }]);
});

test("missing_or_invalid_mcp_json_is_noop", async () => {
  for (const files of [{}, { "mcp.json": "{broken" }, { "mcp.json": "[]" }, { "mcp.json": '{"mcpServers":[]}' }]) {
    storeDir(files);
    const f = await oc();
    f.runTransform();
    assert.deepEqual(f.sets, {});
  }
});

test("missing_agents_file_pushes_nothing", async () => {
  for (const files of [{}, { "AGENTS.md": "  \n" }]) {
    storeDir(files);
    const f = await oc();
    assert.deepEqual(await f.system(), []);
  }
});

function storeAt(root, rel, name, agents) {
  const dir = path.join(root, rel);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "mcp.json"), JSON.stringify({ mcpServers: { [name]: { command: "x" } } }));
  if (agents) fs.writeFileSync(path.join(dir, "AGENTS.md"), agents);
}

async function runWith(vars, platform) {
  const keys = ["VIBE_STORE", "XDG_CONFIG_HOME", "APPDATA", "HOME", "USERPROFILE"];
  const saved = Object.fromEntries(keys.map((k) => [k, process.env[k]]));
  for (const k of keys) delete process.env[k];
  Object.assign(process.env, vars);
  try {
    const f = await oc();
    return await withPlatform(platform, async () => {
      // The store is read on each call, so the pinned platform applies to it.
      f.runTransform();
      return Object.keys(f.sets);
    });
  } finally {
    for (const [k, v] of Object.entries(saved)) if (v === undefined) delete process.env[k]; else process.env[k] = v;
  }
}

test("store_dir_matches_the_rust_resolution", async () => {
  const home = tmpDir("vibe-shim-home-");
  storeAt(home, ".config/vibe", "from_home");
  const xdg = tmpDir("vibe-shim-xdg-");
  storeAt(xdg, "vibe", "from_xdg");
  const appdata = tmpDir("vibe-shim-appdata-");
  storeAt(appdata, "vibe", "from_appdata");
  const store = tmpDir("vibe-shim-vs-");
  storeAt(store, ".", "from_vibe_store");

  // Every POSIX assertion pins `linux`, the Windows ones `win32`.
  assert.deepEqual(await runWith({ HOME: home }, "linux"), ["from_home"]);
  assert.deepEqual(await runWith({ HOME: home, XDG_CONFIG_HOME: "relative/dir" }, "linux"), ["from_home"]);
  assert.deepEqual(await runWith({ HOME: home, XDG_CONFIG_HOME: xdg }, "linux"), ["from_xdg"]);
  assert.deepEqual(await runWith({ HOME: home, XDG_CONFIG_HOME: xdg, APPDATA: appdata }, "linux"), ["from_xdg"]);
  assert.deepEqual(await runWith({ HOME: home, XDG_CONFIG_HOME: xdg, APPDATA: appdata }, "win32"), ["from_appdata"]);
  assert.deepEqual(await runWith({ HOME: home, XDG_CONFIG_HOME: xdg }, "win32"), []);
  // VIBE_STORE beats everything, on both platforms.
  const all = { HOME: home, XDG_CONFIG_HOME: xdg, APPDATA: appdata, VIBE_STORE: store };
  assert.deepEqual(await runWith(all, "linux"), ["from_vibe_store"]);
  assert.deepEqual(await runWith(all, "win32"), ["from_vibe_store"]);
});

test("plugin_never_writes_files", async () => {
  const dir = storeDir({ "AGENTS.md": "x\n", ...mcpFile({ s: { command: "c" } }) });
  const before = fs.readdirSync(dir).sort();
  const f = await oc();
  const writers = ["writeFileSync", "writeFile", "appendFileSync", "mkdirSync", "rmSync", "unlinkSync"];
  const saved = writers.map((n) => [n, fs[n]]);
  for (const n of writers) fs[n] = () => { throw new Error(`plugin called fs.${n}`); };
  try {
    f.runTransform();
    await f.system();
  } finally {
    for (const [n, fn] of saved) fs[n] = fn;
  }
  assert.deepEqual(fs.readdirSync(dir).sort(), before);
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
  // R14: a block needs the engine's block JSON; exit 2 with empty, garbage or non-block
  // stdout fails OPEN, in both shims and for the OMP stop gate.
  const notBlock = [
    { out: "", code: "2" },
    { out: "garbage", code: "2" },
    { out: "{}", code: "2" },
    { out: JSON.stringify({ decision: "allow", reason: "x" }), code: "2" },
    { out: JSON.stringify({ reason: "no decision" }), code: "2" },
  ];
  for (const { out, code } of notBlock) {
    mockEnv({ MOCK_OUT_PRE_TOOL: out, MOCK_CODE_PRE_TOOL: code, MOCK_OUT_STOP: out, MOCK_CODE_STOP: code });
    const hooks = await ocSetup();
    await hooks["execute.before"]({ tool: "write", input: { path: "/w/a.md" } });
    const omp = await load("omp");
    const handlers = {};
    omp({ on: (name, fn) => (handlers[name] = fn) });
    assert.equal(await handlers.tool_call({ toolName: "write", input: { path: "/w/a.md" } }, { cwd: "/w" }), undefined, out);
    assert.equal(await handlers.session_stop({ session_id: "s", stop_hook_active: false }, { cwd: "/w" }), undefined, out);
  }
});

test("shim_blocks_on_exit_2_with_valid_block_json", async () => {
  mockEnv({ MOCK_OUT_PRE_TOOL: block, MOCK_CODE_PRE_TOOL: "2", MOCK_OUT_STOP: block, MOCK_CODE_STOP: "2" });
  const hooks = await ocSetup();
  await assert.rejects(hooks["execute.before"]({ tool: "write", input: { path: "/w/a.md" } }), /guard says no/);
  const omp = await load("omp");
  const handlers = {};
  omp({ on: (name, fn) => (handlers[name] = fn) });
  assert.deepEqual(await handlers.tool_call({ toolName: "write", input: { path: "/w/a.md" } }, { cwd: "/w" }), {
    block: true,
    reason: "guard says no",
  });
  assert.deepEqual(await handlers.session_stop({ session_id: "s", stop_hook_active: false }, { cwd: "/w" }), {
    decision: "block",
    reason: "guard says no",
  });
  // The block JSON without exit 2 is not a block either (exit 2 is the engine's pair).
  mockEnv({ MOCK_OUT_PRE_TOOL: block, MOCK_CODE_PRE_TOOL: "0" });
  const again = await ocSetup();
  await again["execute.before"]({ tool: "write", input: { path: "/w/a.md" } });
});

// vibe:opencode-shim v1
// vibe plugin for OpenCode, V2 plugin API only. `vibe install --opencode` renders the three
// constants below (the absolute vibe binary, the version, the host id) and lays the file down as
// `~/.config/opencode/plugins/vibe.ts` (global) or `<repo>/.opencode/plugins/vibe.ts` (local).
// It is plain JavaScript that is also valid TypeScript, so Bun loads it without a build step.
//
// Shim contract (the same for the OMP shim; the engine side is crates/vibe/src/hookengine):
//   spawn   "<abs vibe>" hook <session-start|prompt|pre-tool|post-tool|stop> --host opencode
//   stdin   one JSON object in Claude's hook vocabulary:
//           {hook_event_name, session_id, cwd, tool_name?, tool_input?, tool_response?, prompt?}
//           `tool_name` and `tool_input` are the host's own (OpenCode V2: shell {command},
//           edit {path,oldString,newString}, write {path,content}); vibe maps them.
//   exit 0 + empty stdout          nothing to say.
//   exit 0 + stdout JSON           {"hookSpecificOutput":{"additionalContext":"..."}} is context
//                                  for the model; {"systemMessage":"..."} is a notice for the
//                                  user (OpenCode has no channel for it, so it is dropped).
//   exit 2 + stdout JSON           {"decision":"block","reason":"..."} is a proven block (a guard).
//   anything else (other exit code, exit 2 without the block JSON, spawn error, timeout,
//                                  unparsable output) fails open.
//
// Event mapping (verified against opencode 2.4.1):
//   ctx.session.hook("prompt")          remembers the prompt text for the next model call.
//   ctx.session.hook("context")         first call of a session runs `session-start`; the first
//                                       call after a prompt runs `prompt`; their context is pushed
//                                       into `event.system` (on every call, since `system` is
//                                       rebuilt per request), after the store's AGENTS.md.
//   ctx.tool.hook("execute.before")     `pre-tool`; a block throws, which stops the tool and shows
//                                       the reason to the model.
//   ctx.tool.hook("execute.after")      `post-tool`; its context is queued into the next model call.
//   ctx.mcp.transform                   registers the store's MCP servers (as the old store plugin did).
//
// Known gap: OpenCode has no Stop hook that can force the agent to continue, so no `stop` event
// is sent and the flow's Stop gate does not run on this host (`vibe doctor` reports it). A
// tool without a file path (a patch) is guarded by the paths its patch text names.
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";

const VIBE = "{{vibe}}";
const HOST = "{{host}}";
export const VERSION = "{{version}}";
const TIMEOUT_MS = 15000;

/** Runs `vibe hook <kind>`; resolves `{ block?, context? }` and never rejects (fail open). */
function run(kind, payload) {
  return new Promise((resolve) => {
    let done = false;
    const finish = (value) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      resolve(value);
    };
    let child;
    let out = "";
    const timer = setTimeout(() => {
      try {
        child?.kill();
      } catch {}
      finish({});
    }, TIMEOUT_MS);
    try {
      child = spawn(VIBE, ["hook", kind, "--host", HOST], { stdio: ["pipe", "pipe", "ignore"] });
      child.on("error", () => finish({}));
      child.stdout.on("data", (chunk) => (out += chunk));
      child.on("close", (code) => finish(interpret(code, out)));
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify(payload));
    } catch {
      finish({});
    }
  });
}

function interpret(code, out) {
  let doc = null;
  try {
    doc = JSON.parse(out);
  } catch {}
  // A block is the engine's pair: exit 2 AND `{"decision":"block"}` on stdout. Exit 2 with
  // anything else (empty, garbage, another decision) fails open.
  if (code === 2) {
    if (doc?.decision !== "block") return {};
    const reason = typeof doc.reason === "string" && doc.reason ? doc.reason : "blocked by vibe";
    return { block: reason };
  }
  if (code !== 0) return {};
  const context = doc?.hookSpecificOutput?.additionalContext;
  const notice = doc?.systemMessage;
  return {
    ...(typeof context === "string" && context ? { context } : {}),
    ...(typeof notice === "string" && notice ? { notice } : {}),
  };
}

const PATCH_FIELDS = ["patchText", "input", "patch", "diff"];
const PATCH_HEADER = /^\*\*\* (?:Add|Update|Delete|Edit) File:\s*(.+?)(?: all)?\s*$/;
const HASHLINE_HEADER = /^\[(.+)#[0-9A-Fa-f]{4}\]$/;

/** The files a tool call writes: its path, else the files its patch text names. */
function filePaths(input) {
  if (!input || typeof input !== "object") return [];
  const direct = [input.path, input.filePath, input.file_path].find((s) => typeof s === "string" && s);
  if (direct) return [direct];
  const found = [];
  for (const key of PATCH_FIELDS) {
    if (typeof input[key] !== "string") continue;
    for (const line of input[key].split("\n")) {
      const hit = PATCH_HEADER.exec(line.trimEnd()) ?? HASHLINE_HEADER.exec(line.trimEnd());
      if (hit) found.push(hit[1].trim());
    }
  }
  return [...new Set(found)];
}

// --- the store (instructions and MCP servers), read at runtime and never written -------------

function storeDir() {
  const env = process.env;
  if (env.VIBE_STORE) return env.VIBE_STORE;
  if (process.platform === "win32") return env.APPDATA ? `${env.APPDATA}/vibe` : null;
  if (env.XDG_CONFIG_HOME && env.XDG_CONFIG_HOME.startsWith("/")) return `${env.XDG_CONFIG_HOME}/vibe`;
  return env.HOME ? `${env.HOME}/.config/vibe` : null;
}

function readStoreFile(name) {
  try {
    const dir = storeDir();
    return dir ? readFileSync(`${dir}/${name}`, "utf8") : null;
  } catch {
    return null;
  }
}

const PLACEHOLDER = /\$\{([A-Z_][A-Z0-9_]*)\}/g;

function expand(value) {
  if (typeof value !== "string") return null;
  let complete = true;
  const out = value.replace(PLACEHOLDER, (whole, name) => {
    const found = process.env[name];
    if (found === undefined) {
      complete = false;
      return whole;
    }
    return found;
  });
  return complete ? out : null;
}

function expandList(list) {
  if (list === undefined) return [];
  if (!Array.isArray(list)) return null;
  const out = list.map(expand);
  return out.includes(null) ? null : out;
}

function expandMap(map) {
  if (map === undefined) return {};
  if (!map || typeof map !== "object" || Array.isArray(map)) return null;
  const out = {};
  for (const [key, value] of Object.entries(map)) {
    const text = expand(value);
    if (text === null) return null;
    out[key] = text;
  }
  return out;
}

function translate(def) {
  if (!def || typeof def !== "object") return null;
  let out;
  if (def.type === "http") {
    const url = expand(def.url);
    const headers = expandMap(def.headers);
    if (url === null || headers === null) return null;
    out = { type: "remote", url };
    if (Object.keys(headers).length > 0) out.headers = headers;
  } else {
    const command = expand(def.command);
    const args = expandList(def.args);
    const environment = expandMap(def.env);
    if (command === null || args === null || environment === null) return null;
    out = { type: "local", command: [command, ...args] };
    if (Object.keys(environment).length > 0) out.environment = environment;
  }
  if (def.enabled === false) out.disabled = true;
  return out;
}

function registerServers(editor) {
  const text = readStoreFile("mcp.json");
  if (text === null) return;
  let servers;
  try {
    servers = JSON.parse(text).mcpServers;
  } catch {
    return;
  }
  if (!servers || typeof servers !== "object" || Array.isArray(servers)) return;
  for (const [name, def] of Object.entries(servers)) {
    if (def && Array.isArray(def.harnesses) && !def.harnesses.includes("opencode")) continue;
    if (editor.get(name) != null) continue;
    const server = translate(def);
    if (server !== null) editor.set(name, server);
  }
}

// --- the plugin -------------------------------------------------------------------------------

export default {
  id: "vibe",
  setup(ctx) {
    const cwd = ctx.location?.directory ?? process.cwd();
    /** Per session: the pending prompt, the contexts to push, and context queued by tool hooks. */
    const sessions = new Map();
    const stateOf = (id) => {
      const key = id ?? "";
      if (!sessions.has(key)) sessions.set(key, { queued: [] });
      return sessions.get(key);
    };
    const base = (id, name) => ({ hook_event_name: name, session_id: id ?? "", cwd });

    try {
      ctx.mcp.transform(registerServers);
    } catch {}

    ctx.session.hook("prompt", (event) => {
      const text = event?.prompt?.text;
      if (typeof text === "string" && text) stateOf(event.sessionID).prompt = text;
    });

    ctx.session.hook("context", async (event) => {
      try {
        const id = event.sessionID;
        const state = stateOf(id);
        state.starting ??= run("session-start", { ...base(id, "SessionStart"), source: "startup" });
        const started = await state.starting;
        if (state.prompt !== undefined) {
          const prompt = state.prompt;
          state.prompt = undefined;
          const answered = await run("prompt", { ...base(id, "UserPromptSubmit"), prompt });
          state.promptContext = answered.context;
        }
        const texts = [readStoreFile("AGENTS.md"), started.context, state.promptContext, ...state.queued];
        state.queued = [];
        // Queued tool context is one-shot; the session and prompt context ride every request.
        for (const text of texts) {
          if (typeof text === "string" && text.trim() !== "" && Array.isArray(event.system)) {
            event.system.push({ type: "text", text });
          }
        }
      } catch {}
    });

    const toolEvent = (event, name) => {
      const input = event.input && typeof event.input === "object" ? event.input : {};
      return { ...base(event.sessionID, name), tool_name: event.tool, tool_input: input };
    };

    ctx.tool.hook("execute.before", async (event) => {
      let blocked;
      try {
        const payload = toolEvent(event, "PreToolUse");
        const targets = filePaths(payload.tool_input);
        const inputs = targets.length > 0 ? targets.map((p) => ({ ...payload.tool_input, file_path: p })) : [payload.tool_input];
        for (const tool_input of inputs) {
          const answered = await run("pre-tool", { ...payload, tool_input });
          if (answered.block) {
            blocked = answered.block;
            break;
          }
          if (answered.context) stateOf(event.sessionID).queued.push(answered.context);
        }
      } catch {}
      if (blocked) throw new Error(blocked);
    });

    ctx.tool.hook("execute.after", async (event) => {
      try {
        const payload = {
          ...toolEvent(event, "PostToolUse"),
          tool_response: { success: event.status === "completed" },
        };
        const targets = filePaths(payload.tool_input);
        const inputs = targets.length > 0 ? targets.map((p) => ({ ...payload.tool_input, file_path: p })) : [payload.tool_input];
        for (const tool_input of inputs) {
          const answered = await run("post-tool", { ...payload, tool_input });
          if (answered.context) stateOf(event.sessionID).queued.push(answered.context);
        }
      } catch {}
    });
  },
};

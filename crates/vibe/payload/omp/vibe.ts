// vibe:omp-shim v1
// vibe extension for OMP (oh-my-pi). It ships inside the vibe plugin (`package.json`
// `omp.extensions`), which `vibe install --omp` installs through `omp plugin marketplace add`
// and `omp plugin install vibe@vibe`. The install renders the three constants below (the
// absolute vibe binary, the version, the host id) when it lays the plugin down. It is plain
// JavaScript that is also valid TypeScript, so omp loads it without a build step.
//
// Shim contract (the same for the OpenCode shim; the engine side is crates/vibe/src/hookengine):
//   spawn   "<abs vibe>" hook <session-start|prompt|pre-tool|post-tool|stop> --host omp
//   stdin   one JSON object in Claude's hook vocabulary:
//           {hook_event_name, session_id, cwd, tool_name?, tool_input?, tool_response?,
//            prompt?, stop_hook_active?}
//           `tool_name` and `tool_input` are omp's own (bash {command}, write {path,content},
//           edit {input} plus derived path/paths); vibe maps them.
//   exit 0 + empty stdout          nothing to say.
//   exit 0 + stdout JSON           {"hookSpecificOutput":{"additionalContext":"..."}} is context
//                                  for the model; {"systemMessage":"..."} is a notice for the user.
//   exit 2 + stdout JSON           {"decision":"block","reason":"..."} is a proven block (a guard,
//                                  or a stop gate that is not already continuing).
//   anything else (other exit code, exit 2 without the block JSON, spawn error, timeout,
//                                  unparsable output) fails open.
//
// Event mapping (omp 19.2.1, docs/extensions.md and types.ts of can1357/oh-my-pi):
//   session_start        `session-start`; its context is delivered with the first prompt.
//   before_agent_start   `prompt`; returns { message } (hidden custom message, kept in the
//                        session), prefixed by the session-start context on the first prompt.
//                        The synthetic prompt omp makes from a stop block is not sent to vibe.
//   tool_call            `pre-tool`; a block returns { block: true, reason }; context returns
//                        { additionalContext }.
//   tool_result          `post-tool`; context returns { additionalContext }.
//   session_stop         `stop`; a block returns { decision: "block", reason }. omp passes
//                        `stop_hook_active`, so vibe never blocks a stop that already continued.
//
// A tool without a file path (a patch) is guarded by the paths its patch text names. The store's
// instructions and MCP servers reach omp through ~/.omp/agent/{AGENTS.md,mcp.json} (the vibe
// projection), not through this shim.
import { spawn } from "node:child_process";

const VIBE = "{{vibe}}";
const HOST = "{{host}}";
export const VERSION = "{{version}}";
const TIMEOUT_MS = 15000;

/** Runs `vibe hook <kind>`; resolves `{ block?, context?, notice? }` and never rejects (fail open). */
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

/** The files a tool call writes: its path(s), else the files its patch text names. */
function filePaths(input) {
  if (!input || typeof input !== "object") return [];
  const direct = [input.path, input.filePath, input.file_path].find((s) => typeof s === "string" && s);
  if (direct) return [direct];
  if (Array.isArray(input.paths)) {
    const listed = input.paths.filter((s) => typeof s === "string" && s);
    if (listed.length > 0) return [...new Set(listed)];
  }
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

function notify(ctx, text) {
  try {
    if (text) ctx?.ui?.notify?.(text, "info");
  } catch {}
}

/** @param {import("@oh-my-pi/pi-coding-agent").ExtensionAPI} pi */
export default function vibe(pi) {
  /** The session-start answer, kept until the first prompt carries its context. */
  let starting;
  let delivered = false;
  /** omp turns a stop block into a synthetic prompt carrying the reason; it is not user input. */
  let lastStopReason;
  const base = (ctx, name, sessionId) => ({
    hook_event_name: name,
    session_id: sessionId ?? "",
    cwd: ctx?.cwd ?? process.cwd(),
  });
  const sessionId = (ctx) => {
    try {
      return ctx?.sessionManager?.getSessionId?.();
    } catch {
      return undefined;
    }
  };
  const isSub = (ctx) => ctx?.agent?.kind === "sub";

  /** Runs a tool event once per file the call writes (or once when it names none). */
  async function perFile(kind, name, event, ctx, extra) {
    const input = event.input && typeof event.input === "object" ? event.input : {};
    const targets = filePaths(input);
    const inputs = targets.length > 0 ? targets.map((p) => ({ ...input, file_path: p })) : [input];
    const contexts = [];
    for (const tool_input of inputs) {
      const answered = await run(kind, {
        ...base(ctx, name, sessionId(ctx)),
        tool_name: event.toolName,
        tool_input,
        ...extra,
      });
      if (answered.block) return { block: answered.block };
      if (answered.context) contexts.push(answered.context);
    }
    return { context: contexts.join("\n\n") };
  }

  pi.on("session_start", async (_event, ctx) => {
    try {
      if (isSub(ctx)) return;
      starting = run("session-start", { ...base(ctx, "SessionStart", sessionId(ctx)), source: "startup" });
      notify(ctx, (await starting).notice);
    } catch {}
  });

  pi.on("before_agent_start", async (event, ctx) => {
    try {
      if (event.reason === "revive" || isSub(ctx)) return;
      if (lastStopReason !== undefined && (event.prompt ?? "").trim() === lastStopReason) return;
      const parts = [];
      if (!delivered) {
        delivered = true;
        const started = await (starting ?? run("session-start", { ...base(ctx, "SessionStart", sessionId(ctx)), source: "startup" }));
        if (started.context) parts.push(started.context);
      }
      const answered = await run("prompt", { ...base(ctx, "UserPromptSubmit", sessionId(ctx)), prompt: event.prompt ?? "" });
      if (answered.context) parts.push(answered.context);
      if (parts.length > 0) {
        return { message: { customType: "vibe", content: parts.join("\n\n"), display: false } };
      }
    } catch {}
  });

  pi.on("tool_call", async (event, ctx) => {
    try {
      const answered = await perFile("pre-tool", "PreToolUse", event, ctx);
      if (answered.block) return { block: true, reason: answered.block };
      if (answered.context) return { additionalContext: answered.context };
    } catch {}
  });

  pi.on("tool_result", async (event, ctx) => {
    try {
      const answered = await perFile("post-tool", "PostToolUse", event, ctx, {
        tool_response: { success: !event.isError },
      });
      if (answered.context) return { additionalContext: answered.context };
    } catch {}
  });

  pi.on("session_stop", async (event, ctx) => {
    try {
      const answered = await run("stop", {
        ...base(ctx, "Stop", event.session_id ?? sessionId(ctx)),
        stop_hook_active: event.stop_hook_active === true,
      });
      notify(ctx, answered.notice);
      if (answered.block) {
        lastStopReason = answered.block.trim();
        return { decision: "block", reason: answered.block };
      }
    } catch {}
  });
}

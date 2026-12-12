"use strict";

// Synthetic API for the preview. Uses a loopback socket and never logs requests.
const http = require("node:http");
const { setTimeout: delay } = require("node:timers/promises");
const { workflowGraphFixture } = require("./workflow-graph-fixture.cjs");
const pause = Number(process.env.SYNUMI_MOCK_STREAM_PAUSE_MS ?? 200);

function workflowReply(input, instruction) {
  const file = input.input_bindings?.find(({ kind, bound }) => kind === "file" && !bound);
  if (input.attached_input_file && file && input.last_result?.error !== "workflowInputBindings" &&
      input.last_result?.error !== "workflowAgentRevisionChanged") {
    return { kind: "bind_input", message: "", definition: "", scripts: [], arguments: JSON.stringify({
      revision: input.tool_context.revision, alias: file.alias,
    }) };
  }
  if (input.last_result) {
    const message = input.last_result.bound ? "Synthetic attached input bound." : "Synthetic preview finished.";
    return { kind: "finish", message, definition: "", scripts: [], arguments: "{}" };
  }
  const revision = instruction.match(/^Graph comparison: (initial|edit_prompt|add_node)$/)?.[1];
  if (revision) {
    const { scripts, ...definition } = workflowGraphFixture(revision);
    return {
      kind: "draft", message: "Graph comparison draft ready.", definition: JSON.stringify(definition),
      scripts: Object.entries(scripts).map(([path, source]) => ({ path, source })),
      arguments: "{}",
    };
  }
  if (/input form|输入框|輸入表單/i.test(instruction)) {
    return {
      kind: "draft", message: "Synthetic input form ready.", scripts: [], arguments: "{}",
      definition: JSON.stringify({
        version: 6, name: "Synthetic input form",
        nodes: [
          { id: "input", name: "Input", type: "input", mode: "interactive", modalities: ["text"],
            fields: [{ modality: "text", label: "Note", required: true, methods: ["typing", "paste"] }] },
          { id: "output", name: "Output", type: "output", action: "show" },
        ],
        routes: [{ from: "input", to: "output" }],
        wires: [{ from: "input", to: "output", field: "text" }],
      }),
    };
  }
  const asksForClipboardImage = /clipboard|剪[贴貼切][板版簿]/i.test(instruction) && /image|图片|圖片/i.test(instruction);
  const allowed = input.user_input_modalities?.length ? input.user_input_modalities : [asksForClipboardImage ? "image" : "text"];
  const source = allowed.some((mode) => mode !== "text") ? "file" : "focused_text";
  const kind = allowed.find((mode) => mode !== "text") ?? "text";
  const field = kind === "image" || kind === "video" ? "vision" : kind;
  const copy = /copy|复制|複製/i.test(instruction);
  const legacy = typeof input.instruction !== "string";
  const recentImage = kind === "image" && asksForClipboardImage;
  const sources = recentImage ? { clipboard: "clipboard", entry: "file" } : { entry: source };
  const inputNode = legacy
    ? { source, modalities: allowed }
    : { sources, modalities: allowed, requires: [kind], script: "scripts/input.js" };
  const definition = {
    version: legacy ? 3 : 5, name: "Synthetic action items",
    nodes: [
      { id: "input", name: "Input", type: "input", ...inputNode },
      { id: "extract", name: "Extract actions", type: "llm", instructions: "Return an action array.", modalities: [kind] },
      { id: "program", name: "Format actions", type: "program", script: "scripts/format.js" },
      { id: "branch", name: "Any actions?", type: "branch",
        cases: [{ when: { op: "contains", value: "task" }, exit: "found" }], default: "empty" },
      { id: "finish", name: "Summarize text", type: "llm", instructions: "Keep the text.", modalities: ["text"] },
      { id: "output", name: "Output", type: "output", action: copy ? "copy" : "show" },
    ],
    routes: [
      { from: "input", to: "extract" }, { from: "extract", to: "program" }, { from: "program", to: "branch" },
      { from: "branch", to: "finish", exit: "found" }, { from: "branch", to: "output", exit: "empty" },
      { from: "finish", to: "output" },
    ],
    wires: [
      { from: "input", to: "extract", field }, { from: "extract", to: "program", field: "text" },
      { from: "program", to: "branch", field: "text" }, { from: "branch", to: "finish", field: "text" },
      { from: "branch", to: "output", field: "text" }, { from: "finish", to: "output", field: "text" },
    ],
  };
  const scripts = [{ path: "scripts/format.js", source:
    "function run(input) { const result = JSON.parse(input.text).join(String.fromCharCode(10)) || 'No actions'; synumi.writeText('actions.txt', result); return {text: result}; }" }];
  if (!legacy) {
    const modality = JSON.stringify(kind);
    const clipboard = recentImage ? `
      const age = input.lastCopyAgeMs;
      if (age !== null && age <= 15000) {
        const image = await input.read("clipboard", "image");
        if (image.status === "ok") return { status: "ready", data: image.data };
        failedChecks.push({ source: "clipboard", modality: "image", condition: "Read a copied image", reason: image.reason });
      } else {
        failedChecks.push({
          source: "clipboard", modality: "image", condition: "Copy within 15 seconds",
          reason: age === null ? "No copy was observed" : "The last copy was " + age + " ms ago"
        });
      }
    ` : "";
    scripts.push({ path: "scripts/input.js", source: `async function run(input) {
      const failedChecks = [];
      ${clipboard}
      const entry = await input.read("entry", ${modality});
      if (entry.status === "ok") return { status: "ready", data: entry.data };
      failedChecks.push({ source: "entry", modality: ${modality}, condition: "Read the bound input", reason: entry.reason });
      return { status: "no_match", missingModalities: [${modality}], failedChecks };
    }` });
  }
  return {
    kind: "draft", message: "Synthetic draft ready.",
    definition: JSON.stringify(definition),
    scripts, arguments: "{}",
  };
}

const server = http.createServer(async (request, response) => {
  if (request.method !== "POST" || request.url !== "/v1/chat/completions" ||
      request.headers.authorization !== "Bearer synthetic-preview-key") {
    response.writeHead(403).end();
    return;
  }
  try {
    const chunks = [];
    let size = 0;
    for await (const chunk of request) {
      size += chunk.length;
      if (size > 2 * 1024 * 1024) { response.writeHead(413).end(); return; }
      chunks.push(chunk);
    }
    const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const content = body.messages[1].content;
    const input = JSON.parse(Array.isArray(content) ? content[0].text : content);
    if (body.stream !== true) throw new Error();
    let result;
    const instruction = input.instruction ?? input.user_messages?.at(-1);
    if (typeof instruction === "string") result = workflowReply(input, instruction);
    else if (body.messages[0].content.includes("Preserve every token of the form __SYNUMI_LITERAL_")) {
      const chinese = input.parameters?.translate && input.parameters.target_language === "zh-CN";
      const question = chinese && /^I has a question(?: about (.+))?\.$/.exec(input.text);
      let text = input.text.replace("I has", "I have");
      if (question) {
        text = question[1] ? `我有一个关于 ${question[1]} 的问题。` : "我有一个问题。";
      }
      result = { text };
    }
    else if (body.messages[0].content.includes("action array")) {
      result = { text: Array.isArray(content) || input.text?.includes("task") ? '["task: review"]' : "[]" };
    } else result = { text: input.text ?? "" };
    const raw = Array.from(JSON.stringify(result));
    const split = Math.min(raw.length - 2, 23);
    const event = (content, finish_reason = null) => `data: ${JSON.stringify({
      choices: [{ index: 0, delta: { role: "assistant", content }, finish_reason }],
    })}\n\n`;
    response.writeHead(200, { "Content-Type": "text/event-stream" });
    response.write(event(raw.slice(0, split).join("")));
    await delay(pause);
    response.write(event(raw.slice(split).join("")));
    await delay(pause);
    response.end(event("", "stop") + "data: [DONE]\n\n");
  } catch {
    if (response.headersSent) response.destroy();
    else response.writeHead(400).end();
  }
});

server.listen(0, "127.0.0.1", () => {
  process.stdout.write(JSON.stringify({ provider: "openai_compatible", model: "synthetic-preview",
    base_url: `http://127.0.0.1:${server.address().port}/v1`, timeout_seconds: 15 }, null, 2) + "\n");
});

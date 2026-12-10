"use strict";

// Synthetic API for the preview. Uses a loopback socket and never logs requests.
const http = require("node:http");
const { setTimeout: delay } = require("node:timers/promises");
const { workflowGraphFixture } = require("./workflow-graph-fixture.cjs");
const pause = Number(process.env.SYNUMI_MOCK_STREAM_PAUSE_MS ?? 200);

function workflowReply(input) {
  const revision = input.user_messages.at(-1)?.match(/^Graph comparison: (initial|edit_prompt|add_node)$/)?.[1];
  if (revision) {
    const { scripts, ...definition } = workflowGraphFixture(revision);
    return {
      kind: "draft", message: "Graph comparison draft ready.", definition: JSON.stringify(definition),
      scripts: Object.entries(scripts).map(([path, source]) => ({ path, source })),
    };
  }
  const allowed = input.user_input_modalities?.length ? input.user_input_modalities : ["text"];
  const source = allowed.some((mode) => mode !== "text") ? "file" : "focused_text";
  const kind = allowed.find((mode) => mode !== "text") ?? "text";
  const field = kind === "image" || kind === "video" ? "vision" : kind;
  const copy = /copy|复制|複製/i.test(input.user_messages.at(-1));
  const definition = {
    version: 3, name: "Synthetic action items",
    nodes: [
      { id: "input", name: "Input", type: "input", source, modalities: allowed },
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
  return {
    kind: "draft", message: "Synthetic draft ready.",
    definition: JSON.stringify(definition),
    scripts: [{ path: "scripts/format.js", source:
      "function run(input) { const result = JSON.parse(input.text).join(String.fromCharCode(10)) || 'No actions'; synumi.writeText('actions.txt', result); return {text: result}; }" }],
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
    if (Array.isArray(input.user_messages)) result = workflowReply(input);
    else if (body.messages[0].content.includes("Preserve every token of the form __SYNUMI_LITERAL_")) {
      const chinese = input.parameters?.translate && input.parameters.target_language === "zh-CN";
      result = { text: chinese ? "我有一个问题。" : input.text.replace("I has", "I have") };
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

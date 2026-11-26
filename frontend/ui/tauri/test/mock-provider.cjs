"use strict";

// Synthetic API for the preview. Uses a loopback socket and never logs requests.
const http = require("node:http");
const { setTimeout: delay } = require("node:timers/promises");
const pause = Number(process.env.SYNUMI_MOCK_STREAM_PAUSE_MS ?? 200);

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
    const { draft } = JSON.parse(body.messages[1].content);
    if (typeof draft !== "string" || body.stream !== true) throw new Error();
    const raw = Array.from(JSON.stringify({ refined_text: draft.replace("I has", "I have") }));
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

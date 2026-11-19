"use strict";

// Synthetic API for the preview. Uses a loopback socket and never logs requests.
const http = require("node:http");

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
    if (typeof draft !== "string") throw new Error();
    const result = { choices: [{ finish_reason: "stop", message: { role: "assistant",
      content: JSON.stringify({ refined_text: draft.replace("I has", "I have") }) } }] };
    response.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(result));
  } catch {
    response.writeHead(400).end();
  }
});

server.listen(0, "127.0.0.1", () => {
  process.stdout.write(JSON.stringify({ provider: "openai_compatible", model: "synthetic-preview",
    base_url: `http://127.0.0.1:${server.address().port}/v1`, timeout_seconds: 15 }, null, 2) + "\n");
});

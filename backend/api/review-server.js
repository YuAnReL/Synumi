"use strict";

const crypto = require("node:crypto");
const fs = require("node:fs/promises");
const http = require("node:http");
const path = require("node:path");
const reviewProtocol = require("../../contracts/review-protocol.json");

const MAX_BODY_BYTES = 1024 * 1024;

function belongsToWorkspace(cwd, root) {
  const relative = path.relative(root, path.resolve(cwd));
  return relative === "" || (relative !== ".." && !relative.startsWith(".." + path.sep) && !path.isAbsolute(relative));
}

async function startReviewServer({ workspaceRoot, showReview, endpointFile }) {
  workspaceRoot = path.resolve(workspaceRoot);
  endpointFile ||= path.join(workspaceRoot, "data", "review-server.json");
  const token = crypto.randomBytes(32).toString("hex");
  const pending = new Set();
  let queue = Promise.resolve();

  const server = http.createServer((request, response) => {
    if (request.method !== "POST" || request.url !== "/review") {
      response.writeHead(404).end();
      return;
    }
    if (request.headers.authorization !== `Bearer ${token}`) {
      response.writeHead(401).end();
      return;
    }
    let bytes = 0;
    const chunks = [];
    request.on("error", () => response.destroy());
    request.on("data", (chunk) => {
      bytes += chunk.length;
      if (bytes > MAX_BODY_BYTES) {
        response.writeHead(413).end();
        request.destroy();
      } else {
        chunks.push(chunk);
      }
    });
    request.on("end", () => {
      if (response.writableEnded || response.destroyed) return;
      let payload;
      try {
        payload = JSON.parse(Buffer.concat(chunks).toString("utf8"));
        for (const field of ["request_id", "session_id", "turn_id", "cwd", "prompt"]) {
          if (typeof payload[field] !== "string") throw new Error("Invalid review request");
        }
        if (!belongsToWorkspace(payload.cwd, workspaceRoot)) throw new Error("Wrong workspace");
        if (!Number.isInteger(payload.timeout_seconds) || payload.timeout_seconds < 1 || payload.timeout_seconds > 300) {
          throw new Error("Invalid timeout");
        }
      } catch {
        response.writeHead(400).end();
        return;
      }
      let finished = false;
      const controller = new AbortController();
      let cancelReview;
      const cancelled = new Promise((resolve) => { cancelReview = () => resolve("cancel"); });
      const finish = (decision) => {
        if (finished) return;
        finished = true;
        clearTimeout(timer);
        pending.delete(finish);
        cancelReview();
        controller.abort();
        if (!response.destroyed && !response.writableEnded) {
          response.writeHead(200, { "Content-Type": "application/json", "Cache-Control": "no-store" });
          response.end(JSON.stringify({ request_id: payload.request_id, decision }));
        }
      };
      const timer = setTimeout(() => finish("cancel"), payload.timeout_seconds * 1000);
      timer.unref();
      pending.add(finish);
      response.on("close", () => finish("cancel"));
      // Reviews from different conversations are shown one at a time. Every
      // submission has its own decision; approvals never carry to later messages.
      queue = queue.then(async () => {
        if (finished) return;
        try {
          const decision = await Promise.race([showReview(payload, controller.signal), cancelled]);
          const canCopy = payload.refinement?.status === "success" && typeof payload.refinement.refined_text === "string" && Boolean(payload.refinement.refined_text.trim());
          const revisedDecision = payload.delivery_mode === "direct" ? "replace" : "copy";
          finish(decision === "send" ? "send" : decision === revisedDecision && canCopy ? revisedDecision : "cancel");
        } catch {
          finish("cancel");
        }
      });
    });
  });
  server.requestTimeout = 10000;
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  try {
    await fs.mkdir(path.dirname(endpointFile), { recursive: true });
    await fs.writeFile(endpointFile, JSON.stringify({ port: server.address().port, token, protocol_version: reviewProtocol["x-protocol-version"] }) + "\n", { mode: 0o600 });
  } catch (error) {
    server.close();
    throw error;
  }

  return {
    port: server.address().port,
    token,
    endpointFile,
    async close() {
      for (const finish of pending) finish("cancel");
      const closed = new Promise((resolve) => server.close(resolve));
      server.closeAllConnections();
      await closed;
      // Another VS Code window may have replaced this endpoint. Leave its file.
      try {
        const current = JSON.parse(await fs.readFile(endpointFile, "utf8"));
        if (current.token === token) await fs.unlink(endpointFile);
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
      }
    },
  };
}

module.exports = { startReviewServer };

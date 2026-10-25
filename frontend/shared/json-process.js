"use strict";

const { spawn } = require("node:child_process");

// Prompts travel over stdin/stdout only. Never include process output in errors.
function runJsonProcess(executable, args, input, { cwd, signal, timeout = 15000, spawnProcess = spawn } = {}) {
  if (signal?.aborted) return Promise.reject(new Error("cancelled"));
  return new Promise((resolve, reject) => {
    let done = false, output = "", size = 0, timer;
    const child = spawnProcess(executable, args, { cwd, stdio: ["pipe", "pipe", "pipe"],
      windowsHide: true, detached: process.platform !== "win32" });
    function terminate() {
      if (!child.pid || child.exitCode !== null || child.signalCode !== null) return;
      try {
        if (process.platform !== "win32" && child.pid) process.kill(-child.pid, "SIGTERM");
        else {
          const cleanup = spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
          cleanup.on("error", () => child.kill());
        }
      } catch { child.kill(); }
    }
    function finish(error, result) {
      if (done) return;
      done = true; clearTimeout(timer); signal?.removeEventListener("abort", abort);
      if (error) { terminate(); reject(new Error(error)); } else resolve(result);
    }
    const abort = () => finish("cancelled");
    child.on("error", () => finish("process_unavailable"));
    child.stderr.on("data", () => {});
    child.stdin.on("error", () => {});
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      size += Buffer.byteLength(chunk);
      if (size > 2 * 1024 * 1024) return finish("invalid_process_output");
      output += chunk;
    });
    child.on("close", (code) => {
      if (done) return;
      try {
        const result = JSON.parse(output.replace(/^\uFEFF/, "").trim());
        if (!result || typeof result !== "object" || Array.isArray(result)) throw new Error();
        if (code !== 0 && result.status !== "error") return finish("process_failed");
        finish(null, result);
      } catch { finish("invalid_process_output"); }
    });
    timer = setTimeout(() => finish("process_timeout"), timeout);
    signal?.addEventListener("abort", abort, { once: true });
    if (signal?.aborted) return abort();
    child.stdin.end(JSON.stringify(input));
  });
}

module.exports = { runJsonProcess };

"use strict";

const path = require("node:path");
const { runJsonProcess } = require("../../shared/json-process");
const MAX_BYTES = 128 * 1024;
const failureMessages = Object.freeze({
  python_unavailable: "Python could not start. Set a working Python executable in Settings, or select Windows → WSL to use Python there.",
  python_unsupported: "The backend requires Python 3.10 or later. Select a supported Python executable in Settings.",
  wsl_python_unavailable: "Could not start Python in the selected WSL distribution. Check the distribution name and Python executable in Settings.",
  backend_unavailable: "Could not load the backend. Set Backend folder to the directory containing the current backend package.",
  model_settings_missing: "The model settings file was not found. Check its path in Settings; WSL needs a Linux path.",
  model_settings_invalid: "The model settings could not be loaded. Check the provider, model, reasoning effort, timeout, and JSON.",
  model_runtime_unavailable: "The editing-model runtime was not found or could not start. Check codex_path in the backend's model settings.",
  model_request_failed: "The editing model could not complete the request. Check its connection, authorization, and model access, then try again.",
  model_auth_required: "Connect your ChatGPT account or configure the selected provider's API key in Model provider. Your draft is unchanged.",
  model_access_denied: "This model is unavailable to the selected provider or account. Check Model provider settings.",
  model_rate_limited: "The selected provider's usage limit was reached. Check the account's usage and limits.",
  model_timeout: "The editing-model request timed out. Try again or increase timeout_seconds in the model settings, up to 120 seconds.",
  invalid_model_output: "The model returned an invalid refinement or changed protected content. Your draft is unchanged; try again.",
});

function failureMessage(reason) {
  return Object.hasOwn(failureMessages, reason) ? failureMessages[reason] : undefined;
}

function workerCommand(config, platform = process.platform, check = false) {
  const args = ["-m", "backend.api.refine_draft", "--settings", config.settings];
  if (check) args.push("--check");
  if (config.runtime === "wsl") {
    if (platform !== "win32") throw new Error("invalid_configuration");
    return { executable: "wsl.exe", args: ["--distribution", config.distribution, "--cd", config.root,
      "--exec", config.python, ...args] };
  }
  return { executable: config.python, args, cwd: config.root };
}

function createBackendChecker(config, { run = runJsonProcess, platform = process.platform } = {}) {
  return async (signal) => {
    // Check the interpreter separately: Windows Store aliases look like installed
    // Python executables but cannot run the worker. Neither check reads a draft.
    const args = ["-c", "import json, sys; print(json.dumps({'python_version': list(sys.version_info[:3])}))"];
    let version;
    try {
      const command = config.runtime === "wsl" ? { executable: "wsl.exe", args: ["--distribution", config.distribution,
        "--exec", config.python, ...args] } : { executable: config.python, args };
      version = (await run(command.executable, command.args, {}, { signal, timeout: 10000 })).python_version;
      if (!Array.isArray(version) || version.length !== 3 || !version.every(Number.isInteger)) throw new Error();
    } catch (error) {
      if (signal?.aborted) throw new Error("cancelled");
      const reason = config.runtime === "wsl" ? "wsl_python_unavailable" : "python_unavailable";
      return { ok: false, reason, message: failureMessage(reason) };
    }
    if (version[0] < 3 || version[0] === 3 && version[1] < 10) {
      return { ok: false, reason: "python_unsupported", message: failureMessage("python_unsupported") };
    }
    try {
      const command = workerCommand(config, platform, true);
      const response = await run(command.executable, command.args, {}, { cwd: command.cwd, signal, timeout: 15000 });
      if (response.status === "ready" && ["openai_api", "openrouter", "openai_compatible", "anthropic"].includes(response.provider) &&
          (typeof response.model !== "string" || !response.model.trim() || response.model.length > 256 ||
           typeof response.base_url !== "string" || !response.base_url || response.base_url.length > 4096 ||
           typeof response.credential_id !== "string" || response.credential_id.length > 256)) {
        return { ok: false, reason: "model_settings_invalid", message: failureMessage("model_settings_invalid") };
      }
      if (response.status === "ready") return { ok: true,
        ...(["openai_chatgpt", "openai_api", "openrouter", "openai_compatible", "anthropic"].includes(response.provider)
          ? { provider: response.provider, model: response.model,
            ...(response.provider !== "openai_chatgpt" ? { base_url: response.base_url, credential_id: response.credential_id } : {}) } : {}),
        message: "Backend prerequisites are ready. Model authorization and access are checked when you refine a draft." };
      const reason = response.status === "error" && failureMessage(response.reason) ? response.reason : "backend_unavailable";
      return { ok: false, reason, message: failureMessage(reason) };
    } catch {
      if (signal?.aborted) throw new Error("cancelled");
      return { ok: false, reason: "backend_unavailable", message: failureMessage("backend_unavailable") };
    }
  };
}

function createRefiner(config, { run = runJsonProcess, platform = process.platform, getAuthorization } = {}) {
  const check = createBackendChecker(config, { run, platform });
  return async (text, signal) => {
    const setup = await check(signal);
    if (!setup.ok) return { status: "error", reason: setup.reason };
    let authorization;
    if (setup.provider) {
      try {
        if (!getAuthorization) throw new Error("model_auth_required");
        authorization = await getAuthorization({ provider: setup.provider, model: setup.model, signal,
          ...(setup.provider !== "openai_chatgpt" ? { base_url: setup.base_url, credential_id: setup.credential_id } : {}) });
      } catch (error) {
        if (signal?.aborted) throw new Error("cancelled");
        return { status: "error", reason: failureMessage(error.message) ? error.message : "model_auth_required" };
      }
    }
    if (signal?.aborted) throw new Error("cancelled");
    const command = workerCommand(config, platform);
    const response = await run(command.executable, command.args, { text, ...(authorization ? { authorization } : {}),
      ...(config.refinement ? { refinement: config.refinement } : {}) },
      { cwd: command.cwd, signal, timeout: 125000 });
    const result = response.refinement;
    if (!result || result.original_text !== text || !["success", "error"].includes(result.status) ||
        result.status === "success" && (typeof result.refined_text !== "string" || !result.refined_text.trim() ||
          Buffer.byteLength(result.refined_text) > MAX_BYTES)) throw new Error("invalid_refinement");
    // Only allowlisted reason codes cross into the UI; raw diagnostics never do.
    return result.status === "success" ? { status: "success", refined_text: result.refined_text }
      : { status: "error", reason: failureMessage(result.reason) ? result.reason : "model_request_failed" };
  };
}

function defaults(root, userData, platform = process.platform) {
  return { shortcut: "CommandOrControl+Alt+R", runtime: "native", root,
    python: platform === "win32" ? "python" : "python3",
    settings: path.join(userData, "provider.json"), distribution: "" };
}

function validateConfig(value, platform = process.platform) {
  if (!value || Array.isArray(value) || typeof value !== "object") throw new Error("invalid_configuration");
  const keys = ["shortcut", "runtime", "root", "python", "settings", "distribution"];
  if (Object.keys(value).some((key) => !keys.includes(key) && key !== "refinement") || keys.some((key) => typeof value[key] !== "string" ||
      value[key].length > 4096 || /[\u0000\r\n]/.test(value[key]))) throw new Error("invalid_configuration");
  if (!["native", "wsl"].includes(value.runtime) || !value.shortcut.trim() || value.shortcut.length > 100 ||
      !value.python.trim() || !value.root.trim() || !value.settings.trim()) throw new Error("invalid_configuration");
  if (value.runtime === "wsl") {
    if (platform !== "win32" || !value.distribution.trim() || !value.root.startsWith("/") ||
        !value.settings.startsWith("/")) throw new Error("invalid_configuration");
  } else {
    const paths = platform === "win32" ? path.win32 : path.posix;
    if (!paths.isAbsolute(value.root) || !paths.isAbsolute(value.settings)) throw new Error("invalid_configuration");
  }
  return { ...Object.fromEntries(keys.map((key) => [key, value[key]])),
    ...(value.refinement === undefined ? {} : { refinement: validateRefinement(value.refinement) }) };
}

function validateRefinement(value) {
  if (!value || typeof value !== "object" || Array.isArray(value) ||
      Object.keys(value).some((key) => !["translate", "target_language", "style"].includes(key))) throw new Error("invalid_configuration");
  const options = { translate: false, target_language: "en", style: "preserve", ...value };
  if (typeof options.translate !== "boolean" ||
      !["en", "zh-CN", "zh-TW", "ja", "ko", "es", "fr", "de", "pt", "it", "ru", "ar"].includes(options.target_language) ||
      !["preserve", "concise", "professional", "friendly", "technical"].includes(options.style)) throw new Error("invalid_configuration");
  return options;
}

module.exports = { createRefiner, createBackendChecker, failureMessage, workerCommand, defaults, validateConfig, validateRefinement, MAX_BYTES };

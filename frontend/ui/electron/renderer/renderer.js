"use strict";

const api = window.companion;
const byId = (id) => document.getElementById(id);
const form = byId("configuration");
let state = { phase: "welcome" }, pending = false;
let accountPending = false, accountState;
let loadedModel, modelPending = false, settingsPending = false, settingsTab = "model", settingsEpoch = 0;
let startupState, startupPending = false;
const apiProviders = ["openai_api", "openrouter", "openai_compatible", "anthropic"];
const baseUrls = { openai_api: "https://api.openai.com/v1", openrouter: "https://openrouter.ai/api/v1", anthropic: "https://api.anthropic.com/v1" };
const keyVariables = { openai_api: "OPENAI_API_KEY", openrouter: "OPENROUTER_API_KEY", anthropic: "ANTHROPIC_API_KEY", openai_compatible: "WORD_REFINER_API_KEY" };
const editor = byId("refined"), maxBytes = 128 * 1024;
const review = byId("review"), apply = byId("apply");
const measure = byId("review-measure"), measuredText = byId("review-measure-text");
let acceptedText = "", editedSinceRender = false;

function layoutReviewText() {
  const scrollTop = editor.scrollTop;
  review.removeAttribute("data-text-above");
  if (editor.hidden) return;
  let needsClearance = editor.scrollHeight > editor.clientHeight || Boolean(byId("edit-status").textContent);
  if (!needsClearance) {
    // Only the final line can share the fixed button's row. Measure without
    // inserting a hard break or reserving a column in the actual editor.
    measure.style.width = `${editor.clientWidth}px`;
    measuredText.textContent = (editor.value || editor.placeholder) + "\u200b";
    const fragments = measuredText.getClientRects();
    const last = fragments[fragments.length - 1];
    const limit = apply.getBoundingClientRect().left - editor.getBoundingClientRect().left - 4;
    const left = measure.getBoundingClientRect().left;
    needsClearance = !last || Array.from(fragments).some((fragment) =>
      fragment.top === last.top && fragment.right - left > limit);
    measuredText.textContent = "";
  }
  if (needsClearance) {
    review.setAttribute("data-text-above", "");
    editor.scrollTop = scrollTop;
  }
}

function updateEditor() {
  const ready = state.phase === "ready";
  apply.disabled = !ready || pending || !editor.value.trim();
  editor.readOnly = !ready || pending;
  layoutReviewText();
}

window.addEventListener("resize", layoutReviewText);

editor.addEventListener("input", () => {
  if (state.phase !== "ready" || pending) return;
  if (new TextEncoder().encode(editor.value).length > maxBytes) {
    editor.value = acceptedText;
    byId("edit-status").textContent = "The edit exceeds 128 KiB. Your previous text was kept.";
    layoutReviewText();
    return;
  }
  byId("edit-status").textContent = "";
  acceptedText = editor.value; editedSinceRender = true;
  state = { ...state, refined: acceptedText, unchanged: acceptedText === state.original };
  updateEditor();
  void api.edit(state.id, acceptedText).catch(() => {});
});

function renderAccount(account) {
  accountState = account;
  const picker = byId("account-profile"); picker.replaceChildren();
  const add = document.createElement("option"); add.value = ""; add.textContent = "Add a connection"; picker.append(add);
  for (const profile of account.profiles) {
    const option = document.createElement("option"); option.value = profile.id; option.textContent = profile.label; picker.append(option);
  }
  picker.value = account.active || "";
  byId("account-status").textContent = account.sharing ? "Using ChatGPT plan. Usage counts toward your existing plan limits."
    : account.connected ? "Connected. Allow ChatGPT plan usage to enable refinement." : "Connect your ChatGPT plan for direct refinement.";
  byId("account-signout").disabled = accountPending || !account.connected;
}

async function accountAction(action, id) {
  if (action === "cancel") { await api.account("cancel"); return; }
  if (accountPending) return;
  accountPending = true;
  byId("account-signin").disabled = true; byId("account-profile").disabled = true;
  byId("account-signout").disabled = true;
  byId("account-cancel").hidden = action !== "signin";
  if (action === "signin") byId("account-message").textContent = "Finish signing in and allow ChatGPT plan usage in your browser.";
  try {
    const result = await api.account(action, id);
    if (state.phase !== "settings") return;
    if (result.account) renderAccount(result.account);
    if (result.message) byId("account-message").textContent = result.message;
  } catch {
    if (state.phase === "settings") byId("account-message").textContent = "The ChatGPT connection could not be updated. Try again.";
  } finally {
    accountPending = false;
    byId("account-signin").disabled = false; byId("account-profile").disabled = false;
    byId("account-cancel").hidden = true;
    if (accountState) renderAccount(accountState);
  }
}

function settingsButton() {
  byId("save-settings").textContent = settingsTab === "model" ? "Save provider" : "Save general settings";
  byId("save-settings").disabled = settingsPending || startupPending || settingsTab === "model" && (modelPending || !loadedModel);
  byId("start-at-login").disabled = startupPending || settingsPending || !startupState?.available;
}

function renderStartup(value) {
  startupState = value;
  byId("start-at-login").checked = Boolean(value?.enabled);
  byId("startup-status").textContent = value?.message || "";
  settingsButton();
}

function selectSettingsTab(tab, focus = false) {
  settingsTab = tab;
  for (const name of ["model", "refine"]) {
    const selected = name === tab;
    byId(`${name}-tab`).setAttribute("aria-selected", String(selected));
    byId(`${name}-tab`).tabIndex = selected ? 0 : -1;
    byId(`${name}-panel`).hidden = !selected;
  }
  byId("settings-content").scrollTop = 0;
  byId("model-status").hidden = tab !== "model";
  byId("config-status").hidden = tab !== "refine";
  if (focus) byId(`${tab}-tab`).focus();
  settingsButton();
}

function keyHint() {
  const provider = byId("model-provider").value;
  const same = loadedModel?.has_api_key && loadedModel.settings.provider === provider &&
    (loadedModel.settings.base_url || baseUrls[provider] || "") === byId("model-base-url").value.replace(/\/+$/, "");
  byId("model-api-key").placeholder = same ? "Saved key — leave blank to keep" : "Enter an API key";
  byId("api-key-status").textContent = same ? "A key is saved securely for this provider and URL. Leave blank to keep it."
    : "Enter a key, or configure this provider's API key environment variable. Keys stay encrypted on this device.";
}

function providerChanged(reset = true) {
  const provider = byId("model-provider").value, api = apiProviders.includes(provider);
  if (reset) {
    byId("model-name").value = ["openai_chatgpt", "openai_api"].includes(provider) ? "gpt-6-luna" : "";
    byId("model-base-url").value = baseUrls[provider] || "";
    byId("model-reasoning").value = provider === "openai_chatgpt" ? "none" : "";
    byId("model-key-env").value = keyVariables[provider] || "";
    byId("model-api-key").value = "";
    byId("model-status").textContent = "Save provider to use this configuration.";
  }
  byId("chatgpt-connection").hidden = provider !== "openai_chatgpt";
  byId("api-connection").hidden = !api;
  byId("api-model-options").hidden = !api;
  for (const element of [...byId("api-connection").querySelectorAll("input"), ...byId("api-model-options").querySelectorAll("input, select")]) element.disabled = !api;
  byId("model-base-url").readOnly = ["openai_api", "openrouter"].includes(provider);
  byId("output-format-label").hidden = !["openrouter", "openai_compatible"].includes(provider);
  byId("model-output-format").disabled = !["openrouter", "openai_compatible"].includes(provider);
  byId("reasoning-label").hidden = provider === "anthropic";
  byId("model-reasoning").disabled = provider === "anthropic";
  keyHint();
}

function renderModel(value) {
  loadedModel = value;
  const model = value.settings, provider = model.provider;
  byId("model-provider").value = provider;
  byId("model-name").value = model.model || (provider === "openai_chatgpt" ? "gpt-6-luna" : "");
  byId("model-base-url").value = model.base_url || baseUrls[provider] || "";
  byId("model-reasoning").value = model.model_reasoning_effort || (provider === "openai_chatgpt" ? "none" : "");
  byId("model-timeout").value = model.timeout_seconds || 60;
  byId("model-max-tokens").value = model.max_output_tokens || 16384;
  byId("model-output-format").value = model.response_format || "prompt";
  byId("model-key-env").value = model.api_key_env || keyVariables[provider] || "";
  byId("model-api-key").value = "";
  providerChanged(false);
}

async function loadModel(epoch) {
  modelPending = true; loadedModel = undefined; settingsButton();
  byId("model-status").textContent = "Loading provider settings…";
  try {
    const result = await api.model("get");
    if (state.phase !== "settings" || epoch !== settingsEpoch) return;
    if (result.ok && result.model) {
      renderModel(result.model);
      byId("model-status").textContent = result.model.provider_removed
        ? "Codex CLI refinement was removed. Choose a provider and select Save provider to switch." : "";
    } else byId("model-status").textContent = result.message || "Could not load the provider. Check Advanced settings in General.";
  } catch {
    if (epoch === settingsEpoch) byId("model-status").textContent = "Could not load the provider. Check Advanced settings in General.";
  } finally { if (epoch === settingsEpoch) { modelPending = false; settingsButton(); } }
}

function render(value) {
  state = value; pending = false;
  const settings = state.phase === "settings";
  const ready = state.phase === "ready";
  form.hidden = !settings; byId("review").hidden = settings; byId("settings-header").hidden = !settings;
  editor.hidden = !ready;
  editor.value = ready ? state.refined || "" : "";
  acceptedText = editor.value; editedSinceRender = false;
  byId("edit-status").textContent = "";
  byId("apply").hidden = !["refining", "ready", "failed", "applying"].includes(state.phase);
  const messages = {
    welcome: `Focus an input, then press ${state.shortcut || "Ctrl+Alt+R"}.`,
    refining: "Refining your draft…",
    failed: "Refinement unavailable. Your original draft is still in its input.",
    applying: "Updating the original input…",
  };
  const status = byId("review-status");
  status.hidden = ready;
  status.textContent = ready ? "" : state.message || messages[state.phase] || "";
  updateEditor();
  if (settings) {
    renderStartup(state.startup);
    for (const [key, value] of Object.entries(state.config)) if (key !== "refinement") form.elements.namedItem(key).value = value;
    const preferences = { translate: false, target_language: "en", style: "preserve", ...state.config.refinement };
    byId("refine-translate").checked = preferences.translate;
    byId("refine-language").value = preferences.target_language;
    byId("refine-language").disabled = !preferences.translate;
    byId("refine-style").value = preferences.style;
    byId("advanced-settings").open = false;
    byId("model-advanced").open = false;
    byId("settings-content").scrollTop = 0;
    byId("config-status").textContent = state.message || "";
    runtimeChanged();
    selectSettingsTab("model");
    void loadModel(++settingsEpoch);
    void accountAction("status");
  } else { settingsEpoch++; byId("model-api-key").value = ""; }
  if (ready) editor.focus({ preventScroll: true });
}

async function applyRefinement() {
  if (pending || state.phase !== "ready" || !state.id || !editor.value.trim()) return;
  pending = true; updateEditor();
  try { await api.decide(state.id, "apply", editedSinceRender ? editor.value : undefined); }
  finally { pending = false; updateEditor(); }
}

function runtimeChanged() {
  byId("distribution-label").hidden = form.elements.namedItem("runtime").value !== "wsl";
  form.elements.namedItem("distribution").required = form.elements.namedItem("runtime").value === "wsl";
}
byId("apply").addEventListener("click", () => void applyRefinement());
byId("close").addEventListener("click", () => void api.dismiss());
byId("account-signin").addEventListener("click", () => void accountAction("signin", byId("account-profile").value || undefined));
byId("account-profile").addEventListener("change", () => {
  const id = byId("account-profile").value;
  if (id) void accountAction("select", id);
});
byId("account-signout").addEventListener("click", () => void accountAction("signout"));
byId("account-usage").addEventListener("click", () => void accountAction("usage"));
byId("account-cancel").addEventListener("click", () => void accountAction("cancel"));
form.elements.namedItem("runtime").addEventListener("change", runtimeChanged);
byId("model-provider").addEventListener("change", () => providerChanged());
byId("model-base-url").addEventListener("input", () => { byId("model-api-key").value = ""; keyHint(); });
byId("model-panel").addEventListener("input", () => {
  if (loadedModel && !modelPending && !settingsPending) byId("model-status").textContent = "Unsaved provider changes.";
});
byId("refine-panel").addEventListener("input", () => { byId("config-status").textContent = ""; });
byId("refine-translate").addEventListener("change", () => { byId("refine-language").disabled = !byId("refine-translate").checked; });
byId("start-at-login").addEventListener("change", async () => {
  if (startupPending || settingsPending || !startupState?.available) return;
  const previous = startupState, epoch = settingsEpoch;
  startupPending = true; settingsButton();
  byId("startup-status").textContent = "Updating Windows startup settings…";
  try {
    const result = await api.startup(byId("start-at-login").checked);
    if (state.phase !== "settings" || epoch !== settingsEpoch) return;
    renderStartup(result.startup || previous);
    byId("startup-status").textContent = result.message || "Could not change startup settings. Try again.";
  } catch {
    if (state.phase === "settings" && epoch === settingsEpoch) {
      renderStartup(previous);
      byId("startup-status").textContent = "Could not change startup settings. Try again.";
    }
  } finally { startupPending = false; settingsButton(); }
});
for (const tab of ["model", "refine"]) byId(`${tab}-tab`).addEventListener("click", () => selectSettingsTab(tab));
document.querySelector('[role="tablist"]').addEventListener("keydown", (event) => {
  if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  selectSettingsTab(event.key === "Home" ? "model" : event.key === "End" ? "refine" : settingsTab === "model" ? "refine" : "model", true);
});
form.addEventListener("invalid", (event) => {
  const panel = event.target.closest('[role="tabpanel"]');
  if (panel) selectSettingsTab(panel.id === "model-panel" ? "model" : "refine");
  const disclosure = event.target.closest("details");
  if (disclosure) disclosure.open = true;
  event.target.scrollIntoView({ block: "nearest" });
}, true);
byId("provider").addEventListener("click", async () => {
  const result = await api.provider(); byId("config-status").textContent = result.message;
});
byId("check").addEventListener("click", async () => {
  const button = byId("check");
  button.disabled = true; byId("config-status").textContent = "Checking backend prerequisites…";
  try {
    const result = await api.check(Object.fromEntries(new FormData(form)));
    if (state.phase === "settings") byId("config-status").textContent = result.message;
  } finally { button.disabled = false; }
});
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (settingsPending || startupPending || settingsTab === "model" && (modelPending || !loadedModel)) return;
  for (const input of byId(`${settingsTab}-panel`).querySelectorAll("input, select")) {
    if (!input.disabled && !input.reportValidity()) return;
  }
  settingsPending = true; settingsButton();
  const epoch = settingsEpoch, tab = settingsTab;
  try {
    if (tab === "model") {
      const provider = byId("model-provider").value;
      const model = { provider, timeout_seconds: Number(byId("model-timeout").value) };
      if (byId("model-name").value.trim()) model.model = byId("model-name").value.trim();
      if (!byId("model-reasoning").disabled && byId("model-reasoning").value) model.model_reasoning_effort = byId("model-reasoning").value;
      if (apiProviders.includes(provider)) {
        Object.assign(model, { base_url: byId("model-base-url").value, max_output_tokens: Number(byId("model-max-tokens").value) });
        if (!byId("model-output-format").disabled) model.response_format = byId("model-output-format").value;
        if (byId("model-key-env").value) model.api_key_env = byId("model-key-env").value;
      }
      const result = await api.model("save", { revision: loadedModel.revision, settings: model, api_key: byId("model-api-key").value });
      if (state.phase !== "settings" || epoch !== settingsEpoch) return;
      if (result.ok && result.model) renderModel(result.model);
      byId("model-status").textContent = result.message || (result.ok ? "Model provider saved." : "Could not save the provider.");
    } else {
      const value = { ...Object.fromEntries(new FormData(form)), refinement: { translate: byId("refine-translate").checked,
        target_language: byId("refine-language").value, style: byId("refine-style").value } };
      const result = await api.save(value);
      if (state.phase === "settings" && epoch === settingsEpoch && !result.ok) byId("config-status").textContent = result.message;
    }
  } catch {
    if (state.phase === "settings" && epoch === settingsEpoch) byId(tab === "model" ? "model-status" : "config-status").textContent = "Could not save settings. Try again.";
  } finally { settingsPending = false; settingsButton(); }
});
document.addEventListener("keydown", (event) => {
  if (event.isComposing) return;
  if (event.key === "Escape") { event.preventDefault(); void api.dismiss(); }
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && state.phase === "ready") {
    event.preventDefault(); void applyRefinement();
  }
});
api.onState(render);
void api.state().then(render);

"use strict";

const byId = (id) => document.getElementById(id);
const invoke = (action, value = null) => window.__TAURI__.core.invoke("settings_action", { action, value });
const { use: useLanguage, text, languages } = window.synumiLocale;
const languagePicker = byId("interface-language");
const themePicker = byId("interface-theme");
const refinementStyle = byId("refine-style");
const customStyle = byId("refine-custom-style");
const invalidCustomStyle = "Enter a custom style of 1–1,000 characters.";
for (const [code, name] of Object.entries(languages)) {
  const option = new Option(name, code);
  option.lang = code;
  languagePicker.append(option);
}
let uiLanguage = "system";
let uiTheme = "system";

function setText(id, value) {
  const element = byId(id);
  delete element.dataset.i18n;
  element.textContent = value;
}
function setMessage(id, key) {
  if (!key) return setText(id, "");
  const element = byId(id);
  element.dataset.i18n = key;
  element.textContent = text(key);
}
const errorKeys = new Map([
  ["Invalid interface language.", "invalidLanguage"],
  ["Invalid interface theme.", "invalidTheme"],
  ["Could not save your preferences.", "saveFailed"],
  ["This shortcut is unavailable. Choose another combination.", "shortcutUnavailable"],
  ["Enter a valid shortcut with a modifier, for example Ctrl+Alt+R.", "shortcutInvalid"],
  ["Invalid refinement preferences.", "refinementInvalid"],
  [invalidCustomStyle, "customStyleInvalid"],
  ["Sign-in cancelled.", "signInCancelled"],
  ["The selected ChatGPT model is unavailable to this connection.", "accountModelUnavailable"],
  ["Could not read or change Windows startup settings.", "startupFailed"],
  ["Could not read or change login settings.", "startupFailed"],
  ["Could not read or save encrypted Windows credentials.", "providerKeyStorage"],
  ["Could not read or save credentials in the macOS Keychain.", "providerKeyStorage"],
  ["Open Settings to configure the provider and credentials.", "workerSetup"],
]);
const providerErrorKeys = new Set([
  "baseUrlRequired", "baseUrlInvalid", "baseUrlHttpsRequired", "baseUrlExtraParts",
  "baseUrlEndpointPath", "baseUrlFixedProvider", "providerFieldsInvalid", "providerKeyInvalid",
  "providerFileReadFailed", "providerFileWriteFailed", "providerFileChanged",
]);
function setError(id, error) {
  const message = String(error);
  const key = providerErrorKeys.has(message) ? message : errorKeys.get(message);
  if (key) setMessage(id, key);
  else setText(id, message);
}

function renderLanguage(preference) {
  uiLanguage = languagePicker.value = preference;
  useLanguage(uiLanguage);
  if (byId("model-status").dataset.i18n === "providerConnected") renderConnectionSuccess();
}

languagePicker.addEventListener("change", async () => {
  const selected = languagePicker.value;
  languagePicker.disabled = true;
  try {
    renderLanguage(await invoke("language_set", selected));
    setMessage("interface-language-status", "languageSaved");
  } catch (error) {
    languagePicker.value = uiLanguage;
    setError("interface-language-status", error);
  } finally {
    languagePicker.disabled = false;
  }
});

function renderTheme(preference) {
  uiTheme = preference;
  for (const option of themePicker.querySelectorAll("input")) option.checked = option.value === preference;
}

themePicker.addEventListener("change", async (event) => {
  const option = event.target;
  const hadFocus = document.activeElement === option;
  if (themePicker.disabled) return;
  themePicker.disabled = true;
  const status = "interface-theme-status";
  setMessage(status, "");
  try {
    renderTheme(await invoke("theme_set", option.value));
  } catch (error) {
    renderTheme(uiTheme);
    setError(status, error);
  } finally {
    themePicker.disabled = false;
    if (hadFocus && document.activeElement === document.body) {
      themePicker.querySelector("input:checked")?.focus({ preventScroll: true });
    }
  }
});
const baseUrls = { openai_api: "https://api.openai.com/v1", openrouter: "https://openrouter.ai/api/v1", anthropic: "https://api.anthropic.com/v1" };
const baseUrlHelpKeys = { openai_compatible: "compatibleBaseUrlHelp", anthropic: "anthropicBaseUrlHelp" };
const keyVariables = { openai_api: "OPENAI_API_KEY", openrouter: "OPENROUTER_API_KEY", anthropic: "ANTHROPIC_API_KEY", openai_compatible: "WORD_REFINER_API_KEY" };
const form = byId("configuration");
const tabList = form.querySelector('[role="tablist"]');
const tabs = tabList.querySelectorAll('[role="tab"]');
const modelTab = byId("model-tab");
const modelStatus = byId("model-status");
const providerPicker = byId("model-provider");
const accountModelPicker = byId("account-model");
const save = byId("save-settings");
const picker = byId("account-profile");
const startup = byId("start-at-login");
const startupApprove = byId("startup-approve");
const accessibilityButton = byId("accessibility-permission");
const accessibilityRecheck = byId("accessibility-recheck");
const shortcutButton = byId("refinement-shortcut");
let tab = 0, model, general, account, startupState, accountBusy = true, saving = false;
let accountModels, accountModel = "";
let shortcutDraft, recordingShortcut = false;
let accessibilityFeedback, accessibilityRequest = 0;
let startupRequest = 0, changingStartup = false;

const windowAction = (action) => window.__TAURI__.core.invoke("settings_window", { action });
const windowControls = document.querySelector(".window-controls");
const maximize = windowControls.querySelector('[data-window-action="maximize"]');
let windowStateFrame;

function syncWindowState() {
  cancelAnimationFrame(windowStateFrame);
  windowStateFrame = requestAnimationFrame(async () => {
    try {
      const maximized = await windowAction("state");
      document.documentElement.toggleAttribute("data-maximized", maximized);
      const key = maximized ? "restore" : "maximize";
      maximize.setAttribute("data-i18n-aria-label", key);
      maximize.setAttribute("data-i18n-title", key);
      const label = text(key);
      maximize.setAttribute("aria-label", label);
      maximize.title = label;
    } catch { /* The window may have closed before the state request completed. */ }
  });
}

for (const button of windowControls.querySelectorAll("button")) {
  button.addEventListener("click", () => void windowAction(button.dataset.windowAction).catch(() => {}));
}
byId("settings-drag").addEventListener("mousedown", (event) => {
  if (event.button !== 0 || ![1, 2].includes(event.detail)) return;
  event.preventDefault();
  void windowAction(event.detail === 2 ? "maximize" : "drag").catch(() => {});
});
window.addEventListener("resize", syncWindowState);
syncWindowState();

function showTab(index, focus = false) {
  if (index !== tab) byId("settings-content").scrollTop = 0;
  tab = index;
  const onModel = tabs[tab] === modelTab;
  if (onModel) stopShortcutRecording();
  tabs.forEach((button, position) => {
    button.setAttribute("aria-selected", String(position === index));
    button.tabIndex = position === index ? 0 : -1;
    byId(button.getAttribute("aria-controls")).hidden = position !== index;
  });
  const chatgpt = providerPicker.value === "openai_chatgpt";
  const providerAction = chatgpt ? "saveProvider" : "saveAndTestProvider";
  setMessage("save-settings", onModel ? providerAction : "saveGeneral");
  save.disabled = saving || (onModel ? !model || accountBusy || (chatgpt && !accountModelPicker.value) : !general);
  modelStatus.hidden = !onModel;
  byId("config-status").hidden = onModel;
  if (focus) tabs[index].focus();
  if (onModel && chatgpt && accountModels === undefined) void loadAccountModels();
}

tabs.forEach((button, index) => button.addEventListener("click", () => showTab(index)));
tabList.addEventListener("keydown", (event) => {
  if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  showTab(event.key === "Home" ? 0 : event.key === "End" ? 1 : 1 - tab, true);
});

function keyHint() {
  const provider = providerPicker.value;
  const savedAtSameEndpoint = model?.has_api_key && model.settings.provider === provider &&
    (model.settings.base_url || baseUrls[provider]) === byId("model-base-url").value.trim().replace(/\/+$/, "");
  byId("model-api-key").placeholder = savedAtSameEndpoint ? "••••••••" : "";
  setMessage("api-key-status", savedAtSameEndpoint ? "storedKeyHint" : "apiKeyHint");
}

function providerFields() {
  const provider = providerPicker.value;
  const chatgpt = provider === "openai_chatgpt";
  const baseUrl = byId("model-base-url");
  const baseUrlHelp = byId("model-base-url-help");
  const helpKey = baseUrlHelpKeys[provider];
  byId("chatgpt-connection").hidden = !chatgpt;
  byId("api-connection").hidden = chatgpt;
  byId("account-models").hidden = !chatgpt;
  byId("model-name").hidden = chatgpt;
  byId("api-model-options").hidden = chatgpt;
  baseUrl.readOnly = ["openai_api", "openrouter"].includes(provider);
  setMessage(baseUrlHelp.id, helpKey);
  baseUrlHelp.hidden = !helpKey;
  if (helpKey) baseUrl.setAttribute("aria-describedby", baseUrlHelp.id);
  else baseUrl.removeAttribute("aria-describedby");
  byId("output-format-label").hidden = !["openrouter", "openai_compatible"].includes(provider);
  byId("reasoning-label").hidden = provider === "anthropic";
  keyHint();
}

function renderModel(value) {
  model = value;
  const current = value.settings;
  providerPicker.value = current.provider;
  byId("model-name").value = current.provider === "openai_chatgpt" ? "" : current.model || "";
  resetAccountModel();
  byId("model-base-url").value = current.base_url || baseUrls[current.provider] || "";
  byId("model-reasoning").value = current.model_reasoning_effort || "";
  byId("model-timeout").value = current.timeout_seconds || 60;
  byId("model-max-tokens").value = current.max_output_tokens || 16384;
  byId("model-output-format").value = current.response_format || "prompt";
  byId("model-key-env").value = current.api_key_env || keyVariables[current.provider] || "";
  byId("model-api-key").value = "";
  providerFields();
}

providerPicker.addEventListener("change", (event) => {
  const provider = event.target.value;
  if (provider === model?.settings.provider) {
    renderModel(model);
  } else {
    byId("model-name").value = "";
    resetAccountModel();
    byId("model-base-url").value = baseUrls[provider] || "";
    byId("model-reasoning").value = "";
    byId("model-key-env").value = keyVariables[provider] || "";
    byId("model-api-key").value = "";
    byId("model-output-format").value = "prompt";
    providerFields();
  }
  setMessage("model-status", "saveProviderHint");
  showTab(tab);
});
byId("model-base-url").addEventListener("input", keyHint);
byId("model-panel").addEventListener("input", () => {
  if (modelStatus.dataset.i18n === "providerConnected") setMessage("model-status", "saveProviderHint");
});

function renderAccount() {
  const add = new Option(text("addConnection"), "");
  add.dataset.i18n = "addConnection";
  picker.replaceChildren(add, ...((account?.profiles || []).map((profile) =>
    new Option(profile.label, profile.id))));
  picker.value = account?.active || "";
  setMessage("account-status", account?.sharing ? "accountSharing" : account?.connected
    ? "accountNeedsSharing" : "accountDisconnected");
  picker.disabled = accountBusy;
  byId("account-signin").disabled = accountBusy;
  byId("account-signout").disabled = accountBusy || !account?.connected;
  renderAccountModels();
}

function resetAccountModel() {
  const saved = model?.settings.provider === "openai_chatgpt" ? model.settings.model : "";
  accountModel = saved || model?.default_chatgpt_model || "";
  renderAccountModels();
}

function renderAccountModels() {
  const models = accountModels ?? [];
  const fallback = account?.sharing && accountModels == null ? model?.default_chatgpt_model || "" : "";
  const placeholder = new Option(text("chooseModel"), "");
  placeholder.dataset.i18n = "chooseModel";
  const options = fallback ? [fallback] : models;
  accountModelPicker.replaceChildren(placeholder, ...options.map((id) => new Option(id, id)));
  accountModelPicker.value = models.includes(accountModel) ? accountModel : fallback;
  accountModelPicker.disabled = accountBusy || models.length === 0;
  byId("account-model-refresh").disabled = accountBusy || !account?.sharing;
  const message = !account?.sharing ? "accountModelsNeedConnection" :
    accountModels === undefined ? "accountModelsLoading" :
    accountModels === null ? (fallback ? "accountModelsFailedWithDefault" : "accountModelsFailed") :
    models.length === 0 ? "accountModelsEmpty" :
    accountModel && !accountModelPicker.value ? "accountModelUnavailable" : "";
  setMessage("account-model-status", message);
  byId("account-model-status").hidden = !message;
}

async function loadAccountModels() {
  if (accountBusy || saving || !account?.sharing) return;
  accountBusy = true;
  accountModels = undefined;
  renderAccount();
  showTab(tab);
  try {
    accountModels = await invoke("account_models");
  } catch {
    accountModels = null;
  } finally {
    accountBusy = false;
    renderAccount();
    showTab(tab);
  }
}

async function accountAction(action, value) {
  if (accountBusy || saving) return;
  accountBusy = true;
  renderAccount();
  showTab(tab);
  byId("account-cancel").hidden = action !== "signin";
  setMessage("account-message", action === "signin" ? "signInBrowser" : "");
  try {
    const result = await invoke(`account_${action}`, value);
    if (action !== "usage") {
      account = result;
      accountModels = undefined;
      resetAccountModel();
    }
    if (action === "signin") setMessage("account-message", result.connected ? "connected" : "");
    if (action === "signout") setMessage("account-message", result.revoked ? "signedOut" : "signOutUnconfirmed");
  } catch (error) { setError("account-message", error); }
  finally {
    accountBusy = false;
    renderAccount();
    byId("account-cancel").hidden = true;
    showTab(tab);
  }
}

byId("account-signin").addEventListener("click", () => void accountAction("signin", picker.value || null));
picker.addEventListener("change", () => { if (picker.value) void accountAction("select", picker.value); });
byId("account-signout").addEventListener("click", () => void accountAction("signout"));
byId("account-usage").addEventListener("click", () => void accountAction("usage"));
byId("account-cancel").addEventListener("click", () => void invoke("account_cancel").catch((error) => setError("account-message", error)));
byId("account-model-refresh").addEventListener("click", () => void loadAccountModels());
accountModelPicker.addEventListener("change", () => {
  accountModel = accountModelPicker.value;
  setMessage("account-model-status", "");
  byId("account-model-status").hidden = true;
  setMessage("model-status", "saveProviderHint");
  showTab(tab);
});

const shortcutNamedKeys = new Set([
  "Backspace", "Tab", "Enter", "CapsLock", "PageUp", "PageDown", "End", "Home", "ArrowLeft", "ArrowUp",
  "ArrowRight", "ArrowDown", "PrintScreen", "Insert", "Delete", "NumLock", "ScrollLock", "Pause",
  "AudioVolumeDown", "AudioVolumeUp", "AudioVolumeMute", "MediaPlay", "MediaPause", "MediaPlayPause",
  "MediaStop", "MediaTrackNext", "MediaTrackPrevious",
]);
// WebView2 reports Windows virtual keys for these layout-dependent keys on keydown.
const shortcutVirtualKeys = {
  106: "NumpadMultiply", 107: "NumpadAdd", 109: "NumpadSubtract", 110: "NumpadDecimal", 111: "NumpadDivide",
  186: ";", 187: "=", 188: ",", 189: "-", 190: ".", 191: "/", 192: "`", 219: "[", 220: "\\", 221: "]", 222: "'",
};

function shortcutKey({ key, keyCode, code }) {
  if (key === " ") return "Space";
  if (shortcutNamedKeys.has(key) || /^F(?:[1-9]|1\d|2[0-4])$/.test(key)) return key;
  if (general.platform === "macos") {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit[0-9]$/.test(code)) return code.slice(5);
    if (/^Numpad(?:\d|Multiply|Add|Subtract|Decimal|Divide)$/.test(code)) return code;
    return { Semicolon: ";", Equal: "=", Comma: ",", Minus: "-", Period: ".", Slash: "/", Backquote: "`",
      BracketLeft: "[", Backslash: "\\", BracketRight: "]", Quote: "'" }[code];
  }
  if (keyCode >= 96 && keyCode <= 105) return `Numpad${keyCode - 96}`;
  if ((keyCode >= 48 && keyCode <= 57) || (keyCode >= 65 && keyCode <= 90)) return String.fromCharCode(keyCode);
  return shortcutVirtualKeys[keyCode];
}

function renderShortcut() {
  shortcutButton.toggleAttribute("data-recording", recordingShortcut);
  byId("shortcut-value").dir = recordingShortcut ? "auto" : "ltr";
  if (recordingShortcut) setMessage("shortcut-value", "pressShortcut");
  else setText("shortcut-value", general.platform === "macos" ? shortcutDraft.split("+")
    .map(key => ({ Super: "⌘", Alt: "⌥", Ctrl: "⌃", Shift: "⇧" }[key] || key)).join(" + ") : shortcutDraft);
  setMessage("shortcut-help", recordingShortcut ? "shortcutRecording" :
    shortcutDraft !== general.shortcut ? "shortcutSaveHint" : "recordShortcut");
}

function stopShortcutRecording() {
  if (!recordingShortcut) return;
  recordingShortcut = false;
  renderShortcut();
}

function recordShortcut(label) {
  shortcutDraft = label;
  stopShortcutRecording();
  setText("config-status", "");
}

shortcutButton.addEventListener("click", () => {
  if (!general || saving) return;
  recordingShortcut = !recordingShortcut;
  renderShortcut();
});
shortcutButton.addEventListener("blur", stopShortcutRecording);
window.addEventListener("blur", stopShortcutRecording);
window.addEventListener("synumi-registered-shortcut", () => {
  if (recordingShortcut && document.activeElement === shortcutButton) recordShortcut(general.shortcut);
});
shortcutButton.addEventListener("keydown", (event) => {
  if (event.repeat && ["Enter", " "].includes(event.key)) event.preventDefault();
  if (!recordingShortcut || (event.key === "Tab" && !event.ctrlKey && !event.altKey && !event.metaKey)) return;
  event.preventDefault();
  if (event.repeat || event.isComposing || event.getModifierState("AltGraph") ||
    ["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(event.key)) return;
  if (event.key === "Escape") {
    stopShortcutRecording();
    return;
  }
  const modifiers = [];
  if (event.ctrlKey) modifiers.push("Ctrl");
  if (event.altKey) modifiers.push("Alt");
  if (event.shiftKey) modifiers.push("Shift");
  if (event.metaKey) modifiers.push("Super");
  const key = shortcutKey(event);
  if (!modifiers.length || !key) {
    setMessage("shortcut-help", "shortcutKeyHint");
    return;
  }
  recordShortcut([...modifiers, key].join("+"));
});

function renderCustomStyle() {
  const active = refinementStyle.value === "custom";
  byId("custom-style-row").hidden = !active;
  customStyle.disabled = !active;
}

refinementStyle.addEventListener("change", renderCustomStyle);

function renderGeneral(value) {
  general = value;
  shortcutDraft = value.shortcut;
  shortcutButton.disabled = false;
  byId("accessibility-row").hidden = value.platform !== "macos";
  renderShortcut();
  byId("refine-translate").checked = value.refinement.translate;
  byId("refine-language").value = value.refinement.target_language;
  byId("refine-language").disabled = !value.refinement.translate;
  refinementStyle.value = value.refinement.style;
  customStyle.value = value.refinement.custom_style ?? "";
  renderCustomStyle();
  setMessage("config-status", value.registered ? "" : "shortcutUnavailable");
}

async function checkAccessibility() {
  if (general?.platform !== "macos") return;
  const request = ++accessibilityRequest;
  let trusted;
  try {
    ({ trusted } = await invoke("accessibility_get"));
  } catch { /* An unreadable status is displayed separately from a denial. */ }
  if (request !== accessibilityRequest) return;
  if (trusted === true) accessibilityFeedback = undefined;
  const message = trusted === true ? "accessibilityAllowed" :
    trusted !== false ? "accessibilityCheckFailed" :
    accessibilityFeedback ?? "accessibilityHelp";
  if (byId("accessibility-status").dataset.i18n !== message) setMessage("accessibility-status", message);
  if (trusted === true && document.activeElement === accessibilityButton) accessibilityRecheck.focus();
  accessibilityButton.hidden = trusted === true;
}

accessibilityButton.addEventListener("click", async () => {
  if (general?.platform !== "macos" || accessibilityButton.disabled) return;
  accessibilityButton.disabled = true;
  accessibilityFeedback = "accessibilityOpening";
  setMessage("accessibility-status", accessibilityFeedback);
  try {
    await invoke("accessibility_open");
    accessibilityFeedback = "accessibilityWaiting";
  } catch {
    accessibilityFeedback = "accessibilityOpenFailed";
  } finally {
    accessibilityButton.disabled = false;
    void checkAccessibility();
  }
});

accessibilityRecheck.addEventListener("click", () => {
  accessibilityFeedback = "accessibilityStillNeeded";
  void checkAccessibility();
});

function refreshMacSettings() {
  if (general?.platform !== "macos" || document.visibilityState === "hidden") return;
  void checkAccessibility();
  void refreshStartup();
}
window.addEventListener("focus", refreshMacSettings);
document.addEventListener("visibilitychange", refreshMacSettings);

function renderStartup(state) {
  startupState = state;
  startup.checked = state.enabled || state.requires_approval === true;
  startup.disabled = !state.available;
  startupApprove.hidden = state.requires_approval !== true;
  let message = "";
  if (!state.available) message = "startupUnavailable";
  else if (state.requires_approval) message = "startupNeedsApproval";
  else if (state.disabled_by_windows) message = "startupDisabled";
  else if (general?.platform === "macos") message = state.enabled ? "startupEnabled" : "startupOff";
  setMessage("startup-status", message);
}

async function refreshStartup() {
  if (changingStartup) return;
  const request = ++startupRequest;
  try {
    const state = await invoke("startup_get");
    if (request === startupRequest) renderStartup(state);
  } catch (error) {
    if (request === startupRequest) setError("startup-status", error);
  }
}

byId("refine-translate").addEventListener("change", (event) => { byId("refine-language").disabled = !event.target.checked; });
startupApprove.addEventListener("click", () => void invoke("startup_open").catch((error) => setError("startup-status", error)));
startup.addEventListener("change", async () => {
  if (changingStartup) return;
  changingStartup = true;
  ++startupRequest;
  startup.disabled = true;
  try { renderStartup(await invoke("startup_set", startup.checked)); }
  catch (error) {
    if (startupState) renderStartup(startupState);
    setError("startup-status", error);
  } finally { changingStartup = false; }
});

function providerPayload() {
  const provider = providerPicker.value;
  const selectedModel = provider === "openai_chatgpt" ? accountModelPicker.value : byId("model-name").value.trim();
  const settings = { provider, model: selectedModel, timeout_seconds: byId("model-timeout").valueAsNumber };
  if (provider !== "anthropic" && byId("model-reasoning").value) settings.model_reasoning_effort = byId("model-reasoning").value;
  if (provider !== "openai_chatgpt") {
    settings.base_url = byId("model-base-url").value.trim();
    settings.max_output_tokens = byId("model-max-tokens").valueAsNumber;
    if (byId("model-key-env").value) settings.api_key_env = byId("model-key-env").value;
    if (!byId("output-format-label").hidden) settings.response_format = byId("model-output-format").value;
  }
  return { revision: model.revision, settings, api_key: byId("model-api-key").value };
}

const connectionErrorKeys = new Set([
  "providerConnectionAuthorization", "providerConnectionAccessDenied", "providerConnectionBadRequest",
  "providerConnectionNotFound", "providerConnectionRateLimited", "providerConnectionUnavailable",
  "providerConnectionTimeout", "providerConnectionOutput", "providerConnectionChanged",
]);

function renderConnectionSuccess() {
  const provider = providerPicker.selectedOptions[0].textContent;
  modelStatus.dataset.i18n = "providerConnected";
  modelStatus.textContent = text("providerConnected").replace("{provider}", () => provider);
}

async function saveProvider() {
  renderModel(await invoke("model_save", providerPayload()));
  if (model.settings.provider === "openai_chatgpt") {
    setMessage("model-status", "providerSaved");
    return;
  }
  setMessage("model-status", "providerTesting");
  try {
    await invoke("model_test", model.revision);
    renderConnectionSuccess();
  } catch (error) {
    const key = String(error);
    setMessage("model-status", connectionErrorKeys.has(key) ? key : "providerConnectionFailed");
  }
}

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (save.disabled) return;
  stopShortcutRecording();
  const onModel = tabs[tab] === modelTab;
  const status = onModel ? "model-status" : "config-status";
  const panel = byId(onModel ? "model-panel" : "refine-panel");
  for (const field of panel.querySelectorAll("input, select")) {
    if (field.closest("[hidden]") || field.checkValidity()) continue;
    if (field.id === "model-base-url") {
      setMessage(status, field.validity.valueMissing ? "baseUrlRequired" : "baseUrlInvalid");
      field.focus();
      return;
    }
    const details = field.closest("details");
    if (details) details.open = true;
    field.reportValidity();
    return;
  }
  saving = true;
  save.disabled = true;
  panel.inert = true;
  setMessage(status, "saving");
  try {
    if (onModel) await saveProvider();
    else {
      const refinement = {
        translate: byId("refine-translate").checked,
        target_language: byId("refine-language").value,
        style: refinementStyle.value,
      };
      if (refinement.style === "custom") refinement.custom_style = customStyle.value;
      else if (general.refinement.custom_style) refinement.custom_style = general.refinement.custom_style;
      renderGeneral(await invoke("general_save", { shortcut: shortcutDraft, refinement }));
      setMessage(status, "generalSaved");
    }
  } catch (error) {
    setError(status, error);
    if (error === invalidCustomStyle) {
      panel.inert = false;
      customStyle.focus();
    }
  }
  finally { saving = false; panel.inert = false; showTab(tab); }
});

async function initialize() {
  useLanguage("system");
  showTab(0);
  renderAccount();
  void invoke("general_get").then((value) => {
    renderLanguage(value.ui_language ?? "system");
    languagePicker.disabled = false;
    renderTheme(value.ui_theme ?? "system");
    themePicker.disabled = false;
    renderGeneral(value);
    if (value.platform === "macos") {
      if (startupState) renderStartup(startupState);
      void checkAccessibility();
      setInterval(() => {
        if (tab === 0 && document.visibilityState === "visible") void checkAccessibility();
      }, 2000);
    }
  }, (error) => setError("config-status", error)).finally(() => showTab(tab));
  void refreshStartup();
  try {
    renderModel(await invoke("model_get"));
    if (model.provider_removed) setMessage("model-status", "providerRetired");
  } catch (error) { setError("model-status", error); }
  accountBusy = false;
  await accountAction("status");
}

void initialize();

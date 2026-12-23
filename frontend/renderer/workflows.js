"use strict";

(() => {
  const ui = (name) => document.getElementById("workflow-" + name);
  const call = (action, value = null) =>
    window.__TAURI__.core.invoke("settings_action", { action: "workflow_" + action, value });
  const { text, documentSummary } = window.synumiLocale;
  const say = (key, fallback = key) => text(key) || fallback;
  const modes = { text: "Text", audio: "Audio", image: "Image", video: "Video", document: "Document", file: "File" };
  const entryCategories = ["text", "image", "audio", "document"];
  const entryLabels = { focused_text: "workflowInputFocusedEntry", selected_text: "workflowInputSelectedEntry",
    clipboard: "workflowInputClipboardEntry", file: "workflowInputLocalFile", microphone: "workflowMicrophone" };
  const modeName = (kind) => say("workflow" + modes[kind], kind);
  const labels = { input: "Input", llm: "LLM", program: "JavaScript", branch: "Branch", output: "Output" };
  let busy = false, ready = false, session = null, id = null, draft = null;
  let turns = [], history = [], trial = null, attachTrial = false, manualSource = false;
  let draftRevision = null, localRename = null, trialName = null;
  let activeAgent = null;
  let attachedInputFile = null;
  let testCase = null, caseDirty = false, reportView = null;
  let rules = [], ruleInputs = [];
  let agentChanges = new Map();
  let profiles = { default: [], profiles: [] };
  let nodeEfforts = new Map();
  const effortControls = new Map();
  let selectedProfileId = "";
  let providerChanged = false;
  let graphModule, graphView, selectedNode, recordedNode;
  let builtin = false;
  let libraryButtons = [];
  let parameterInputs = [];
  let dependenciesReady = true, dependencyError = "", dependencyReport = null;
  let entries = [], bindings = new Map(), bindingControls = [];
  let entryCategory = "text", entryMethods = [], micTest = null, launchEdited = false;
  let entryPath = null, savedRevision = null, savedLaunchCondition = null, latestInput = null;
  let savedSnapshot = null, hasUnsavedChanges = false, pendingNavigation = null;
  const graph = ui("graph");

  function elem(tag, title) {
    const node = document.createElement(tag);
    if (title !== undefined) node.textContent = title;
    return node;
  }
  function button(title, fn) {
    const item = elem("button", title);
    item.type = "button";
    item.className = "secondary";
    item.addEventListener("click", fn);
    return item;
  }
  function status(key, failed = false, detail = "") {
    const element = ui("status");
    const wasVisible = Boolean(element.textContent);
    element.textContent = key ? [say(key, say("workflowOperationFailed")), detail].filter(Boolean).join(" · ") : "";
    element.toggleAttribute("data-error", failed);
    if (wasVisible !== Boolean(element.textContent)) graphView?.refit();
  }
  function attachmentMode() {
    return scriptedInput()?.modalities.find((kind) => kind === "document" || kind === "file");
  }
  function sendsDocuments() {
    return draft?.nodes.some(node => node.type === "llm" && node.modalities.includes("document"));
  }
  function checked(prefix) {
    return Object.keys(modes).filter((kind) => ui(prefix + "-" + kind)?.checked);
  }
  function parameterEnabled(multiline) {
    const when = multiline?.when;
    if (!when) return true;
    const controller = draft.parameters[when.parameter];
    return (controller?.value ?? controller?.default) === when.equals;
  }
  function multilineValid(value, multiline) {
    return !value.includes("\0") && Array.from(value).length <= multiline.max_chars;
  }
  function setCopy(name, key) {
    const target = ui(name);
    if (target.dataset.i18n === key) return;
    target.dataset.i18n = key;
    target.textContent = say(key);
  }
  function executionSettings() {
    return {
      profile: ui("profile").value || null,
      node_efforts: Object.fromEntries([...nodeEfforts].sort(([a], [b]) => a.localeCompare(b))),
      max_output_tokens: Number(ui("max-tokens").value),
    };
  }
  function outputLimitValid() {
    const limit = Number(ui("max-tokens").value);
    return Number.isInteger(limit) && limit >= 256 && limit <= 65536;
  }
  function localSettings() {
    return {
      shortcut: ui("shortcut").value.trim(), ...executionSettings(),
      source: managedInput() ? null : ui("source").value.trim() || null,
      launch_condition: ui("launch-condition").value,
      ...(scriptedInput() ? { entry_bindings: Object.fromEntries([...bindings].sort()) } : {}),
    };
  }
  function snapshot() {
    const { parameters = {}, ...definition } = draft ?? {};
    const schemas = {}, values = {};
    for (const [key, { value, ...schema }] of Object.entries(parameters)) {
      schemas[key] = schema;
      values[key] = value;
    }
    return {
      definition: JSON.stringify({ ...definition, parameters: schemas }),
      settings: JSON.stringify({ ...localSettings(), values }),
    };
  }
  function updateSaveState(invalidParameters, unavailable) {
    const current = snapshot();
    const newDefinition = !id || current.definition !== savedSnapshot?.definition;
    const settingsChanged = current.settings !== savedSnapshot?.settings;
    hasUnsavedChanges = Boolean(draft && (newDefinition || settingsChanged || invalidParameters || caseDirty));
    const action = !id ? "workflowPublishFirst" : !builtin && newDefinition
      ? "workflowPublishUpdate" : "workflowSaveSettings";
    setCopy("freeze", action);
    setCopy("leave-save", action);
    setCopy("save-state", !id ? "workflowDraftUnpublished" : !builtin && newDefinition
      ? "workflowDraftUnpublishedUpdate" : hasUnsavedChanges ? "workflowUnsaved"
        : builtin ? "workflowSettingsSaved" : "workflowPublished");
    ui("save-state").toggleAttribute("data-unsaved", hasUnsavedChanges);
    ui("leave-save").disabled = ui("freeze").disabled = !hasUnsavedChanges || unavailable;
  }
  function update() {
    let invalidParameters = !outputLimitValid();
    ui("max-tokens").setAttribute("aria-invalid", String(invalidParameters));
    ui("max-tokens-error").hidden = !invalidParameters;
    let invalidEffort = false;
    for (const [id, control] of effortControls) {
      control.input.disabled = busy;
      const invalid = !control.options.some(option => option.value === (nodeEfforts.get(id) || "default"));
      control.input.setAttribute("aria-invalid", String(invalid));
      invalidEffort ||= invalid;
    }
    ui("effort-error").hidden = !invalidEffort;
    invalidParameters ||= invalidEffort;
    for (const { input, row, multiline, error } of parameterInputs) {
      const active = parameterEnabled(multiline);
      row.hidden = !active;
      input.disabled = busy || !active;
      if (multiline) {
        const value = input.value.trim();
        const missing = Boolean(multiline.when && !value);
        const valid = multilineValid(value, multiline);
        const invalid = active && (missing || !valid);
        input.required = active && Boolean(multiline.when);
        input.setAttribute("aria-invalid", String(invalid));
        error.hidden = !invalid;
        error.textContent = !invalid ? "" : missing ? say("workflowParameterTextRequired")
          : say("workflowParameterTextLimit").replace("{max}", multiline.max_chars);
        invalidParameters ||= invalid;
      } else {
        invalidParameters ||= input.validity?.valid === false;
      }
    }
    for (const name of ["new", "import", "back", "profile-save", "history-refresh", "record-shortcut"]) ui(name).disabled = busy || !ready;
    ui("entries-open").disabled = busy || !ready;
    ui("entries-back").disabled = busy;
    for (const input of bindingControls) input.disabled = busy;
    const unbound = bindingControls.some((input) => !input.value);
    ui("input-probe").disabled = busy || unbound;
    micTest?.disable(busy || (ui("entries-panel").hidden && unbound));
    updateEntryControls();
    for (const { id: workflowId, open } of libraryButtons) {
      open.disabled = busy;
      if (session && id === workflowId) open.setAttribute("aria-current", "true");
      else open.removeAttribute("aria-current");
    }
    ui("generate").disabled = busy || builtin || invalidParameters || !ui("request").value.trim();
    ui("rename").disabled = busy;
    ui("attach-input-file").disabled = busy || builtin;
    ui("remove-input-file").disabled = busy;
    ui("remove-input-file").hidden = !attachedInputFile;
    ui("attached-input-file").hidden = !attachedInputFile;
    ui("attached-input-file").textContent = attachedInputFile
      ? [attachedInputFile.name, documentSummary(attachedInputFile.document)].filter(Boolean).join(" · ") : "";
    ui("agent-cancel").hidden = !activeAgent;
    ui("agent-cancel").disabled = Boolean(activeAgent?.cancelled);
    ui("request").disabled = busy || builtin;
    for (const name of ["launch-condition", "profile", "max-tokens", "source", "source-type", "sample", "sample-audio", "sample-vision",
      "test-mode", "test-text", "test-add-rule", "test-remove-audio", "test-remove-vision",
      ...Object.keys(modes).map((mode) => "input-" + mode)]) ui(name).disabled = busy;
    for (const input of ruleInputs) input.disabled = busy;
    ui("test-save").disabled = busy || !caseDirty;
    const needsSources = ui("launch-condition").value === "match_input";
    const changedLaunchCondition = id && ui("launch-condition").value !== savedLaunchCondition;
    setCopy("launch-hint", needsSources && interactiveInput() ? "workflowInteractiveMatchHint"
      : needsSources && usesMicrophone() ? "recordingMatchHint"
      : needsSources ? "workflowLaunchMatchHint" : "workflowLaunchFormHint");
    updateSaveState(invalidParameters, busy || invalidParameters || !draft ||
      (!changedLaunchCondition && !dependenciesReady) ||
      (needsSources && unbound && (!changedLaunchCondition || Boolean(attachmentMode()))));
    ui("prepare-dependencies").disabled = busy || !draft?.dependencies;
    ui("export").disabled = busy || !id;
    ui("debug").disabled = busy || invalidParameters || !draft || !dependenciesReady || !(hasTestInput() || (!builtin && checked("input").join() === "text") ||
      ui("sample-vision").files.length || (ui("source-type").value === "file" && ui("source").value.trim()));
    const files = attachmentMode();
    ui("debug-file").hidden = !files;
    ui("debug-file").disabled = busy || invalidParameters || !dependenciesReady;
    ui("debug").hidden = Boolean(files && scriptedInput().requires.includes(files));
    ui("file-note").hidden = !files;
    if (files) ui("file-note").textContent = say(files === "document" ? "workflowDocumentNotice" : "workflowFileNotice") +
      (sendsDocuments() ? " " + say("workflowDocumentSend")
        : draft.nodes.some((node) => node.type === "llm") ? " " + say("workflowFileModel") : "");
    ui("attach-trial").disabled = busy || !trial;
    ui("attach-trial").setAttribute("aria-pressed", String(attachTrial));
    ui("source-label").hidden = ui("source-type").value !== "file";
    const input = checked("input");
    ui("sample").parentElement?.toggleAttribute("hidden", Boolean(files && !input.includes("text")));
    ui("sample-audio-label").hidden = !input.includes("audio");
    ui("sample-vision-label").hidden = !input.some((value) => value === "image" || value === "video");
  }
  async function perform(task) {
    if (busy) return;
    busy = true;
    update();
    if (graphView && selectedNode) updateGraph();
    try { return await task(); } catch (error) { status(String(error), true); }
    finally {
      busy = false;
      update();
      if (graphView && selectedNode) updateGraph();
    }
  }
  function beforeLeave(navigate) {
    if (busy || pendingNavigation) return;
    if (!session || !hasUnsavedChanges) { void navigate(); return; }
    pendingNavigation = navigate;
    ui("leave-dialog").showModal();
  }
  function leaveEditor() {
    const navigate = pendingNavigation;
    pendingNavigation = null;
    ui("leave-dialog").close();
    return navigate;
  }
  function closeSession() {
    closeMicTest();
    stopShortcutRecording();
    if (session) void call("session_close", session).catch(() => {});
    activeAgent = null;
    if (ui("rename-dialog").open) ui("rename-dialog").close();
    draftRevision = localRename = trialName = null;
    reportView = null;
    session = null;
    graphView?.destroy();
    graphView = null;
    selectedNode = null;
    recordedNode = null;
  }
  function displayName(name, builtIn) {
    return builtIn && name === "Polish text" ? say("workflowPolishText") : name;
  }
  function validateName() {
    const input = ui("rename-input");
    const name = input.value.trim();
    const valid = Boolean(name) && !/[\r\n\0]/.test(name) && new TextEncoder().encode(name).length <= 240;
    input.setAttribute("aria-invalid", String(!valid));
    ui("rename-error").hidden = valid;
    ui("rename-apply").disabled = !valid || name === draft?.name;
    return valid ? name : null;
  }
  ui("rename").addEventListener("click", () => {
    if (!session || !draft || builtin || busy || reportView) return;
    ui("rename-input").value = draft.name;
    validateName();
    ui("rename-dialog").showModal();
    ui("rename-input").select();
  });
  ui("rename-input").addEventListener("input", validateName);
  ui("rename-cancel").addEventListener("click", () => ui("rename-dialog").close());
  ui("rename-form").addEventListener("submit", (event) => {
    event.preventDefault();
    if (!ui("rename-dialog").open || !session || !draft || builtin || busy || reportView) return;
    const name = validateName();
    if (!name || name === draft.name) return;
    // Keep the accepted baseline across consecutive local edits, even if a test runs in between.
    localRename ??= { previous_name: draft.name, revision: draftRevision };
    if (name === localRename.previous_name) localRename = null;
    draft = { ...draft, name };
    ui("name").textContent = name;
    ui("rename-dialog").close();
    if (trial) renderReport(ui("debug-result"), trial, true);
    status(trial && trialName && trialName !== name ? "workflowTrialBeforeRename" : "");
    update();
    graphView?.refit();
  });
  async function loadList() {
    const items = await call("list");
    ui("empty").hidden = items.length > 0;
    libraryButtons = [];
    ui("list").replaceChildren(...items.map((item) => {
      const row = elem("li");
      const open = button(displayName(item.name, item.builtin), () => {
        if (session && id === item.id) {
          closeMicTest();
          ui("entries-panel").hidden = true;
          drawInputBindings();
          ui("editor").hidden = false;
        } else beforeLeave(() => perform(async () => openDraft(await call("read", item.id))));
      });
      open.className = "workflow-open";
      libraryButtons.push({ id: item.id, open });
      if (item.builtin) {
        const label = elem("span", say("workflowBuiltIn"));
        label.className = "muted";
        open.append(" · ", label);
      }
      row.append(open);
      if (item.shortcut) row.append(elem("kbd", item.shortcut));
      return row;
    }));
  }
  function selectedProfile() {
    const id = ui("profile").value;
    if (id) return profiles.profiles.find((item) => item.id === id) ?? { capabilities: [] };
    return {
      provider: profiles.default_provider, model: profiles.default_model,
      image_model: profiles.default_image_model, capabilities: profiles.default,
    };
  }
  function showProfileModels() {
    selectedProfileId = ui("profile").value;
    const profile = selectedProfile();
    const summary = ui("profile-models");
    summary.hidden = !profile.image_model;
    summary.textContent = profile.image_model
      ? modeName("text") + " · " + profile.model + " / " + say("workflowImageModel") + " · " + profile.image_model
      : "";
  }
  function renderProfiles(choice) {
    const options = profiles.profiles.map((item) => new Option(
      (item.pinned ? say("workflowPinnedModel") : item.name) + " · " + item.model, item.id));
    if (choice && !profiles.profiles.some((item) => item.id === choice)) {
      options.push(new Option(say("workflowModelRequired"), choice));
    }
    ui("profile").replaceChildren(new Option(say("providerDefault"), ""),
      ...options);
    ui("profile").value = choice;
    showProfileModels();
  }
  async function loadProfiles(selected, pinDefault = false) {
    profiles = await call("profiles", { selected: selected || null, pin_default: pinDefault });
    const automaticImage = profiles.default.includes("image") || Boolean(profiles.pinned &&
      profiles.profiles.find(item => item.id === profiles.pinned)?.image_model);
    ui("profile-image-label").hidden = automaticImage;
    if (automaticImage) ui("profile-image").checked = false;
    renderProfiles(selected || profiles.pinned || "");
    providerChanged = false;
  }
  function scriptedInput() {
    return draft?.nodes.find((node) => node.type === "input" && node.sources && node.script);
  }
  function interactiveInput() {
    return draft?.nodes.find((node) => node.type === "input" && node.mode === "interactive");
  }
  function managedInput() {
    return scriptedInput() || interactiveInput();
  }
  function entryName(entry) {
    return entry.revision === "builtin" ? say(entryLabels[entry.kind]) : entry.name;
  }
  async function loadEntries() {
    entries = await call("input_entries") ?? [];
  }
  function fillInput() {
    const input = draft?.nodes.find((node) => node.type === "input");
    for (const kind of Object.keys(modes)) ui("input-" + kind).checked = (input?.modalities ?? ["text"]).includes(kind);
    ui("source-type").value = input?.source ?? "focused_text";
  }
  function applyInput() {
    const input = draft?.nodes.find((node) => node.type === "input");
    if (builtin || !input || managedInput()) return;
    input.modalities = checked("input");
    if (manualSource) input.source = ui("source-type").value;
  }
  function usesMicrophone() {
    return Object.values(scriptedInput()?.sources ?? {}).includes("microphone");
  }
  function defaultLaunch() {
    return interactiveInput() || usesMicrophone() ? "open_form" : "match_input";
  }
  async function openDraft(saved = null, imported = null) {
    closeSession();
    session = crypto.randomUUID();
    id = saved?.id ?? null;
    builtin = Boolean(saved?.builtin);
    for (const name of ["composer", "attach-trial", "include-history-row"]) ui(name).hidden = builtin;
    ui("read-only").hidden = !builtin;
    draft = saved?.workflow ?? imported;
    nodeEfforts = new Map(Object.entries(saved?.node_efforts ?? {}));
    launchEdited = Boolean(saved);
    ui("launch-condition").value = saved?.launch_condition ?? defaultLaunch();
    ui("max-tokens").value = String(saved?.max_output_tokens ?? 32768);
    savedLaunchCondition = saved ? ui("launch-condition").value : null;
    parameterInputs = [];
    bindingControls = [];
    attachedInputFile = null;
    bindings = new Map(Object.entries(saved?.input_bindings ?? {}).map(([alias, entry]) => [alias, entry.id]));
    savedRevision = saved?.revision ?? null;
    latestInput = null;
    ui("input-probe-result").replaceChildren();
    ui("entries-panel").hidden = true;
    dependencyError = ""; dependencyReport = null;
    dependenciesReady = !draft?.dependencies;
    agentChanges.clear();
    manualSource = Boolean(draft);
    turns = []; history = []; trial = null; attachTrial = false;
    for (const name of ["dialogue", "debug-result", "history-detail", "history"]) ui(name).replaceChildren();
    for (const name of ["request", "sample", "sample-audio", "sample-vision", "profile-name"]) ui(name).value = "";
    ui("debug-result").hidden = true;
    ui("include-history").checked = false;
    ui("real-actions").checked = false;
    ui("shortcut").value = saved?.shortcut ?? "";
    ui("source").value = saved?.source ?? "";
    ui("welcome").hidden = true;
    ui("editor").hidden = false;
    ui("workspace").scrollTop = 0;
    ui("tools-body").scrollTop = 0;
    fillInput();
    fillTestCase(id ? await call("test_case_get", caseAddress()) : null);
    await loadProfiles(saved?.profile, !saved);
    if (scriptedInput()) {
      await loadEntries();
      await loadInputDiagnostic();
    }
    draw();
    savedSnapshot = snapshot();
    await refreshDependencies();
    if (id) await loadHistory();
    const shortcutUnavailable = Boolean(saved?.shortcut && !saved.registered);
    status(shortcutUnavailable ? "workflowShortcutUnavailable"
      : saved?.input_migration ? "workflowInputMigration" : "", shortcutUnavailable);
    ui(builtin ? "tools-toggle" : "request").focus({ preventScroll: true });
  }

  function nodeSignatures(flow) {
    if (!flow) return new Map();
    const connections = new Map(flow.nodes.map((node) => [node.id, []]));
    for (const edge of flow.routes) {
      const signature = JSON.stringify(["route", edge.from, edge.to, edge.exit ?? null]);
      connections.get(edge.from).push(signature);
      connections.get(edge.to).push(signature);
    }
    for (const edge of flow.wires) {
      const signature = JSON.stringify(["wire", edge.from, edge.to, edge.field]);
      connections.get(edge.from).push(signature);
      connections.get(edge.to).push(signature);
    }
    const sortedKeys = (_, value) => value && typeof value === "object" && !Array.isArray(value)
      ? Object.fromEntries(Object.keys(value).sort().map((key) => [key, value[key]]))
      : value;
    return new Map(flow.nodes.map((node) => [
      node.id, JSON.stringify([node, flow.scripts?.[node.script] ?? null, connections.get(node.id).sort()], sortedKeys),
    ]));
  }
  function changesBetween(before, after) {
    const previous = nodeSignatures(before);
    const changes = new Map();
    for (const [id, signature] of nodeSignatures(after)) {
      if (!previous.has(id)) changes.set(id, "added");
      else if (previous.get(id) !== signature) changes.set(id, "updated");
    }
    return changes;
  }
  function changeLabel(node) {
    const change = agentChanges.get(node.id);
    if (!change) return "";
    return say(change === "added" ? "workflowAddedByAgent" : "workflowUpdatedByAgent");
  }
  const localized = (label) => typeof label === "string" ? label : label[document.documentElement.lang] ?? label.en;
  function fieldDetails(field) {
    const keys = { typing: "workflowMethodType", paste: "workflowMethodPaste", file: "workflowInputChooseFile",
      microphone: "workflowMicrophone", screenshot: "workflowScreenshotTake" };
    return [modeName(field.modality), say(field.required ? "workflowFormRequired" : "workflowFormOptional"),
      ...field.methods.map(method => say(keys[method]))].join(" · ");
  }

  function nodeModel(profile, node) {
    return node.modalities.includes("image") ? profile.image_model ?? profile.model : profile.model;
  }
  function setNodeEffort(node, value) {
    const control = effortControls.get(node.id);
    if (busy || reportView || !draft?.nodes.includes(node) || !control?.options.some(o => o.value === value)) return;
    if (value !== "default") nodeEfforts.set(node.id, value);
    else nodeEfforts.delete(node.id);
    control.input.value = value;
    draftRevision = null;
    trialName = null;
    if (trial) renderReport(ui("debug-result"), trial, true);
    update();
    if (graphView) updateGraph();
  }
  function drawNodeEfforts() {
    const profile = selectedProfile();
    const nodes = draft?.nodes.filter(node => node.type === "llm") ?? [];
    effortControls.clear();
    ui("node-reasoning").hidden = !nodes.length || Boolean(reportView);
    ui("effort-list").replaceChildren(...nodes.map(node => {
      const model = nodeModel(profile, node);
      const options = reasoningOptions(profile.provider, model, "inheritProfileReasoning");
      const value = nodeEfforts.get(node.id) || "default";
      const row = elem("label");
      row.className = "workflow-field";
      const input = elem("select");
      const choices = options.map(o => new Option(say(o.key), o.value));
      if (!options.some(o => o.value === value)) {
        choices.push(Object.assign(new Option(value, value), { disabled: true }));
      }
      input.replaceChildren(...choices);
      input.value = value;
      input.addEventListener("change", () => setNodeEffort(node, input.value));
      effortControls.set(node.id, { input, options });
      row.append(elem("span", node.name), input);
      return row;
    }));
  }

  function nodeInspector(workflow, node) {
    const modeNames = (list) => list.map(modeName).join(", ");
    const description = node.description ? localized(node.description) : say("workflowNode_" + node.type);
    const facts = [];
    let source, warning, reasoning;
    if (node.type === "input" && node.mode === "interactive") {
      facts.push([say("workflowInputSource"), say("workflowLauncherInteractive")]);
      for (const field of node.fields) {
        facts.push([localized(field.label), fieldDetails(field)]);
      }
      if (node.script) source = { label: say("workflowNodeCode"), path: node.script, text: workflow.scripts?.[node.script] };
    } else if (node.type === "input" && node.script) {
      facts.push([say("workflowNodeModalities"), modeNames(node.modalities)]);
      if (node.requires.length) facts.push([say("workflowInputNeeds"), modeNames(node.requires)]);
      for (const [alias, kind] of Object.entries(node.sources)) {
        const entry = reportView ? null : entries.find((entry) => entry.id === bindings.get(alias));
        facts.push([alias, entry ? entryName(entry) : say(entryLabels[kind])]);
      }
      if (!reportView && latestInput?.result) {
        facts.push([say("workflowInputDiagnostics"), acquisitionStatus(latestInput.result)]);
      }
      source = { label: say("workflowNodeCode"), path: node.script, text: workflow.scripts?.[node.script] };
    } else if (node.type === "input") {
      facts.push([say("workflowInputSource"), say({
        focused_text: "workflowFocusedText", clipboard: "workflowClipboard", file: "workflowFile",
      }[node.source])], [say("workflowNodeModalities"), modeNames(node.modalities)]);
    }
    if (node.type === "llm") {
      facts.push([say("workflowNodeModalities"), modeNames(node.modalities)]);
      if (node.modalities.includes("document")) {
        facts.push([modeName("document"), say("workflowDocumentBatch")]);
      }
      if (!reportView) {
        const profile = selectedProfile();
        const caps = profile.capabilities;
        const model = nodeModel(profile, node);
        const control = effortControls.get(node.id);
        if (control) reasoning = {
          options: control.options, value: nodeEfforts.get(node.id) || "default", disabled: busy,
          change: value => setNodeEffort(node, value),
        };
        if (model) facts.push([say("model"), model]);
        if (caps.length) facts.push([say("workflowModelCapabilities"), modeNames(caps)]);
        if (node.modalities.some(kind => !caps.includes(kind === "document" ? "text" : kind))) warning = say("workflowModelModality");
      }
      source = { label: say("workflowNodePrompt"), text: node.instructions };
    }
    if (node.type === "program") {
      source = { label: say("workflowNodeCode"), path: node.script, text: workflow.scripts?.[node.script] };
    }
    if (node.type === "branch") {
      facts.push(...node.cases.map(({ exit, when }) => [exit, JSON.stringify(when)]),
        [say("providerDefault"), node.default]);
    }
    if (node.type === "output") {
      facts.push([say("workflowOutput"), say({ show: "workflowShow", copy: "workflowCopy",
        write_back: "workflowWriteBack", review: "workflowReview" }[node.action])]);
    }
    return { name: node.name, kind: labels[node.type], description, source, facts, warning, reasoning,
      change: reportView ? "" : changeLabel(node), record: recordedNode?.record };
  }
  function selectNode(node) {
    selectedNode = node;
    if (!reportView && node?.type === "input" && node.script) ui("scripted-input").open = true;
    recordedNode = reportView && node ? { view: reportView, node } : null;
    if (recordedNode) void loadRecordedNode(recordedNode);
    if (graphView) updateGraph();
  }
  function drawParameters() {
    const entries = Object.entries(draft?.parameters ?? {});
    ui("parameters").hidden = !draft;
    ui("parameters-empty").hidden = entries.length > 0;
    parameterInputs = [];
    const ordered = entries.filter(([, parameter]) => !parameter.multiline?.when)
      .flatMap((entry) => [entry, ...entries.filter(([, parameter]) => parameter.multiline?.when?.parameter === entry[0])]);
    const rows = ordered.map(([key, parameter]) => {
      const { type, label, description, choices, multiline } = parameter;
      const value = parameter.value ?? parameter.default;
      const row = elem("label");
      row.className = type === "boolean" ? "workflow-parameter-toggle" : "workflow-field";
      row.hidden = !parameterEnabled(multiline);
      const caption = elem("span", localized(label));
      const input = elem(multiline ? "textarea" : type === "choice" ? "select" : "input");
      input.id = "workflow-param-" + key;
      const describedBy = [];
      let error;
      if (type === "choice") {
        input.replaceChildren(...choices.map((choice) => new Option(localized(choice.label), choice.value)));
      } else if (multiline) {
        input.rows = 3;
        error = elem("span");
        error.className = "muted";
        error.id = input.id + "-error";
        error.hidden = true;
        describedBy.push(error.id);
      } else {
        input.type = { boolean: "checkbox", number: "number", text: "text" }[type];
        if (type === "number") {
          input.required = true;
          input.step = "any";
        }
        if (type === "text") input.maxLength = 4096;
      }
      if (type === "boolean") input.checked = value;
      else input.value = String(value);
      if (description) {
        const detail = elem("span", localized(description));
        detail.className = "muted";
        detail.id = input.id + "-description";
        describedBy.unshift(detail.id);
        caption.append(detail);
      }
      if (describedBy.length) input.setAttribute("aria-describedby", describedBy.join(" "));
      const change = () => {
        if (multiline) {
          const value = input.value.trim();
          if (multilineValid(value, multiline)) parameter.value = value;
        } else if (input.validity?.valid !== false) {
          parameter.value = type === "boolean" ? input.checked : type === "number" ? Number(input.value) : input.value;
        }
        update();
      };
      input.addEventListener("input", change);
      input.addEventListener("change", change);
      row.append(caption, input);
      if (error) row.append(error);
      parameterInputs.push({ input, row, multiline, error });
      return row;
    });
    ui("parameter-fields").replaceChildren(...rows);
  }

  function drawInputBindings() {
    const node = scriptedInput();
    const form = interactiveInput();
    ui("input-options").hidden = builtin || !draft || Boolean(node || form);
    ui("scripted-input").hidden = !node;
    ui("interactive-input").hidden = !form;
    if (form) ui("interactive-fields").replaceChildren(...form.fields.map((field) => elem("li",
      [localized(field.label), fieldDetails(field)].join(" · "))));
    bindingControls = [];
    if (ui("entries-panel").hidden) {
      closeMicTest();
      if (usesMicrophone()) {
        const container = ui("input-microphone");
        container.hidden = false;
        container.append(elem("p", say("recordingProbeHint")));
        micTest = window.createRecorder(container, command => call("recording", command), {
          onRecorded: ({ audio }) => void probeInput(audio),
        });
      }
    }
    if (!node) return;
    const sources = Object.entries(node.sources);
    bindings = new Map([...bindings].filter(([alias, id]) =>
      entries.some((entry) => entry.id === id && entry.kind === node.sources[alias])));
    ui("entry-bindings").replaceChildren(...sources.map(([alias, kind]) => {
      const available = entries.filter((entry) => entry.kind === kind);
      if (!bindings.has(alias)) {
        const builtinEntry = available.find((entry) => entry.revision === "builtin");
        if (builtinEntry) bindings.set(alias, builtinEntry.id);
      }
      const row = elem("label");
      row.className = "workflow-field";
      const select = elem("select");
      select.replaceChildren(new Option(say("workflowInputUnbound"), ""),
        ...available.map((entry) => new Option(entryName(entry), entry.id)));
      select.value = bindings.get(alias) ?? "";
      select.addEventListener("change", () => {
        if (select.value) bindings.set(alias, select.value);
        else bindings.delete(alias);
        ui("input-probe-result").replaceChildren();
        if (graphView) updateGraph();
        update();
      });
      bindingControls.push(select);
      row.append(elem("span", alias + " · " + say(entryLabels[kind])), select);
      return row;
    }));
    ui("input-required").textContent = node.requires.length
      ? say("workflowInputNeeds") + " · " + node.requires.map(modeName).join(", ") : "";
    if (sendsDocuments()) ui("entry-bindings").append(elem("p", say("workflowDocumentSend")));
    ui("input-script").textContent = draft.scripts?.[node.script] ?? "";
    showLatestInput();
  }

  function acquisitionStatus(result) {
    if (result.status === "ready") return say("workflowInputReady");
    if (result.status === "no_match") return say("workflowInputNoMatch");
    return say("workflowInputFault_" + result.code, say("workflowOperationFailed"));
  }
  function renderAcquisition(target, result, preview = null, modality = null) {
    target.replaceChildren(elem("p", acquisitionStatus(result)));
    if (result.status === "no_match") {
      const missing = new Set(result.missingModalities);
      const groups = new Map([...missing].map((kind) => [kind, []]));
      for (const check of result.failedChecks) {
        const key = check.modality ?? null;
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(check);
      }
      for (const [kind, checks] of groups) {
        const list = elem("ul");
        for (const { source, condition, reason } of checks) {
          list.append(elem("li", [source, condition, reason].filter(Boolean).join(" · ")));
        }
        if (kind) target.append(elem("h4", missing.has(kind)
          ? say("workflowInputRequired") + " " + modeName(kind) : modeName(kind)));
        target.append(list);
      }
    }
    if (preview?.text != null) target.append(elem("pre", preview.text));
    if (preview?.file) target.append(elem("p", preview.file.name + " · " + preview.file.size + " B"));
    if (preview?.document) {
      target.append(elem("p", documentSummary(preview.document)));
      if (preview.excerpt) target.append(elem("p", say("documentPreview")), elem("pre", preview.excerpt));
    }
    if (preview?.audio) target.append(elem("p", modeName("audio")));
    if (preview?.vision) target.append(elem("p", modality ? modeName(modality) : say("workflowImage") + " / " + say("workflowVideo")));
    if (preview?.image && window.createImageBitmap) {
      const canvas = elem("canvas");
      target.append(canvas);
      const bytes = Uint8Array.from(atob(preview.image), (char) => char.charCodeAt(0));
      void window.createImageBitmap(new Blob([bytes])).then((image) => {
        const ratio = Math.min(1, 320 / Math.max(image.width, image.height));
        canvas.width = Math.max(1, Math.round(image.width * ratio));
        canvas.height = Math.max(1, Math.round(image.height * ratio));
        canvas.getContext("2d").drawImage(image, 0, 0, canvas.width, canvas.height);
        image.close();
      }).catch(() => canvas.remove());
    }
  }
  function showLatestInput() {
    const region = ui("input-last-result");
    if (!latestInput) {
      region.textContent = id ? say("workflowInputNoDiagnostic") : "";
      return;
    }
    renderAcquisition(region, latestInput.result);
    if (savedRevision && latestInput.revision !== savedRevision) {
      region.append(elem("p", say("workflowInputPreviousRevision")));
    }
  }
  async function loadInputDiagnostic() {
    if (!id || !scriptedInput()) return;
    const requestSession = session;
    const result = await call("input_diagnostic", id);
    if (session !== requestSession || (latestInput && result?.request_id < latestInput.request_id)) return;
    latestInput = result;
    showLatestInput();
    if (graphView) updateGraph();
  }
  function updateEntryControls() {
    const selected = entries.find((entry) => entry.id === ui("entry-id").value);
    const fixed = selected?.revision === "builtin";
    const kind = ui("entry-kind").value;
    for (const category of entryCategories) ui("entry-category-" + category).disabled = busy;
    ui("entry-id").disabled = busy;
    ui("entry-kind").disabled = busy || !kind;
    for (const field of ["entry-name", "entry-selection", "entry-file"]) ui(field).disabled = busy || fixed;
    ui("entry-save").disabled = busy || !kind || fixed || !ui("entry-name").value.trim()
      || (kind === "file" && !entryPath);
    ui("entry-probe").disabled = busy || !selected ||
      (entryCategory === "document" && selected.path !== entryPath);
    ui("screenshot").disabled = busy;
  }
  function closeMicTest() {
    micTest?.dispose();
    micTest = null;
    for (const id of ["microphone", "input-microphone"]) {
      ui(id).replaceChildren();
      ui(id).hidden = true;
    }
  }
  function showMicTest() {
    closeMicTest();
    const microphone = ui("entry-kind").value === "microphone";
    ui("entry-probe").hidden = microphone;
    if (!microphone) return;
    const container = ui("microphone");
    container.hidden = false;
    container.append(elem("p", say("recordingTestHint")));
    micTest = window.createRecorder(container, command => call("recording", command));
  }
  window.addEventListener("synumi-workflows-hidden", closeMicTest);
  ui("scripted-input").addEventListener("toggle", () => {
    if (!ui("scripted-input").open && ui("entries-panel").hidden) micTest?.reset();
  });
  function populateEntryForm() {
    showMicTest();
    const entry = entries.find((item) => item.id === ui("entry-id").value);
    const kind = ui("entry-kind").value;
    const editable = kind === "file" || Boolean(entry && entry.revision !== "builtin");
    entryPath = entry?.path ?? null;
    ui("entry-name").value = entry ? entryName(entry) : "";
    ui("entry-selection").checked = Boolean(entry?.selected_only);
    ui("entry-name-row").hidden = !editable;
    ui("entry-scope-row").hidden = !editable || kind !== "focused_text";
    ui("entry-file-row").hidden = kind !== "file";
    ui("entry-save").hidden = !editable;
    ui("entry-path").textContent = entryPath ?? "";
    ui("entry-result").replaceChildren();
    update();
  }
  function drawEntryList(selected) {
    const kind = ui("entry-kind").value;
    const available = entries.filter((entry) => entry.kind === kind);
    const options = available.map((entry) => new Option(entryName(entry), entry.id));
    if (kind === "file") options.push(new Option(say("workflowInputNewEntry"), ""));
    ui("entry-id").replaceChildren(...options);
    ui("entry-id").value = options.some((option) => option.value === selected) ? selected : options[0]?.value ?? "";
    ui("entry-id-row").hidden = kind !== "file" && options.length < 2;
    populateEntryForm();
  }
  function drawEntryCategory() {
    ui("screenshot").hidden = entryCategory !== "image";
    ui("document-hint").hidden = entryCategory !== "document";
    for (const category of entryCategories) {
      ui("entry-category-" + category).setAttribute("aria-pressed", String(category === entryCategory));
    }
    const methods = entryMethods.filter(({ modalities }) => modalities.includes(entryCategory));
    const previous = ui("entry-kind").value;
    ui("entry-kind").replaceChildren(...methods.map(({ kind }) => new Option(say(entryLabels[kind], kind), kind)));
    ui("entry-kind").value = methods.some(({ kind }) => kind === previous) ? previous : methods[0]?.kind ?? "";
    drawEntryList();
  }
  function draw() {
    ui("name").textContent = draft ? displayName(draft.name, builtin) : say("workflowNew");
    ui("rename").hidden = !draft || builtin || Boolean(reportView);
    ui("no-draft").hidden = Boolean(draft);
    for (const name of ["graph-tools", "publish", "direct-shortcut"]) ui(name).hidden = !draft;
    graph.hidden = !visibleWorkflow();
    ui("report-view").hidden = !reportView;
    for (const name of ["history-options", "export"]) ui(name).hidden = !id;
    drawParameters();
    drawNodeEfforts();
    drawInputBindings();
    const input = draft?.nodes.find((node) => node.type === "input");
    const fields = interactiveInput()?.fields ?? (input?.modalities ?? []).map((modality) => ({
      modality, required: input.requires?.includes(modality) ?? input.modalities.length === 1,
    }));
    ui("launch-inputs").replaceChildren(...fields.map((field) => elem("li",
      say(field.required ? "workflowLaunchInputRequired" : "workflowLaunchInputOptional")
        .replace("{input}", field.label ? localized(field.label) : modeName(field.modality)))));
    drawDependencies();
    if (visibleWorkflow()) void renderGraph();
  }

  function drawDependencies() {
    const dependencies = draft?.dependencies;
    ui("dependencies").hidden = !dependencies;
    if (!dependencies) return;
    ui("dependency-list").replaceChildren(...Object.entries(dependencies.manifest.dependencies)
      .map(([name, version]) => elem("li", `${name}@${version}`)));
    const state = dependenciesReady ? "workflowDependenciesReady" : "workflowDependenciesNotPrepared";
    const report = dependencyReport;
    ui("dependency-state").textContent = report
      ? `${say(state)} · ${say("workflowDependencyCache")} ${report.reused}/${report.packages} · ↓ ${(report.downloaded_bytes / 1024).toFixed(1)} KiB`
      : say(state);
  }

  async function refreshDependencies() {
    dependenciesReady = !draft?.dependencies || await call("dependencies_status", draft);
    drawDependencies();
  }

  function visibleWorkflow() { return reportView ? reportView.workflow : draft; }
  function updateGraph() {
    const workflow = visibleWorkflow();
    if (!workflow) return;
    const node = workflow.nodes.find(({ id }) => id === selectedNode);
    if (!node) {
      selectedNode = null;
      recordedNode = null;
    }
    graphView.update(workflow, { selected: selectedNode, labels, changes: reportView ? new Map() : agentChanges,
      changeLabel: reportView ? () => "" : changeLabel, run: reportView?.record?.report?.nodes,
      inspector: node ? nodeInspector(workflow, node) : null, text: say });
  }

  async function renderGraph() {
    if (graphView) {
      updateGraph();
      return;
    }
    const owner = session;
    try {
      graphModule ??= import("./workflow-graph.js").catch((error) => {
        graphModule = null;
        throw error;
      });
      const { mountWorkflowGraph } = await graphModule;
      if (owner !== session || !visibleWorkflow()) return;
      if (!graphView) {
        graph.replaceChildren();
        graphView = mountWorkflowGraph(graph, {
          onPick(node) { selectNode(node === selectedNode ? null : node); },
          onDismiss() { if (selectedNode) selectNode(null); },
          showLineKeys({ executionOnly, dataOnly }) {
            ui("execution-only").hidden = !executionOnly;
            ui("data-only").hidden = !dataOnly;
          },
        });
      }
      updateGraph();
    } catch (error) {
      if (owner === session) {
        graph.textContent = say("workflowGraphUnavailable");
        console.error(error);
      }
    }
  }

  function message(role, title) {
    if (!title) return;
    const node = elem("li", title);
    node.dataset.role = role;
    const dialogue = ui("dialogue");
    const wasEmpty = !dialogue.firstElementChild;
    dialogue.append(node);
    dialogue.scrollTop = dialogue.scrollHeight;
    if (wasEmpty) graphView?.refit();
    return node;
  }
  function encode(file, limit) {
    if (!file) return Promise.resolve(null);
    if (file.size > limit) return Promise.reject("workflowFileTooLarge");
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onerror = () => reject("workflowReadFailed");
      reader.onload = () => resolve(String(reader.result).split(",", 2)[1]);
      reader.readAsDataURL(file);
    });
  }
  function download(name, encoded, type = "application/octet-stream") {
    const bytes = Uint8Array.from(atob(encoded), (entry) => entry.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes], { type }));
    const link = elem("a");
    link.href = url; link.download = name; link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  async function sample() {
    const [audio, vision] = await Promise.all([
      encode(ui("sample-audio-label").hidden ? null : ui("sample-audio").files[0], 16 * 1024 * 1024),
      encode(ui("sample-vision-label").hidden ? null : ui("sample-vision").files[0], 16 * 1024 * 1024),
    ]);
    const result = { text: checked("input").includes("text") ? ui("sample").value || null : null, audio, vision };
    return Object.values(result).some(Boolean) ? result : null;
  }

  const ruleKinds = {
    text_contains: "workflowTestContains", json_exists: "workflowTestJsonExists",
    json_equals: "workflowTestJsonEquals", json_length: "workflowTestJsonLength",
    branch_exit: "workflowTestBranch",
  };
  function caseAddress() { return { session, workflow: id }; }
  function hasTestInput() {
    return Boolean(ui("sample").value || ui("sample-audio").files.length || ui("sample-vision").files.length ||
      testCase?.has_audio && !ui("test-remove-audio").checked || testCase?.has_vision && !ui("test-remove-vision").checked);
  }
  function dirtyCase() {
    caseDirty = true;
    ui("test-case-state").textContent = say("workflowTestUnsaved");
    update();
  }
  function drawRules() {
    ruleInputs = [];
    ui("test-text-label").hidden = ui("test-mode").value !== "text";
    ui("test-rules-panel").hidden = ui("test-mode").value !== "rules";
    ui("test-rules").replaceChildren(...rules.map((rule, index) => {
      const row = elem("div");
      row.className = "workflow-actions";
      const kind = elem("select");
      kind.setAttribute("aria-label", say("workflowTestRule"));
      kind.replaceChildren(...Object.entries(ruleKinds).map(([value, key]) => new Option(say(key), value)));
      kind.value = rule.kind;
      kind.addEventListener("change", () => { rules[index] = { kind: kind.value }; drawRules(); dirtyCase(); });
      row.append(kind);
      ruleInputs.push(kind);
      const field = (key, label) => {
        const input = elem("input");
        input.type = "text";
        input.value = rule[key] ?? "";
        input.placeholder = say(label);
        input.setAttribute("aria-label", say(label));
        input.addEventListener("input", () => { rule[key] = input.value; dirtyCase(); });
        row.append(input);
        ruleInputs.push(input);
      };
      if (rule.kind === "text_contains") field("text", "workflowTestRuleValue");
      if (rule.kind.startsWith("json_")) field("path", "workflowTestPointer");
      if (rule.kind === "json_equals") field("value", "workflowTestJsonValue");
      if (rule.kind === "json_length") field("count", "workflowTestCount");
      if (rule.kind === "branch_exit") { field("node", "workflowTestNode"); field("exit", "workflowTestExit"); }
      const remove = button(say("workflowTestRemoveRule"), () => { rules.splice(index, 1); drawRules(); dirtyCase(); });
      row.append(remove);
      ruleInputs.push(remove);
      return row;
    }));
  }
  function fillTestCase(value) {
    testCase = value ?? null;
    caseDirty = false;
    const expected = testCase?.expectation;
    rules = (expected?.rules ?? []).map((rule) => ({
      ...rule, ...(rule.kind === "json_equals" && { value: JSON.stringify(rule.value) }),
    }));
    ui("sample").value = testCase?.text ?? "";
    ui("sample-audio").value = "";
    ui("sample-vision").value = "";
    for (const type of ["audio", "vision"]) {
      ui("test-remove-" + type + "-label").hidden = !testCase?.["has_" + type];
      ui("test-remove-" + type).checked = false;
    }
    ui("test-mode").value = expected?.kind ?? "empty";
    ui("test-text").value = expected?.text ?? "";
    const source = testCase?.expectation_source;
    ui("test-case-state").textContent = source ? say("workflowTestSource_" + source)
      : (testCase ? say("workflowTestExpectationEmpty") : "");
    drawRules();
    update();
  }
  function readExpectation() {
    const mode = ui("test-mode").value;
    if (mode === "empty") return null;
    if (mode === "text") return { kind: mode, text: ui("test-text").value };
    try {
      return { kind: mode, rules: rules.map((rule) => {
        switch (rule.kind) {
          case "json_exists": return { ...rule, path: rule.path ?? "" };
          case "json_equals": return { ...rule, path: rule.path ?? "", value: JSON.parse(rule.value) };
          case "json_length": {
            if (!/^\d+$/.test(String(rule.count ?? ""))) throw new Error();
            return { ...rule, path: rule.path ?? "", count: Number(rule.count) };
          }
          default: return rule;
        }
      }) };
    } catch { throw "workflowTestExpectationInvalid"; }
  }
  async function saveTestCase() {
    if (!caseDirty) return;
    const expectation = readExpectation();
    const value = await call("test_case_save", {
      address: caseAddress(), revision: testCase?.revision ?? null, sample: await sample() ?? {}, expectation,
      keep_audio: !ui("test-remove-audio").checked, keep_vision: !ui("test-remove-vision").checked,
    });
    fillTestCase(value);
  }
  function reportAddress(record, isTrial) {
    return { id: record.id, session, workflow: isTrial ? null : id };
  }
  function recordValues(step) {
    return {
      ...(step.input && { [say("workflowInput")]: step.input }),
      ...(step.output && { [say("workflowOutput")]: step.output }),
      ...(step.provider && { provider: step.provider, model: step.model }),
      ...(step.actions && { actions: step.actions }),
    };
  }
  async function loadRecordedNode(selection) {
    const { view, node } = selection;
    try {
      const step = await call("report_node", { record: view.address, node });
      if (selection !== recordedNode || !step) return;
      const media = new Set([step.input?.audio?.path, step.input?.vision?.path,
        step.output?.audio?.path, step.output?.vision?.path].filter((path) => path?.startsWith("media-")));
      selection.record = {
        status: say("workflowState_" + step.status, step.status),
        error: step.error && [say(step.error), step.detail].filter(Boolean).join(" · "),
        values: JSON.stringify(recordValues(step), null, 2), media: [...media],
        saveMedia: (name) => void perform(async () => {
          download(name, await call("report_media", { record: view.address, name }));
        }),
      };
      if (graphView) updateGraph();
    } catch (error) {
      if (selection === recordedNode) status(String(error), true);
    }
  }
  async function showReportOnGraph(record, isTrial, node = null) {
    const address = reportAddress(record, isTrial);
    const view = await call("report_view", address);
    if (session !== address.session) return;
    reportView = { ...view, address };
    const revision = String(view.record.revision ?? "").slice(0, 8);
    ui("report-version").textContent = [say(view.workflow ? "workflowReportVersion" : "workflowReportGraphUnavailable"),
      new Date(view.record.started).toLocaleString(), revision].filter(Boolean).join(" · ");
    selectNode(node || view.record.report?.nodes.find((step) => step.status === "failed")?.id || null);
    draw();
    if (view.workflow) graph.scrollIntoView?.({ block: "nearest" });
  }
  function leaveReport() {
    if (!reportView) return;
    reportView = null;
    selectedNode = null;
    recordedNode = null;
    draw();
  }
  function showTrial(record) {
    if (!localRename) draftRevision = record.revision ?? null;
    trialName = draft.name;
    trial = record;
    renderReport(ui("debug-result"), trial, true);
    ui("debug-result").hidden = false;
    ui("debug-options").open = true;
    status(trial.report?.error || (trial.expectation_matched === false ? "workflowAgentExpectationFailed" : "workflowTested"),
      Boolean(trial.report?.error || trial.expectation_matched === false));
  }
  function renderReport(target, record, isTrial) {
    target.replaceChildren();
    if (!record) return;
    if (isTrial && trialName !== draft?.name) {
      target.append(elem("p", say(trialName ? "workflowTrialBeforeRename" : "workflowAgentPreviousTrial")));
    }
    const report = record.report;
    if (!report) { target.append(elem("p", say("workflowState_cancelled"))); return; }
    if (report.error) target.append(elem("p", say(report.error)));
    if (record.input_acquisition) {
      for (const [scenario, key] of [["sample", "workflowInputSampleScenario"], ["empty", "workflowInputEmptyScenario"]]) {
        const result = record.input_acquisition[scenario];
        if (!result) continue;
        const details = elem("div");
        renderAcquisition(details, result);
        target.append(elem("h4", say(key)), details);
      }
    }
    if (record.sample_source) target.append(elem("p", say(record.sample_source === "generated"
      ? "workflowAgentGeneratedSample" : "workflowAgentProvidedSample")));
    if (typeof record.expectation_matched === "boolean") {
      target.append(elem("p", say(record.expectation_matched ? "workflowAgentExpectationMatched" : "workflowAgentExpectationFailed")));
    }
    if (record.test_evaluation) {
      const expected = elem("details");
      expected.append(elem("summary", say("workflowTestExpectation")));
      const evaluation = record.test_evaluation;
      const checks = evaluation.result.checks ?? [];
      const values = evaluation.expectation.kind === "text"
        ? [{ label: say("workflowTestExact"), value: evaluation.expectation.text }]
        : evaluation.expectation.rules.map((rule) => ({ label: say(ruleKinds[rule.kind]), value: rule }));
      values.forEach((value, index) => {
        const check = checks[index];
        expected.append(elem("p", [value.label, check && say(check.passed ? "workflowAgentExpectationMatched" : "workflowAgentExpectationFailed")].filter(Boolean).join(" · ")),
          elem("pre", typeof value.value === "string" ? value.value : JSON.stringify(value.value, null, 2)));
      });
      target.append(expected);
    }
    if (report.delivery) target.append(elem("p", say("workflowState_" + report.delivery)));
    if (record.result) target.append(elem("pre", record.result));
    const list = elem("ol");
    list.className = "workflow-steps";
    for (const step of report.nodes) {
      const row = elem("li"), detail = elem("details");
      detail.open = step.status === "failed";
      const summary = [step.name, say("workflowState_" + step.status, step.status), step.exit, step.elapsed_ms + " ms"];
      if (step.model_request?.reasoning_fallback) summary.push(say("workflowNodeReasoningFallback"));
      detail.append(elem("summary", summary.filter(Boolean).join(" · ")));
      const values = recordValues(step);
      if (step.error) detail.append(elem("p", say(step.error) + (step.detail ? " · " + say(step.detail) : "")));
      if (Object.keys(values).length) detail.append(elem("pre", JSON.stringify(values, null, 2)));
      detail.append(button(say("workflowReportInGraph"), () => void perform(() => showReportOnGraph(record, isTrial, step.id))));
      row.append(detail); list.append(row);
    }
    target.append(list);
    target.append(button(say("workflowReportInGraph"), () => void perform(() => showReportOnGraph(record, isTrial))));
    if (report.nodes.some((step) => step.output?.document || step.output?.file)) {
      target.append(elem("p", say("workflowFileReselect")));
      if (attachmentMode()) {
        target.append(button(say("workflowFileTest"), () => void perform(() => testDraft(true))));
      }
    } else if (record.trace_available) {
      target.append(button(say("workflowTestReplay"), () => void perform(async () => {
        if (!draft) return;
        if (!outputLimitValid()) throw "workflowOutputTokensError";
        const source = reportAddress(record, isTrial);
        leaveReport();
        showTrial(await call("replay", { record: source, workflow: draft, ...executionSettings() }));
      })), button(say("workflowTestAdopt"), () => void perform(async () => {
        await saveTestCase();
        fillTestCase(await call("test_case_adopt", { record: reportAddress(record, isTrial),
          address: caseAddress(), revision: testCase?.revision ?? null }));
      })));
    }
    for (const name of record.artifacts ?? []) target.append(button(name, () => void perform(async () => {
      download(name, await call("artifact", { id: record.id, name, ...(isTrial ? { session } : { workflow: id }) }));
    })));
  }
  function renderHistory() {
    const selected = history.find((record) => record.id === ui("history").value);
    ui("include-history").checked = false;
    ui("include-history").disabled = !selected;
    renderReport(ui("history-detail"), selected, false);
    return selected;
  }
  async function loadHistory() {
    if (!id) return;
    const previous = ui("history").value;
    history = await call("history", id);
    ui("history").replaceChildren(...history.map((item) => new Option(
      new Date(item.started).toLocaleString() + " · " + say("workflowState_" + item.status, item.status), item.id)));
    if (!history.length) ui("history").append(new Option(say("workflowHistoryEmpty"), ""));
    if (history.some((record) => record.id === previous)) ui("history").value = previous;
    renderHistory();
  }

  window.addEventListener("synumi-provider-saved", () => { providerChanged = true; });
  window.addEventListener("synumi-workflows-open", () => void perform(async () => {
    await loadList();
    ready = true;
    if (session && providerChanged) {
      const current = ui("profile").value;
      const fresh = !id && !draft && !turns.length && (!current || current === profiles.pinned);
      await loadProfiles(fresh ? null : current, fresh);
      draw();
    } else if (session) {
      renderProfiles(ui("profile").value);
      drawNodeEfforts();
    }
    if (session && scriptedInput()) drawInputBindings();
    if (!ui("entries-panel").hidden) drawEntryList(ui("entry-id").value);
  }));
  window.__TAURI__.event?.listen("workflow-input-diagnostic", ({ payload }) => {
    if (session && payload === id) void loadInputDiagnostic().catch(() => {});
  });
  window.addEventListener("pagehide", closeSession);
  ui("new").addEventListener("click", () => beforeLeave(() => perform(() => openDraft())));
  ui("entries-open").addEventListener("click", () => void perform(async () => {
    const [, methods] = await Promise.all([loadEntries(), call("input_methods")]);
    entryMethods = methods;
    ui("editor").hidden = true;
    ui("welcome").hidden = true;
    ui("entries-panel").hidden = false;
    drawEntryCategory();
    ui("entry-category-" + entryCategory).focus();
  }));
  ui("entries-back").addEventListener("click", () => {
    closeMicTest();
    ui("entry-result").replaceChildren();
    ui("entries-panel").hidden = true;
    ui("editor").hidden = !session;
    ui("welcome").hidden = Boolean(session);
    if (session && scriptedInput()) drawInputBindings();
    ui("entries-open").focus();
    update();
  });
  for (const category of entryCategories) {
    ui("entry-category-" + category).addEventListener("click", () => {
      if (entryCategory === category) return;
      entryCategory = category;
      drawEntryCategory();
    });
  }
  ui("entry-id").addEventListener("change", populateEntryForm);
  ui("screenshot").addEventListener("click", () => void perform(async () => {
    await call("screenshot_open");
  }));
  ui("entry-kind").addEventListener("change", () => drawEntryList());
  ui("entry-name").addEventListener("input", update);
  ui("entry-file").addEventListener("click", () => void perform(async () => {
    const target = ui("entry-result");
    try {
      const selected = await call("input_entry_choose_file", entryCategory === "document" ? "document" : null);
      if (ui("entries-panel").hidden || !selected) return;
      entryPath = selected.path ?? selected;
      ui("entry-path").textContent = entryPath;
      if (selected.document) renderAcquisition(target, { status: "ready" }, selected);
      else target.replaceChildren();
    } catch (error) {
      target.textContent = say(String(error), say("workflowOperationFailed"));
    }
  }));
  ui("entry-save").addEventListener("click", () => void perform(async () => {
    const kind = ui("entry-kind").value;
    const saved = await call("input_entry_save", {
      id: ui("entry-id").value || null,
      name: ui("entry-name").value,
      kind,
      path: kind === "file" ? entryPath : null,
      selected_only: kind === "focused_text" && ui("entry-selection").checked,
    });
    await loadEntries();
    drawEntryList(saved.id);
    ui("entry-result").textContent = say("workflowInputEntrySaved");
  }));
  ui("entry-probe").addEventListener("click", () => void perform(async () => {
    const target = ui("entry-result");
    target.textContent = ["focused_text", "selected_text"].includes(ui("entry-kind").value) ? say("workflowInputFocusPrompt") : "";
    try {
      const { result, preview } = await call("input_entry_probe", {
        id: ui("entry-id").value, modality: entryCategory,
      });
      if (!ui("entries-panel").hidden) renderAcquisition(target, result, preview, entryCategory);
    } catch (error) {
      target.textContent = say(String(error), say("workflowOperationFailed"));
    }
  }));
  ui("input-probe").addEventListener("click", () => void probeInput());
  const probeInput = microphone => perform(async () => {
    const node = scriptedInput();
    if (!node) return;
    const target = ui("input-probe-result");
    target.textContent = Object.values(node.sources).some((kind) =>
      ["focused_text", "selected_text"].includes(kind)) ? say("workflowInputFocusPrompt") : "";
    try {
      const { result, preview } = await call("input_probe", {
        workflow: draft, entry_bindings: Object.fromEntries(bindings), ...(microphone && { microphone }),
      });
      renderAcquisition(target, result, preview);
    } catch (error) {
      target.textContent = say(String(error), say("workflowOperationFailed"));
    }
  });
  ui("tools-toggle").addEventListener("click", () => {
    const tools = ui("tools");
    tools.hidden = !tools.hidden;
    if (tools.hidden) micTest?.reset();
    ui("tools-toggle").setAttribute("aria-expanded", String(!tools.hidden));
    graphView?.refit();
    if (!tools.hidden && window.matchMedia?.("(max-width: 1070px)").matches) {
      tools.scrollIntoView({ block: "nearest" });
    }
  });
  ui("back").addEventListener("click", () => {
    beforeLeave(() => {
      const active = libraryButtons.find((entry) => entry.id === id)?.open;
      closeSession();
      ui("editor").hidden = true;
      ui("input-probe-result").replaceChildren();
      ui("welcome").hidden = false;
      status("");
      update();
      (active ?? ui("new")).focus();
    });
  });
  ui("leave-continue").addEventListener("click", leaveEditor);
  ui("leave-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    leaveEditor();
  });
  ui("leave-discard").addEventListener("click", () => void leaveEditor()?.());
  ui("leave-save").addEventListener("click", async () => {
    if (ui("leave-save").disabled) return;
    const navigate = leaveEditor();
    if (await perform(saveWorkflow)) void navigate?.();
  });
  window.addEventListener("synumi-dashboard-close", (event) => {
    if (ui("rename-dialog").open) {
      event.preventDefault();
      return;
    }
    if (!session || !hasUnsavedChanges) return;
    event.preventDefault();
    beforeLeave(event.detail);
  });
  ui("import").addEventListener("click", () => ui("package").click());
  ui("package").addEventListener("change", () => {
    const file = ui("package").files[0];
    if (!file) return;
    ui("package").value = "";
    beforeLeave(() => perform(async () => openDraft(null, await call("import", await encode(file, 8 * 1024 * 1024)))));
  });
  ui("export").addEventListener("click", () => void perform(async () => {
    const result = await call("export", id);
    download(result.name.replace(/[<>:"/\\|?*]/g, "_") + ".synumi", result.bytes, "application/zip");
  }));
  for (const name of ["request", "shortcut", "sample", "sample-audio", "sample-vision", "source"]) {
    ui(name).addEventListener("input", update);
    ui(name).addEventListener("change", update);
  }
  ui("launch-condition").addEventListener("change", () => { launchEdited = true; update(); });
  for (const name of ["sample", "sample-audio", "sample-vision", "test-text", "test-remove-audio", "test-remove-vision"]) {
    ui(name).addEventListener("input", dirtyCase);
    ui(name).addEventListener("change", dirtyCase);
  }
  ui("test-mode").addEventListener("change", () => { drawRules(); dirtyCase(); });
  ui("test-add-rule").addEventListener("click", () => {
    rules.push({ kind: "text_contains", text: "" });
    drawRules();
    dirtyCase();
  });
  ui("test-save").addEventListener("click", () => void perform(saveTestCase));
  ui("report-back").addEventListener("click", leaveReport);
  for (const name of ["source-type", ...Object.keys(modes).map((kind) => "input-" + kind)]) {
    ui(name).addEventListener("change", () => {
      manualSource = true;
      if (checked("input").some((kind) => kind !== "text")) ui("source-type").value = "file";
      if (!checked("input").length) ui("input-text").checked = true;
      applyInput(); draw(); update();
    });
  }
  const shortcutButton = ui("record-shortcut");
  let recordingShortcut = false;

  function renderShortcutRecorder() {
    shortcutButton.toggleAttribute("data-recording", recordingShortcut);
    shortcutButton.textContent = say(recordingShortcut ? "pressShortcut" : "workflowRecordShortcut");
    ui("shortcut-help").hidden = !recordingShortcut;
    ui("shortcut-help").textContent = recordingShortcut ? say("shortcutRecording") : "";
  }
  function stopShortcutRecording() {
    if (!recordingShortcut) return;
    recordingShortcut = false;
    renderShortcutRecorder();
  }
  function recordShortcut(label) {
    ui("shortcut").value = label;
    stopShortcutRecording();
    update();
  }
  shortcutButton.addEventListener("click", () => {
    if (busy || !draft) return;
    recordingShortcut = !recordingShortcut;
    renderShortcutRecorder();
  });
  shortcutButton.addEventListener("blur", stopShortcutRecording);
  window.addEventListener("blur", stopShortcutRecording);
  window.addEventListener("synumi-workflows-hidden", stopShortcutRecording);
  window.addEventListener("synumi-registered-shortcut", ({ detail }) => {
    if (recordingShortcut && document.activeElement === shortcutButton && typeof detail === "string") recordShortcut(detail);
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
    if (document.documentElement.dataset.settingsPlatform === "macos") {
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
      ui("shortcut-help").textContent = say("shortcutKeyHint");
      return;
    }
    recordShortcut([...modifiers, key].join("+"));
  });


  ui("profile").addEventListener("change", () => void perform(async () => {
    if (!builtin && !ui("profile").value) {
      try { await loadProfiles(null, true); }
      catch (error) {
        ui("profile").value = selectedProfileId;
        throw error;
      }
    }
    showProfileModels();
    draw();
  }));
  ui("max-tokens").addEventListener("input", update);
  ui("profile-save").addEventListener("click", () => void perform(async () => {
    await loadProfiles(await call("profile_save", { name: ui("profile-name").value, verified: checked("profile") }));
    ui("profile-name").value = ""; draw();
  }));
  ui("history").addEventListener("change", () => void perform(async () => {
    const record = renderHistory();
    if (record) await showReportOnGraph(record, false);
  }));
  ui("history-options").addEventListener("toggle", () => {
    if (ui("history-options").open) void perform(loadHistory);
  });
  ui("history-refresh").addEventListener("click", () => void perform(loadHistory));
  ui("attach-trial").addEventListener("click", () => { attachTrial = !attachTrial; update(); });
  window.__TAURI__.event?.listen("workflow-agent-progress", ({ payload }) => {
    if (session !== payload.session || activeAgent?.id !== payload.request_id || activeAgent.cancelled) return;
    if (payload.key === "workflowAgentReasoningFallback") activeAgent.reasoningFallback = true;
    activeAgent.progress.textContent = say(payload.key);
    status(payload.key);
  }).catch(() => {});
  window.addEventListener("pagehide", closeSession);
  ui("agent-cancel").addEventListener("click", () => {
    if (!activeAgent || activeAgent.cancelled) return;
    activeAgent.cancelled = true;
    activeAgent.progress.textContent = say("workflowAgentCancelling");
    status("workflowAgentCancelling");
    update();
    if (activeAgent.started) {
      void call("agent_cancel", { session, request_id: activeAgent.id }).catch(() => {});
    }
  });
  ui("generate").addEventListener("click", () => void perform(() => submitAgent(ui("request").value.trim())));
  ui("attach-input-file").addEventListener("click", () => void perform(async () => {
    if (builtin) return;
    const currentSession = session;
    const selected = await call("input_entry_choose_file", "attachment");
    if (selected && session === currentSession) {
      attachedInputFile = typeof selected === "string" ? { path: selected, name: selected.split(/[\\/]/).at(-1) } : selected;
      status("");
    }
  }));
  ui("remove-input-file").addEventListener("click", () => {
    attachedInputFile = null;
    update();
  });
  async function submitAgent(request) {
    if (builtin || !request) return;
    leaveReport();
    const currentSession = session;
    const recent = turns.slice(-4);
    const turn = { id: turns.length + 1, user: request, assistant: null };
    turns.push(turn);
    message("user", request);
    const operation = { id: crypto.randomUUID(), progress: message("agent", say("workflowGenerating")),
      cancelled: false, started: false };
    activeAgent = operation;
    ui("request").value = "";
    status("workflowGenerating");
    update();
    try {
      await saveTestCase();
      if (session !== currentSession || operation.cancelled) throw "workflowAgentCancelled";
      operation.started = true;
      const result = await call("generate", {
        request: { instruction: request, turn: turn.id, recent, draft,
          input_modalities: draft && !managedInput() ? checked("input") : [],
          input_source: manualSource && !managedInput() ? ui("source-type").value : null },
        request_id: operation.id, session: currentSession, id, ...executionSettings(),
        ...(localRename && { local_rename: localRename }),
        launch_condition: ui("launch-condition").value, launch_edited: launchEdited,
        history: ui("include-history").checked ? ui("history").value : null,
        include_trial: attachTrial ? trial?.id : null,
        dependency_error: dependencyError || null,
        input_file: attachedInputFile?.path ?? null,
        ...(scriptedInput() ? { entry_bindings: Object.fromEntries(bindings) } : {}),
      });
      if (session !== currentSession) return;
      if (operation.cancelled) throw "workflowAgentCancelled";
      draftRevision = result.revision ?? null;
      localRename = null;
      if (result.test_case) {
        const showCase = result.test_case.revision !== testCase?.revision;
        fillTestCase(result.test_case);
        if (showCase) ui("debug-options").open = true;
      }
      const verified = result.verification && say(result.verification);
      turn.assistant = result.message || verified || null;
      if (turn.assistant && new TextEncoder().encode(turn.assistant).length > 8192) turn.assistant = null;
      const notice = result.draft && result.notice === "workflowAgentInvalid"
        ? "workflowAgentFollowupInvalid" : result.notice;
      const resultDetails = [result.message, verified,
        result.reasoning_fallback && say("workflowAgentReasoningFallback"),
        result.verification_error && say(result.verification_error), notice && say(notice)].filter(Boolean);
      operation.progress.textContent = resultDetails.join("\n") || say("workflowAgentDone");
      ui("include-history").checked = false;
      attachTrial = false;
      if (result.draft) {
        const previous = draft;
        draft = result.draft;
        if (result.node_efforts) nodeEfforts = new Map(Object.entries(result.node_efforts));
        for (const id of nodeEfforts.keys()) {
          if (!draft.nodes.some(node => node.id === id && node.type === "llm")) nodeEfforts.delete(id);
        }
        if (!id && !launchEdited) ui("launch-condition").value = result.launch_condition ?? defaultLaunch();
        if (result.entry_bindings) bindings = new Map(Object.entries(result.entry_bindings));
        dependencyError = ""; dependencyReport = null;
        dependenciesReady = !draft.dependencies;
        agentChanges = changesBetween(previous, draft);
        ui("input-probe-result").replaceChildren();
        if (scriptedInput()) await loadEntries();
        fillInput(); draw();
        await refreshDependencies();
      }
      if (result.trial) {
        trial = result.trial;
        trialName = draft?.name;
        renderReport(ui("debug-result"), trial, true);
        ui("debug-result").hidden = false;
      } else if (result.draft && trial) {
        trialName = null;
        renderReport(ui("debug-result"), trial, true);
      }
      status(notice || result.verification || (result.draft ? "workflowDraftReady" : ""),
        Boolean(notice || result.verification === "workflowAgentPreviewFailed"));
    } catch (error) {
      if (session === currentSession) {
        operation.progress.textContent = [say(String(error)),
          operation.reasoningFallback && error !== "workflowAgentCancelled" && say("workflowAgentReasoningFallback")
        ].filter(Boolean).join("\n");
        if (error !== "workflowAgentCancelled" && !ui("request").value) ui("request").value = request;
        status(String(error), error !== "workflowAgentCancelled");
      }
    } finally {
      if (activeAgent === operation) activeAgent = null;
    }
  }
  ui("prepare-dependencies").addEventListener("click", () => void perform(async () => {
    if (!draft?.dependencies) return;
    status("workflowDependenciesPreparing");
    const result = await call("dependencies_prepare", draft.dependencies);
    if (result.error || result.error_key) {
      dependencyError = result.error || say(result.error_key);
      dependencyReport = null;
      await refreshDependencies();
      status("workflowDependenciesFailed", true, dependencyError);
      return;
    }
    draft.dependencies = result.dependencies;
    dependencyError = ""; dependencyReport = result.report;
    await refreshDependencies();
    status(dependenciesReady ? "workflowDependenciesReady" : "workflowDependenciesNotPrepared", !dependenciesReady);
  }));
  ui("debug").addEventListener("click", () => void perform(() => testDraft(false)));
  ui("debug-file").addEventListener("click", () => void perform(() => testDraft(true)));
  async function testDraft(chooseFile) {
    await saveTestCase();
    const source = !hasTestInput() && !managedInput() && ui("source-type").value === "file" ? ui("source").value.trim() || null : null;
    if (!chooseFile && !hasTestInput() && !source) {
      await submitAgent(say("workflowTestGenerateRequest"));
      return;
    }
    status("workflowTesting");
    leaveReport();
    const record = await call("debug", {
      session, workflow_id: id, workflow: draft, ...executionSettings(), sample: {},
      source, real_actions: ui("real-actions").checked, ...(chooseFile && { choose_file: true }),
    });
    if (!record) { status(""); return; }
    attachTrial = false;
    if (record.default_test_case) fillTestCase(record.default_test_case);
    showTrial(record);
  }
  async function saveWorkflow() {
    const current = snapshot();
    await saveTestCase();
    if (id && current.definition === savedSnapshot?.definition && current.settings === savedSnapshot?.settings) {
      return true;
    }
    const settingsOnly = ui("freeze").dataset.i18n === "workflowSaveSettings";
    const saved = await call("freeze", { id, session, workflow: draft, ...localSettings() });
    id = saved.id;
    builtin = saved.builtin;
    savedRevision = saved.revision ?? null;
    savedLaunchCondition = saved.launch_condition;
    ui("shortcut").value = saved.shortcut;
    draw();
    savedSnapshot = snapshot();
    await loadHistory(); await loadList();
    status(settingsOnly ? "workflowSettingsSaved" : saved.shortcut ? "workflowFrozen" : "workflowLauncherFrozen");
    return true;
  }
  ui("freeze").addEventListener("click", () => {
    if (!ui("freeze").disabled) void perform(saveWorkflow);
  });

  ui("zoom-in").addEventListener("click", () => graphView?.zoomIn());
  ui("zoom-out").addEventListener("click", () => graphView?.zoomOut());
  ui("zoom-reset").addEventListener("click", () => graphView?.fit());
  update();
})();

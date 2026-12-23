"use strict";

(() => {
  const { core } = window.__TAURI__;
  const { text, use, documentSummary } = window.synumiLocale;
  const byId = id => document.getElementById(id);
  const form = byId("form-content"), info = byId("form-info"), fields = byId("form-fields");
  const deck = byId("input-form");
  let cards;
  const status = byId("form-status"), submit = byId("form-submit"), requirements = byId("form-requirements");
  const files = byId("files"), tools = byId("form-tools"), shelf = byId("shelf");
  const attachments = new Map(), details = new Map();
  const controls = new Set([byId("choose"), byId("more")]);
  let inputFields = [], recorder = null, recordingId, typed = null, pasteImage = null;
  let busy = false, canPick = false, dragging = false;
  const action = (kind, args = {}) => core.invoke("input_form_action", { action: { kind, ...args } });
  for (const id of ["form-drag", "progress-drag", "result-drag"]) {
    byId(id).addEventListener("mousedown", event => {
      if (event.button !== 0 || dragging || cards?.moving) return;
      event.preventDefault();
      void action("drag").catch(() => {});
    });
  }
  const local = label => typeof label === "string" ? label : label[document.documentElement.lang] ?? label.en;
  const modeName = mode => text("workflow" + mode[0].toUpperCase() + mode.slice(1));
  const slot = item => item.modality === "document" ? item.id
    : ["image", "video"].includes(item.modality) ? "vision" : item.modality;

  function element(tag, value) {
    const node = document.createElement(tag);
    if (value) node.textContent = value;
    return node;
  }
  function button(key, click) {
    const node = element("button", text(key));
    node.type = "button";
    node.addEventListener("click", click);
    controls.add(node);
    return node;
  }
  const fileLabel = mode => mode === "file" ? text("workflowFormOtherFiles") : modeName(mode);
  const accepted = types => text("workflowFormAllowed").replace("{types}", types);
  function error(key, field) {
    status.textContent = key === "workflowFormFileType"
      ? text(key) + " " + (field ? accepted(fileLabel(field.modality)) : byId("drop-types").textContent)
      : text(String(key)) || text("workflowOperationFailed");
  }
  function diagnostic(result) {
    if (result.status === "error") return error("workflowInputFault_" + result.code);
    if (result.missingModalities.length) {
      status.textContent = text("workflowLauncherMissing").replace("{modalities}", result.missingModalities.map(modeName).join(", "));
    }
    const checks = element("ul");
    for (const check of result.failedChecks) {
      checks.append(element("li", [check.modality && modeName(check.modality), check.condition, check.reason].filter(Boolean).join(" · ")));
    }
    status.append(checks);
  }

  // Grow the native window before the shelf animates up. Shrink only after the
  // transition so the bottom of the composer remains anchored throughout.
  let resizeTimer, lastHeight, resizing = false;
  const formHeight = () => Math.ceil(deck.getBoundingClientRect().height);
  async function fit() {
    if (resizing || cards?.moving || !window.ResizeObserver) return;
    const height = formHeight();
    if (!height || lastHeight === height) return;
    resizing = true;
    try {
      await action("resize", { height });
      lastHeight = height;
    } catch (failure) {
      error(failure);
      return;
    } finally { resizing = false; }
    if (lastHeight !== formHeight()) void fit();
  }
  async function reserve(height) {
    while (resizing) await new Promise(requestAnimationFrame);
    if (!cards?.moving || !window.ResizeObserver) return;
    lastHeight = undefined;
    await action("resize", { height });
    await new Promise(requestAnimationFrame);
    if (!cards?.moving) void fit();
  }
  function animate() {
    if (!window.ResizeObserver) return;
    clearTimeout(resizeTimer);
    const target = dragging ? 134 : attachments.size ? 98 : canPick ? 35 : 0;
    const before = shelf.offsetHeight;
    const immediate = document.hidden || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    shelf.style.transition = immediate ? "none" : "";
    shelf.hidden = false;
    form.style.setProperty("--room", Math.max(target, before) + "px");
    shelf.style.height = target + "px";
    const finish = () => {
      shelf.hidden = !target;
      form.style.setProperty("--room", target + "px");
    };
    if (target >= before || immediate) finish();
    else resizeTimer = setTimeout(finish, 330);
  }
  function setDrag(value, rejected = false) {
    form.classList.toggle("rejected", rejected);
    byId("drop-label").textContent = text(rejected ? "workflowFormFileType" : "workflowFormDrop");
    if (value === dragging) return;
    dragging = value;
    form.classList.toggle("dragging", dragging);
    animate();
  }
  function updateSubmit() {
    const present = new Set([...attachments.values()].map(item => item.modality));
    if (typed?.value.trim()) present.add("text");
    const missing = inputFields.filter(field => field.required && !present.has(field.modality));
    const conflict = new Set([...attachments.values()].map(slot)).size < attachments.size;
    submit.disabled = busy || conflict || missing.length > 0 || !present.size;
    cards?.refresh();
    const message = conflict ? text("workflowFormConflict") : missing.length
      ? text("workflowLauncherMissing").replace("{modalities}", missing.map(field => local(field.label)).join(", "))
      : !present.size ? text("workflowFormProvideInput") : "";
    if (requirements.textContent !== message) requirements.textContent = message;
    requirements.classList.toggle("conflict", conflict);
    requirements.classList.toggle("visually-hidden", !conflict && (!missing.length || (inputFields.length === 1 && !!typed)));
  }
  function setBusy(value) {
    busy = value;
    if (busy) {
      status.textContent = "";
      setDrag(false);
    }
    controls.forEach(control => { control.disabled = value; });
    updateSubmit();
  }
  async function perform(task, field) {
    if (busy) return;
    const focus = document.activeElement;
    setBusy(true);
    recorder?.disable(true);
    try { await task(); } catch (failure) { error(failure, field); }
    finally {
      recorder?.disable(false);
      setBusy(false);
      if (cards && !cards.acceptsInput) cards.focus();
      else if (document.activeElement === document.body) {
        const previous = focus?.isConnected && focus !== document.body && !focus.closest("[hidden]") ? focus : null;
        (previous ?? typed ?? info).focus();
      }
    }
  }

  function addText(field) {
    typed = element("textarea");
    typed.rows = 1;
    typed.setAttribute("aria-label", local(field.label));
    typed.setAttribute("aria-required", String(field.required));
    typed.readOnly = !field.methods.includes("typing");
    const placeholder = typed.readOnly ? "workflowFormPaste"
      : field.methods.includes("paste") ? "workflowFormText" : "workflowFormType";
    typed.placeholder = local(field.label) === modeName("text") ? text(placeholder)
      : local(field.label) + " · " + text(placeholder);
    function changed() {
      typed.style.height = "auto";
      typed.style.height = typed.scrollHeight + "px";
      updateSubmit();
    }
    typed.addEventListener("input", changed);
    typed.addEventListener("paste", event => {
      if (isImagePaste(event)) return;
      if (!field.methods.includes("paste")) {
        event.preventDefault();
      } else if (typed.readOnly) {
        event.preventDefault();
        typed.value = event.clipboardData?.getData("text/plain") ?? "";
        changed();
      }
    });
    controls.add(typed);
    byId("form-editor").append(typed);
  }

  function symbolIcon(symbol) {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    const use = document.createElementNS(ns, "use");
    use.setAttribute("href", "#" + symbol);
    svg.setAttribute("aria-hidden", "true");
    svg.append(use);
    return svg;
  }
  function icon(item) {
    const ext = item.name.split(".").pop().toLowerCase();
    const symbol = item.modality === "image" ? "photo" : item.modality === "audio" ? "sound"
      : ["docx", "doc"].includes(ext) ? "word" : ["xlsx", "xls", "csv"].includes(ext) ? "excel" : "sheet";
    return symbolIcon(symbol);
  }
  async function preview(tile, glyph, encoded) {
    try {
      const bytes = Uint8Array.from(atob(encoded), char => char.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      try {
        if (!tile.isConnected) return;
        const canvas = element("canvas");
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        canvas.getContext("2d").drawImage(bitmap, 0, 0);
        glyph.replaceWith(canvas);
      } finally { bitmap.close(); }
    } catch { /* The attachment still has a file icon if thumbnail decoding fails. */ }
  }
  function forget(item) {
    if (item.id === recordingId) {
      recorder?.clear();
      recordingId = undefined;
    }
    controls.delete(item.remove);
    item.tile.remove();
    attachments.delete(item.id);
  }
  function removeFile(item) {
    return perform(async () => {
      await action("remove", { modality: item.modality, id: item.id });
      forget(item);
      syncFiles();
    });
  }
  function attach(reply) {
    if (!reply) return;
    for (const data of reply.items ?? [reply]) {
      const { id, modality, name, size, replacedId } = data;
      const previous = attachments.get(replacedId);
      if (previous) forget(previous);
      const label = name || text("workflowFormPasted");
      const parsed = documentSummary(data.document);
      const summary = [label, size && size + " B", parsed].filter(Boolean).join(" · ");
      const tile = element("li");
      tile.className = "file";
      tile.title = local(details.get(modality).field.label) + " · " + summary;
      const caption = element("span", label);
      caption.className = "filename";
      const warning = ["partial", "unavailable"].includes(data.document?.status) ? label + " · " + parsed : "";
      const item = { id, modality, tile, summary, warning, data, name: label };
      const remove = item.remove = button("workflowFormRemove", () => void removeFile(item));
      remove.className = "remove";
      remove.setAttribute("aria-label", text("workflowFormRemove") + " · " + label);
      remove.textContent = "×";
      const glyph = icon({ modality, name: label });
      tile.append(glyph, caption, remove);
      files.append(tile);
      attachments.set(id, item);
      if (data.preview) void preview(tile, glyph, data.preview);
    }
    syncFiles();
    files.scrollLeft = files.scrollWidth;
  }

  function syncFiles() {
    const items = [...attachments.values()];
    for (const item of items) {
      item.tile.classList.toggle("conflict", items.some(other => other !== item && slot(other) === slot(item)));
    }
    for (const [mode, detail] of details) {
      const attached = items.filter(item => item.modality === mode);
      detail.label.textContent = attached.map((item, index) =>
        mode === "document" ? `#${index + 1} · ${item.summary}` : item.summary).join("\n");
      detail.remove.hidden = attached.length !== 1;
      if (detail.choose) detail.choose.textContent = text(attached.length === 1 ? "workflowFileReplace" : "workflowInputChooseFile");
    }
    byId("form-warnings").textContent = items.map(item => item.warning).filter(Boolean).join(" · ");
    byId("tray").hidden = !items.length;
    byId("choose").hidden = !canPick || !!items.length;
    byId("more").hidden = !canPick;
    form.classList.toggle("filled", !!items.length);
    form.classList.toggle("flat", !canPick && !items.length);
    updateSubmit();
    animate();
  }
  function addMedia(field, group) {
    const { modality, methods } = field;
    const actions = element("div");
    actions.className = "form-actions";
    const label = element("p");
    label.className = "form-attachment";
    const current = () => [...attachments.values()].filter(item => item.modality === modality);
    const remove = button("workflowFormRemove", () => {
      const items = current();
      if (items.length === 1) void removeFile(items[0]);
    });
    const detail = { field, label, remove };
    details.set(modality, detail);
    if (methods.includes("file")) {
      detail.choose = button("workflowInputChooseFile", () => void perform(async () => {
        const items = current();
        const args = { modality };
        if (items.length === 1) args.replace = items[0].id;
        attach(await action("file", args));
      }, field));
      actions.append(detail.choose);
    }
    if (modality === "image" && methods.includes("paste")) {
      pasteImage = () => void perform(async () => attach(await action("paste_image")));
      const paste = button("workflowFormPasteImage", pasteImage);
      paste.id = "form-paste-image";
      paste.append(symbolIcon("paste-image"));
      tools.append(paste);
    }
    if (modality === "image" && methods.includes("screenshot")) {
      const capture = button("workflowScreenshotTake", () => void perform(async () => attach(await action("screenshot"))));
      capture.id = "form-capture";
      capture.append(symbolIcon("capture"));
      tools.append(capture);
    }
    actions.append(remove);
    group.append(actions, label);
    if (modality === "audio" && methods.includes("microphone")) {
      group.append(element("p", text("recordingHint")));
      recorder = window.createRecorder(tools, command => action("recording", { command }), {
        onBusy: setBusy,
        onRecorded(reply) { attach(reply); recordingId = reply.id; },
        startLabel: text("workflowFormRecord"), startIcon: symbolIcon("microphone"),
      });
    }
  }

  function render(state) {
    use(state.language);
    byId("form-title").textContent = state.name;
    info.title = text("workflowFormInfo") + " · " + state.name;
    info.setAttribute("aria-label", info.title);
    inputFields = state.fields;
    const fileFields = inputFields.filter(field => field.methods.includes("file"));
    canPick = fileFields.length > 0;
    if (canPick) {
      const types = fileFields.map(field => fileLabel(field.modality)).join(" · ");
      const hint = accepted(types);
      byId("form-types").textContent = types;
      byId("drop-types").textContent = hint;
      byId("choose").title = hint;
      byId("more").title = hint;
      byId("more").setAttribute("aria-label", text("workflowInputChooseFile") + " · " + hint);
    }
    for (const field of inputFields) {
      const group = element("fieldset");
      group.className = "form-field";
      group.append(element("legend", local(field.label) + " · " + text(field.required ? "workflowFormRequired" : "workflowFormOptional")));
      if (field.hint) group.append(element("p", local(field.hint)));
      if (field.modality === "document" || field.modality === "file") {
        group.append(element("p", text(field.modality === "document" ? "workflowFormDocuments" : "workflowFileNotice")));
      }
      if (field.modality === "text") addText(field);
      else addMedia(field, group);
      fields.append(group);
    }
    const has = mode => details.has(mode);
    const notices = [has("file") && text("workflowFormNetwork"), recorder && text("workflowFormAudio"),
      state.sends_documents ? text("workflowDocumentSend")
        : state.uses_model && !!details.size && text("workflowFormModel")].filter(Boolean);
    if (notices.length) byId("form-feedback").append(element("div", notices.join(" ")));
    if (state.attachments.length) attach({ items: state.attachments });
    else syncFiles();
    if (state.inline_result) {
      cards = window.createWorkflowCards({
        action, attachments, typed, icon, preview, reserve, fit, perform, run, dismiss,
        busy: () => busy,
        focusInput() {
          (typed ?? (canPick ? byId(attachments.size ? "more" : "choose") : tools.querySelector("button")) ?? info)
            .focus({ preventScroll: true });
        },
        restore({ text, items }) {
          if (typed) {
            typed.value = text;
            typed.dispatchEvent(new Event("input"));
          }
          for (const item of attachments.values()) forget(item);
          attach({ items });
          const take = items.find(item => item.audio);
          if (take) {
            recordingId = take.id;
            recorder?.restore(take);
          }
        },
      });
    }
    // Measure the entire deck, including the space reserved for the tilted card.
    if (window.ResizeObserver) {
      new ResizeObserver(fit).observe(deck, { box: "border-box" });
      window.addEventListener("resize", () => {
        if (!resizing && !cards?.moving && Math.abs(window.innerHeight - formHeight()) > 1) {
          lastHeight = undefined;
          void fit();
        }
      });
    }
    (typed ?? (canPick ? byId("choose") : tools.querySelector("button")) ?? info).focus();
  }

  const dismiss = () => {
    cards?.dispose();
    recorder?.dispose();
    void action("cancel").catch(() => {});
  };
  window.addEventListener("pagehide", () => { cards?.dispose(); recorder?.dispose(); });
  byId("form-close").addEventListener("click", dismiss);
  info.addEventListener("click", () => {
    fields.hidden = !fields.hidden;
    info.setAttribute("aria-expanded", String(!fields.hidden));
  });
  const pick = () => void perform(async () => attach(await action("file")));
  byId("choose").addEventListener("click", pick);
  byId("more").addEventListener("click", pick);
  window.addEventListener("form-enter", event => {
    if (canPick && !busy && (!cards || cards.acceptsInput)) setDrag(true, event.detail === false);
  });
  window.addEventListener("form-leave", () => setDrag(false));
  window.addEventListener("form-drop", event => {
    setDrag(false);
    if (canPick && !busy && (!cards || cards.acceptsInput)) void perform(async () => attach(await action("drop", { token: event.detail })));
  });
  document.addEventListener("keydown", event => {
    if (event.isComposing) return;
    if (event.repeat && ["Escape", "Enter"].includes(event.key)) { event.preventDefault(); return; }
    if (event.key === "Escape" && (recorder?.cancelTake() || cards?.escape())) {
      event.preventDefault();
      return;
    }
    if (cards && !cards.acceptsInput) return;
    if (event.key === "Escape") { event.preventDefault(); dismiss(); }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      if (!submit.disabled) form.requestSubmit();
    }
    if (event.key === "Delete" && event.target.className === "remove") event.target.click();
  });
  function isImagePaste(event) {
    return pasteImage && [...(event.clipboardData?.items ?? [])].some(item => item.type.startsWith("image/"));
  }
  document.addEventListener("paste", event => {
    if (cards && !cards.acceptsInput) return;
    if (isImagePaste(event)) {
      event.preventDefault();
      pasteImage();
    }
  });
  form.addEventListener("submit", event => {
    event.preventDefault();
    if (!cards || cards.acceptsInput) run();
  });
  function run() {
    updateSubmit();
    if (submit.disabled) return;
    void perform(async () => {
      const send = () => action("submit", { text: typed?.value ?? null });
      const reply = await (cards ? cards.submit(send) : send());
      if (reply?.diagnostic) diagnostic(reply.diagnostic);
    });
  }
  use("system");
  core.invoke("input_form_state").then(render).catch(error);
})();

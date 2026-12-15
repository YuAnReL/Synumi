"use strict";

(() => {
  const { core } = window.__TAURI__;
  const { text, use, documentSummary } = window.synumiLocale;
  const byId = (id) => document.getElementById(id);
  const fields = byId("form-fields"), status = byId("form-status"), submit = byId("form-submit");
  const requirements = byId("form-requirements");
  const controls = [];
  const attachments = new Set();
  const mediaSelections = new Map();
  let inputFields = [], recorder = null;
  let busy = false, typed = null, pasteImage = null;
  const action = (kind, fields = {}) => core.invoke("input_form_action", { action: { kind, ...fields } });
  const local = (label) => typeof label === "string" ? label : label[document.documentElement.lang] ?? label.en;
  const modeName = (mode) => text("workflow" + mode[0].toUpperCase() + mode.slice(1));

  function element(tag, value) {
    const node = document.createElement(tag);
    if (value) node.textContent = value;
    return node;
  }
  function button(key, click) {
    const control = element("button", text(key));
    control.type = "button";
    control.addEventListener("click", click);
    controls.push(control);
    return control;
  }
  function error(key) {
    status.textContent = text(String(key)) || text("workflowOperationFailed");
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
  function updateSubmit() {
    const hasInput = ({ modality }) => modality === "text" ? Boolean(typed?.value.trim()) : attachments.has(modality);
    const missing = inputFields.filter((field) => field.required && !hasInput(field));
    const hasData = inputFields.some(hasInput);
    submit.disabled = busy || missing.length > 0 || !hasData;
    const message = missing.length
      ? text("workflowLauncherMissing").replace("{modalities}", missing.map((field) => local(field.label)).join(", "))
      : inputFields.length && !hasData ? text("workflowFormProvideInput") : "";
    if (requirements.textContent !== message) requirements.textContent = message;
  }
  async function perform(task) {
    if (busy) return;
    busy = true;
    recorder?.disable(true);
    controls.forEach((control) => { control.disabled = true; });
    updateSubmit();
    status.textContent = "";
    try { await task(); } catch (failure) { error(failure); }
    finally {
      busy = false;
      recorder?.disable(false);
      controls.forEach((control) => { control.disabled = false; });
      updateSubmit();
    }
  }
  function addText(field, group) {
    typed = element("textarea");
    typed.setAttribute("aria-label", local(field.label));
    typed.setAttribute("aria-required", String(field.required));
    typed.readOnly = !field.methods.includes("typing");
    typed.addEventListener("input", updateSubmit);
    typed.addEventListener("paste", (event) => {
      if (!field.methods.includes("paste")) {
        event.preventDefault();
        return;
      }
      if (typed.readOnly) {
        event.preventDefault();
        typed.value = event.clipboardData?.getData("text/plain") ?? "";
        updateSubmit();
      }
    });
    controls.push(typed);
    group.append(typed);
  }
  function addMedia(field, group, attachment, parsed) {
    const { modality, methods } = field;
    const actions = element("div");
    actions.className = "form-actions";
    const name = element("p");
    name.className = "form-attachment";
    name.setAttribute("aria-live", "polite");
    const remove = button("workflowFormRemove", () => void perform(async () => {
      await action("remove", { modality });
      selected(undefined);
    }));
    const preview = element("canvas");
    preview.className = "form-preview";
    preview.hidden = true;
    let previewRequest = 0;
    let choose;
    function selected(attachment, encodedImage = "", doc) {
      if (choose && (modality === "document" || modality === "file")) choose.textContent = text(attachment === undefined ? "workflowInputChooseFile" : "workflowFileReplace");
      if (modality === "audio") recorder?.clear();
      if (attachment === undefined) attachments.delete(modality);
      else attachments.add(modality);
      name.textContent = attachment === undefined ? "" :
        [attachment || text("workflowFormPasted"), documentSummary(doc)].filter(Boolean).join(" · ");
      remove.hidden = attachment === undefined;
      const request = ++previewRequest;
      preview.hidden = true;
      if (encodedImage) {
        const bytes = Uint8Array.from(atob(encodedImage), (char) => char.charCodeAt(0));
        void createImageBitmap(new Blob([bytes], { type: "image/png" })).then((bitmap) => {
          if (request === previewRequest) {
            preview.width = bitmap.width;
            preview.height = bitmap.height;
            preview.getContext("2d").drawImage(bitmap, 0, 0);
            preview.hidden = false;
          }
          bitmap.close();
        }).catch(() => {});
      }
    }
    function attach(reply) {
      if (!reply) return;
      mediaSelections.get(reply.replaced)?.();
      selected(reply.name, reply.preview, reply.document);
    }
    mediaSelections.set(modality, selected);
    if (methods.includes("file")) {
      choose = button("workflowInputChooseFile", () => void perform(async () => {
        attach(await action("file", { modality }));
      }));
      actions.append(choose);
    }
    if (modality === "image" && methods.includes("paste")) {
      pasteImage = () => void perform(async () => {
        attach(await action("paste_image"));
      });
      actions.append(button("workflowFormPasteImage", pasteImage));
    }
    if (modality === "image" && methods.includes("screenshot")) {
      actions.append(button("workflowScreenshotTake", () => void perform(async () => {
        attach(await action("screenshot"));
      })));
    }
    actions.append(remove);
    group.append(actions);
    if (modality === "audio" && methods.includes("microphone")) {
      const hint = element("p", text("recordingHint"));
      hint.className = "form-hint";
      group.append(hint);
      recorder = window.createRecorder(group, command => action("recording", { command }), {
        onBusy(value) {
          busy = value;
          controls.forEach(control => { control.disabled = value; });
          if (busy) status.textContent = "";
          updateSubmit();
        },
        onRecorded: attach,
      });
    }
    group.append(name, preview);
    selected(attachment, "", parsed);
  }
  function render(state) {
    use(state.language);
    byId("form-title").textContent = state.name;
    inputFields = state.fields;
    for (const field of inputFields) {
      const group = element("fieldset");
      group.className = "form-field";
      group.append(element("legend", local(field.label) + (field.required ? " *" : "")));
      if (field.hint) {
        const hint = element("p", local(field.hint));
        hint.className = "form-hint";
        group.append(hint);
      }
      const attachment = field.modality === "document" || field.modality === "file";
      if (attachment) {
        const notice = element("p", text(field.modality === "document" ? "workflowDocumentNotice" : "workflowFileNotice") + (state.uses_model ? " " + text("workflowFileModel") : ""));
        notice.className = "form-hint";
        group.append(notice);
      }
      if (field.modality === "text") addText(field, group);
      else addMedia(field, group, state.attachments[field.modality], attachment ? state.document : null);
      fields.append(group);
    }
    updateSubmit();
    (typed ?? controls[0])?.focus();
  }
  const dismiss = () => {
    recorder?.dispose();
    void action("cancel").catch(() => {});
  };
  window.addEventListener("pagehide", () => recorder?.dispose());
  byId("form-close").addEventListener("click", dismiss);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") { event.preventDefault(); dismiss(); }
  });
  document.addEventListener("paste", (event) => {
    if (pasteImage && [...(event.clipboardData?.items ?? [])].some((item) => item.type.startsWith("image/"))) {
      event.preventDefault();
      pasteImage();
    }
  });
  byId("form-content").addEventListener("submit", (event) => {
    event.preventDefault();
    updateSubmit();
    if (submit.disabled) return;
    void perform(async () => {
      const reply = await action("submit", { text: typed?.value ?? null });
      if (reply?.diagnostic) diagnostic(reply.diagnostic);
    });
  });
  use("system");
  core.invoke("input_form_state").then(render).catch(error);
})();

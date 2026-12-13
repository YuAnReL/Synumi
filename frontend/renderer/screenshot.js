"use strict";

(() => {
  const { core } = window.__TAURI__;
  const { text, use } = window.synumiLocale;
  const byId = (id) => document.getElementById(id);
  const view = byId("capture-view"), region = byId("capture-region"), outline = byId("capture-outline");
  const confirm = byId("capture-confirm"), captureStatus = byId("capture-status");
  const editor = byId("capture-editor"), canvas = byId("editor-canvas"), editorStatus = byId("editor-status");
  const tools = byId("editor-tools"), delivery = byId("editor-delivery"), undo = byId("editor-undo");
  const permissions = byId("editor-permissions");
  const ctx = canvas.getContext("2d");
  let state, selection, picking, bitmap, viewport, drawing, tool = "pen", busy = false;
  const commands = [];
  const invoke = (kind, fields = {}) => core.invoke("screenshot_action", { action: { kind, ...fields } });
  const clamp = (value, limit) => Math.min(limit, Math.max(0, value));
  const rect = (first, last) => ({
    x: Math.min(first.x, last.x), y: Math.min(first.y, last.y),
    width: Math.abs(first.x - last.x), height: Math.abs(first.y - last.y),
  });
  const message = (key) => text(String(key)) || text("workflowScreenshotFailed");

  function displaySelector() {
    bitmap?.close();
    bitmap = null;
    selection = picking = drawing = null;
    commands.length = 0;
    captureStatus.textContent = "";
    outline.hidden = true;
    confirm.disabled = true;
    view.hidden = false;
    editor.hidden = true;
  }
  function displayEditor(error, allowPermissions) {
    view.hidden = true;
    editor.hidden = false;
    const editable = Boolean(bitmap && !error);
    tools.hidden = canvas.hidden = delivery.hidden = !editable;
    permissions.hidden = !allowPermissions;
    byId("editor-use").hidden = !state?.use_in_form;
    editorStatus.textContent = error ? message(error) : "";
    if (editable) drawEditor();
  }
  function regionPoint(event) {
    const box = region.getBoundingClientRect();
    return { x: clamp((event.clientX - box.left) / box.width, 1), y: clamp((event.clientY - box.top) / box.height, 1) };
  }
  function drawSelection(point) {
    selection = rect(picking.start, point);
    for (const [style, value] of [["left", selection.x], ["top", selection.y],
      ["width", selection.width], ["height", selection.height]]) outline.style[style] = 100 * value + "%";
    outline.hidden = false;
    confirm.disabled = !selection.width || !selection.height;
  }
  region.addEventListener("pointerdown", (event) => {
    if (busy || !event.isPrimary || event.button !== 0) return;
    picking = { pointer: event.pointerId, start: regionPoint(event) };
    region.setPointerCapture(event.pointerId);
    drawSelection(picking.start);
  });
  region.addEventListener("pointermove", (event) => {
    if (picking?.pointer === event.pointerId) drawSelection(regionPoint(event));
  });
  region.addEventListener("pointerup", (event) => {
    if (picking?.pointer !== event.pointerId) return;
    drawSelection(regionPoint(event));
    picking = null;
    if (!confirm.disabled) confirm.focus();
  });
  region.addEventListener("pointercancel", () => {
    picking = selection = null;
    outline.hidden = confirm.disabled = true;
  });

  async function capture() {
    if (busy || !selection?.width || !selection.height || picking) return;
    busy = confirm.disabled = true;
    captureStatus.textContent = "";
    const { x, y, width, height } = selection;
    try {
      const result = await invoke("capture", { region: [x, y, Math.min(1, x + width), Math.min(1, y + height)] });
      if (result.image) {
        const bytes = Uint8Array.from(atob(result.image), (char) => char.charCodeAt(0));
        bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      }
      displayEditor(result.error, result.permissions);
    } catch (error) {
      if (editor.hidden) captureStatus.textContent = message(error);
      else editorStatus.textContent = message(error);
      confirm.disabled = false;
    } finally { busy = false; }
  }
  confirm.addEventListener("click", () => void capture());

  function editorPoint(event) {
    const box = canvas.getBoundingClientRect();
    return {
      x: viewport.x + clamp((event.clientX - box.left) / box.width, 1) * viewport.width,
      y: viewport.y + clamp((event.clientY - box.top) / box.height, 1) * viewport.height,
    };
  }
  function stroke(mark) {
    const first = mark.points[0], last = mark.points.at(-1);
    ctx.strokeStyle = ctx.fillStyle = mark.color;
    ctx.lineWidth = mark.size;
    ctx.lineJoin = ctx.lineCap = "round";
    ctx.beginPath();
    if (mark.tool === "pen" && mark.points.length === 1) {
      ctx.arc(first.x, first.y, mark.size / 2, 0, Math.PI * 2);
      ctx.fill();
      return;
    }
    if (mark.tool === "rectangle") {
      ctx.rect(first.x, first.y, last.x - first.x, last.y - first.y);
    } else {
      ctx.moveTo(first.x, first.y);
      for (const point of mark.points.slice(1)) ctx.lineTo(point.x, point.y);
      if (mark.tool === "arrow") {
        const angle = Math.atan2(last.y - first.y, last.x - first.x);
        const head = Math.max(12, mark.size * 5);
        for (const side of [-1, 1]) {
          ctx.moveTo(last.x, last.y);
          ctx.lineTo(last.x - head * Math.cos(angle + side * Math.PI / 6),
            last.y - head * Math.sin(angle + side * Math.PI / 6));
        }
      }
    }
    ctx.stroke();
  }
  function drawEditor() {
    if (!bitmap) return;
    viewport = commands.slice().reverse().find((command) => command.tool === "crop")?.region ??
      { x: 0, y: 0, width: bitmap.width, height: bitmap.height };
    if (canvas.width !== viewport.width) canvas.width = viewport.width;
    if (canvas.height !== viewport.height) canvas.height = viewport.height;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.save();
    ctx.translate(-viewport.x, -viewport.y);
    ctx.drawImage(bitmap, 0, 0);
    for (const command of commands) if (command.tool !== "crop") stroke(command);
    if (drawing?.tool === "crop") {
      const selection = rect(drawing.points[0], drawing.points.at(-1));
      ctx.strokeStyle = "#dfe8ff";
      ctx.lineWidth = drawing.size;
      ctx.setLineDash([6, 4]);
      ctx.strokeRect(selection.x, selection.y, selection.width, selection.height);
    } else if (drawing) stroke(drawing);
    ctx.restore();
    undo.disabled = !commands.length || busy;
  }
  canvas.addEventListener("pointerdown", (event) => {
    if (busy || !bitmap || !event.isPrimary || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    drawing = {
      pointer: event.pointerId, tool, points: [editorPoint(event)], color: byId("editor-color").value,
      size: Math.max(2, Math.round(viewport.width / 280)),
    };
    drawEditor();
  });
  function updateDrawing(event) {
    if (drawing?.pointer !== event.pointerId) return false;
    const point = editorPoint(event);
    if (drawing.tool === "pen") {
      if (drawing.points.length < 8192) drawing.points.push(point);
    } else drawing.points[1] = point;
    return true;
  }
  canvas.addEventListener("pointermove", (event) => { if (updateDrawing(event)) drawEditor(); });
  canvas.addEventListener("pointerup", (event) => {
    if (!updateDrawing(event)) return;
    if (drawing.tool === "crop") {
      const selection = rect(drawing.points[0], drawing.points.at(-1));
      if (selection.width >= 4 && selection.height >= 4) {
        const x = Math.floor(selection.x), y = Math.floor(selection.y);
        commands.push({ tool: "crop", region: {
          x, y, width: Math.ceil(selection.x + selection.width) - x, height: Math.ceil(selection.y + selection.height) - y,
        } });
      }
    } else commands.push(drawing);
    drawing = null;
    drawEditor();
  });
  canvas.addEventListener("pointercancel", () => { drawing = null; drawEditor(); });
  for (const button of tools.querySelectorAll("[data-tool]")) {
    button.addEventListener("click", () => {
      tool = button.dataset.tool;
      for (const other of tools.querySelectorAll("[data-tool]")) other.setAttribute("aria-pressed", String(other === button));
    });
  }
  function undoMark() {
    if (!bitmap || busy) return;
    drawing = null;
    commands.pop();
    drawEditor();
  }
  undo.addEventListener("click", undoMark);
  async function deliver(kind) {
    if (!bitmap || busy || drawing) return;
    busy = true;
    editorStatus.textContent = "";
    try {
      const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
      if (!blob) throw "workflowScreenshotFailed";
      if (blob.size > 16 * 1024 * 1024) throw "workflowScreenshotTooLarge";
      let raw = "";
      const bytes = new Uint8Array(await blob.arrayBuffer());
      for (let offset = 0; offset < bytes.length; offset += 16384) {
        raw += String.fromCharCode(...bytes.subarray(offset, offset + 16384));
      }
      const reply = await invoke(kind, { image: btoa(raw) });
      if (reply) editorStatus.textContent = message(reply);
    } catch (error) { editorStatus.textContent = message(error); }
    finally { busy = false; }
  }
  byId("editor-save").addEventListener("click", () => void deliver("save"));
  byId("editor-copy").addEventListener("click", () => void deliver("copy"));
  byId("editor-use").addEventListener("click", () => void deliver("use_image"));
  byId("editor-reselect").addEventListener("click", async () => {
    if (busy) return;
    busy = true;
    try {
      await invoke("reselect");
      await initialize();
    } catch (error) { editorStatus.textContent = message(error); }
    finally { busy = false; }
  });
  permissions.addEventListener("click", () => void invoke("open_permissions").catch((error) => { editorStatus.textContent = message(error); }));
  const cancel = () => void invoke("cancel").catch(() => {});
  byId("capture-cancel").addEventListener("click", cancel);
  byId("editor-close").addEventListener("click", cancel);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") { event.preventDefault(); cancel(); }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z" && bitmap) {
      event.preventDefault();
      undoMark();
    }
  });

  async function initialize() {
    state = await core.invoke("screenshot_state");
    use(state.language);
    if (state.error) displayEditor(state.error, state.permissions);
    else displaySelector();
  }
  use("system");
  void initialize().catch((error) => displayEditor(error, false));
})();

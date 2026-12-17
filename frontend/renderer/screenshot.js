"use strict";

(() => {
  const { core } = window.__TAURI__;
  const { text, use } = window.synumiLocale;
  const byId = (id) => document.getElementById(id);
  const view = byId("capture-view"), region = byId("capture-region"), outline = byId("capture-outline");
  const prompt = byId("capture-controls"), canvas = byId("editor-canvas");
  const tools = byId("editor-tools"), undo = byId("editor-undo");
  const notice = byId("editor-notice"), status = byId("editor-status"), permissions = byId("editor-permissions");
  const ctx = canvas.getContext("2d");
  let state, selection, picking, bitmap, original, viewport, drawing, tool;
  let busy = false, pendingDelivery = null;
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
    bitmap = selection = picking = drawing = viewport = null;
    commands.length = 0;
    setTool(null);
    canvas.width = canvas.height = 0;
    outline.hidden = canvas.hidden = tools.hidden = notice.hidden = true;
    permissions.hidden = byId("editor-retry").hidden = byId("editor-dismiss").hidden = true;
    prompt.hidden = false;
  }
  function failed(error, allowPermissions) {
    outline.hidden = tools.hidden = prompt.hidden = true;
    permissions.hidden = !allowPermissions;
    notice.hidden = byId("editor-retry").hidden = byId("editor-dismiss").hidden = false;
    status.textContent = message(error);
  }
  function placeTools() {
    if (tools.hidden) return;
    const { right, top, bottom } = outline.getBoundingClientRect();
    const { width, height } = tools.getBoundingClientRect();
    const gap = 8;
    const x = Math.max(gap, Math.min(right - width, window.innerWidth - width - gap));
    const below = bottom + gap, above = top - height - gap;
    const limit = window.innerHeight - height - gap;
    const y = below <= limit ? below : above >= gap ? above : Math.max(gap, limit);
    tools.style.left = x + "px";
    tools.style.top = y + "px";
  }
  window.addEventListener("resize", placeTools);
  new ResizeObserver(placeTools).observe(tools);
  function showRegion({ x, y, width, height }) {
    outline.style.left = 100 * x + "%";
    outline.style.top = 100 * y + "%";
    outline.style.width = 100 * width + "%";
    outline.style.height = 100 * height + "%";
    outline.hidden = false;
    placeTools();
  }
  function regionPoint(event) {
    const box = region.getBoundingClientRect();
    return { x: clamp((event.clientX - box.left) / box.width, 1), y: clamp((event.clientY - box.top) / box.height, 1) };
  }
  function drawSelection(point) {
    selection = rect(picking.start, point);
    showRegion(selection);
  }
  region.addEventListener("pointerdown", (event) => {
    if (busy || picking || prompt.hidden || !event.isPrimary || event.button !== 0) return;
    prompt.hidden = true;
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
    if (selection.width && selection.height) void capture();
    else displaySelector();
  });
  region.addEventListener("pointercancel", (event) => {
    if (picking?.pointer === event.pointerId) displaySelector();
  });

  async function capture() {
    busy = true;
    tools.hidden = canvas.hidden = false;
    byId("editor-reselect").disabled = undo.disabled = true;
    placeTools();
    const { x, y, width, height } = selection;
    try {
      const result = await invoke("capture", { region: [x, y, Math.min(1, x + width), Math.min(1, y + height)] });
      if (result.error) {
        failed(result.error, result.permissions);
        return;
      }
      const bytes = Uint8Array.from(atob(result.image), char => char.charCodeAt(0));
      bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      original = { x: 0, y: 0, width: bitmap.width, height: bitmap.height };
      drawEditor();
    } catch (error) {
      failed(error, false);
    } finally {
      busy = false;
      byId("editor-reselect").disabled = false;
      if (pendingDelivery && bitmap && !tools.hidden) void deliver(pendingDelivery);
      pendingDelivery = null;
    }
  }

  function editorPoint(event) {
    const box = canvas.getBoundingClientRect();
    return {
      x: viewport.x + clamp((event.clientX - box.left) / box.width, 1) * viewport.width,
      y: viewport.y + clamp((event.clientY - box.top) / box.height, 1) * viewport.height,
    };
  }
  function stroke(mark) {
    const first = mark.points[0], last = mark.points.at(-1);
    ctx.strokeStyle = mark.color;
    ctx.lineWidth = mark.size;
    ctx.lineJoin = ctx.lineCap = "round";
    ctx.beginPath();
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
    const next = commands.findLast(command => command.tool === "crop")?.region ?? original;
    if (viewport !== next) {
      viewport = next;
      // Keep the crop in its original screen position, including on scaled displays.
      showRegion({
        x: selection.x + selection.width * viewport.x / bitmap.width,
        y: selection.y + selection.height * viewport.y / bitmap.height,
        width: selection.width * viewport.width / bitmap.width,
        height: selection.height * viewport.height / bitmap.height,
      });
    }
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
    if (busy || !bitmap || !tool || !event.isPrimary || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    drawing = {
      pointer: event.pointerId, tool, startX: event.clientX, startY: event.clientY,
      points: [editorPoint(event)], color: byId("editor-color").value,
      size: Math.max(2, Math.round(viewport.width / 280)),
    };
  });
  function updateDrawing(event) {
    if (drawing?.pointer !== event.pointerId) return false;
    // A double-click can arrive with slight pointer jitter. Only drags draw.
    if (drawing.points.length === 1 && Math.hypot(event.clientX - drawing.startX, event.clientY - drawing.startY) < 2) return false;
    const point = editorPoint(event);
    if (drawing.tool === "pen") {
      if (drawing.points.length < 8192) drawing.points.push(point);
    } else drawing.points[1] = point;
    return true;
  }
  canvas.addEventListener("pointermove", (event) => { if (updateDrawing(event)) drawEditor(); });
  canvas.addEventListener("pointerup", (event) => {
    if (drawing?.pointer !== event.pointerId) return;
    if (!updateDrawing(event)) { drawing = null; return; }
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
  const toolButtons = tools.querySelectorAll("[data-tool]");
  function setTool(next) {
    tool = next;
    canvas.classList.toggle("drawing", Boolean(tool));
    for (const button of toolButtons) button.setAttribute("aria-pressed", String(button.dataset.tool === tool));
  }
  for (const button of toolButtons) {
    button.addEventListener("click", () => setTool(tool === button.dataset.tool ? null : button.dataset.tool));
  }
  function undoMark() {
    if (!bitmap || busy) return;
    drawing = null;
    commands.pop();
    drawEditor();
  }
  undo.addEventListener("click", undoMark);
  async function deliver(kind) {
    if (tools.hidden || drawing || (kind === "use_image" && !state?.use_in_form)) return;
    // The toolbar is visible while the native frame is still being decoded.
    if (!bitmap) {
      pendingDelivery ??= kind;
      return;
    }
    if (busy) return;
    busy = true;
    notice.hidden = true;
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
      if (reply) showStatus(reply);
    } catch (error) { showStatus(error); }
    finally { busy = false; }
  }
  function showStatus(key) {
    status.textContent = message(key);
    notice.hidden = false;
  }
  const useImage = () => void deliver("use_image");
  canvas.addEventListener("dblclick", useImage);
  byId("editor-save").addEventListener("click", () => void deliver("save"));
  byId("editor-copy").addEventListener("click", () => void deliver("copy"));
  byId("editor-use").addEventListener("click", useImage);
  async function reselect() {
    if (busy) return;
    busy = true;
    try {
      await invoke("reselect");
      displaySelector();
    } catch (error) { showStatus(error); }
    finally { busy = false; }
  }
  byId("editor-reselect").addEventListener("click", reselect);
  byId("editor-retry").addEventListener("click", reselect);
  permissions.addEventListener("click", () => void invoke("open_permissions").catch(showStatus));
  function cancel() {
    pendingDelivery = null;
    void invoke("cancel").catch(() => {});
  }
  for (const id of ["capture-cancel", "editor-close", "editor-dismiss"]) byId(id).addEventListener("click", cancel);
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
    byId("editor-use").hidden = byId("capture-hint").hidden = !state.use_in_form;
    if (state.error) failed(state.error, state.permissions);
    else displaySelector();
  }
  use("system");
  void initialize().catch(error => failed(error, false)).finally(() => { view.hidden = false; });
})();

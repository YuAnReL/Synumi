"use strict";

// Only a display-only form owns this view. The host retains all file handles.
window.createWorkflowCards = function ({
  action, attachments, typed, icon, preview, reserve, fit, perform, run, dismiss, busy, focusInput, restore,
}) {
  const { text } = window.synumiLocale;
  const $ = id => document.getElementById(id);
  const deck = $("input-form"), form = $("form-content"), input = $("input-card");
  const origin = $("origin"), recall = $("recall"), corner = $("corner"), minis = $("minis");
  const result = $("result-card"), face = $("result-face"), body = $("result-text");
  const copy = $("copy-result"), edit = $("edit-result"), expand = $("expand-result");
  const stop = $("stop-run"), progress = $("progress-card"), status = $("result-status");
  const submit = $("form-submit"), restoreButton = $("restore-input");
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  let phase = "input", saved, pending, motion, disposed = false, expanded = false, copying = false;
  let entrances = [], copiedTimer, saving = false;
  const canAnimate = () => !reduced.matches && !document.hidden && !!deck.animate;
  const acceptsInput = () => !disposed && !motion && (phase === "input" || phase === "compare");
  const label = (button, key) => { button.querySelector("span").textContent = text(key); };
  const focus = node => node.focus({ preventScroll: true });
  function focusFront() {
    if (disposed || motion) return;
    if (phase === "running") focus(stop);
    else if (phase === "output") focus(recall);
    else if (!busy()) focusInput();
  }

  function summarize() {
    const items = [...attachments.values()];
    minis.replaceChildren();
    for (const item of items.slice(0, 3)) {
      const mini = icon(item);
      mini.dataset.id = item.id;
      minis.append(mini);
    }
    if (items.length > 3) minis.append("+" + (items.length - 3));
    $("excerpt").textContent = typed?.value.trim().replace(/\s+/g, " ") ||
      items.map(item => item.name).join(" · ") || $("form-title").textContent;
  }

  function refresh() {
    const changed = saved && (saved.text !== typed?.value || saved.items.length !== attachments.size ||
      [...attachments.keys()].some((id, i) => saved.items[i].id !== id));
    $("origin-title").textContent = text(changed ? "cardChanged" : "cardOriginal");
    $("previous").hidden = !changed && !(saved && phase === "running");
    $("previous").textContent = text(changed ? "cardPrevious" : "cardPrior");
    restoreButton.hidden = phase !== "compare" || !changed;
    restoreButton.disabled = busy();
    $("rerun").disabled = submit.disabled;
    corner.disabled = busy();
  }

  function finishEntrance() {
    entrances.forEach(animation => animation.cancel());
    entrances = [];
  }
  function show(next, enter = false) {
    const folding = next === "running" && phase !== "output";
    const oldHeight = folding ? form.offsetHeight : 0;
    finishEntrance();
    phase = next;
    const stacked = phase !== "input", comparing = phase === "compare", running = phase === "running";
    const output = phase === "output", prior = running && !!saved;
    deck.classList.toggle("stacked", stacked);
    deck.classList.toggle("compare", comparing);
    deck.classList.toggle("rerunning", prior);
    form.inert = running || output;
    origin.hidden = !stacked;
    origin.inert = !output;
    recall.setAttribute("aria-expanded", String(comparing));
    result.hidden = !stacked || (running && !prior);
    face.inert = !output;
    corner.hidden = !comparing;
    progress.hidden = !running;
    $("run-again").hidden = !stacked;
    submit.title = text(stacked ? "cardRerun" : "workflowFormRun");
    submit.setAttribute("aria-label", submit.title);
    if (stacked) summarize();
    refresh();
    if (enter && canAnimate()) {
      const timing = { duration: 520, easing: "cubic-bezier(.2,.8,.2,1)" };
      if (folding) {
        const lift = deck.offsetHeight - oldHeight - input.offsetTop;
        entrances.push(input.animate([
          { transform: "translateY(" + lift + "px)", width: "100%" },
          { transform: getComputedStyle(input).transform, width: input.offsetWidth + "px" },
        ], timing), form.animate([
          { visibility: "visible", opacity: 1 }, { visibility: "visible", opacity: 0, offset: .62 },
          { visibility: "hidden", opacity: 0 },
        ], timing), origin.animate([{ opacity: 0 }, { opacity: 1 }], timing));
      }
      entrances.push((running ? progress : result).animate([
        { opacity: .15, transform: "translateY(12px) scale(.97)" },
        { opacity: 1, transform: "none" },
      ], timing));
    }
    focusFront();
  }

  function settle() {
    if (!motion) return;
    const { target, animations } = motion;
    motion = null;
    animations.forEach(animation => animation.cancel());
    deck.inert = false;
    show(target);
    deck.classList.toggle("dealing", false);
    void deck.offsetHeight;
    void fit();
  }

  async function swap(target) {
    if (motion || busy() || copying || disposed) return;
    finishEntrance();
    summarize();
    const drawing = target === "compare";
    const job = motion = { target, animations: [] };
    deck.inert = true;
    if (!canAnimate()) return settle();
    const height = result.offsetHeight, spread = 2 * height + 24;
    const budget = Math.min(520, Math.max(deck.offsetHeight, Math.ceil(spread * .81 + 30)));
    try { await reserve(budget); } catch { if (motion === job) settle(); return; }
    if (motion !== job) return;
    const scale = Math.min(.81, (window.innerHeight - 28) / spread);
    if (scale < .5 || !canAnimate() || height !== result.offsetHeight) return settle();

    // Measure both resting positions before transforming any ancestor. A single
    // timeline plays in reverse so the summary always belongs to the input card.
    deck.classList.toggle("compare", false);
    const start = input.getBoundingClientRect(), slot = result.getBoundingClientRect();
    deck.classList.toggle("compare", true);
    deck.classList.toggle("dealing", true);
    corner.hidden = false;
    const tilt = getComputedStyle(result).transform;
    const frame = deck.getBoundingClientRect();
    const offset = window.innerHeight / 2 - (frame.top + frame.height / 2);
    const shift = (frame.top + frame.height / 2) - (slot.top + height / 2);
    const timing = { duration: 840, fill: "both", direction: drawing ? "normal" : "reverse" };
    const ease = "cubic-bezier(.42,0,.24,1)", land = "cubic-bezier(.32,0,.25,1)";
    function animate(node, frames) {
      const animation = node.animate(frames, timing);
      job.animations.push(animation);
      return animation;
    }
    function fade(node, from, to, a, b) {
      animate(node, [{ opacity: from }, { opacity: from, offset: a }, { opacity: to, offset: b }, { opacity: to }]);
    }
    const tray = $("files").getBoundingClientRect();
    for (const mini of minis.querySelectorAll("svg")) {
      const tile = attachments.get(mini.dataset.id)?.tile.querySelector("svg,canvas");
      if (!tile) continue;
      const a = mini.getBoundingClientRect(), b = tile.getBoundingClientRect();
      if (!a.width || !b.width || b.left < tray.left || b.right > tray.right) continue;
      const dx = b.left - a.left + (b.width - a.width) / 2;
      const dy = b.top - a.top + (b.height - a.height) / 2;
      const move = (x, y, ratio) => `translate(${x}px,${y}px) scale(${ratio})`;
      for (const [node, from, to] of [[mini, "none", move(dx, dy, b.width / a.width)],
        [tile, move(-dx, -dy, a.width / b.width), "none"]]) {
        animate(node, [{ transform: from }, { transform: from, offset: .08, easing: ease },
          { transform: to, offset: .36 }, { transform: to }]);
      }
    }
    const pull = animate(deck, [
      { transform: "none", easing: ease },
      { transform: `translateY(${offset}px) scale(${scale})`, offset: .48, easing: land },
      { transform: "none" },
    ]);
    animate(input, [
      { width: start.width + "px", transform: `translateY(${start.top - slot.top}px)`, zIndex: 0, easing: ease },
      { width: slot.width + "px", transform: `translateY(${shift - height / 2 - 12}px) rotate(-1deg)`, zIndex: 0, offset: .48, easing: land },
      { zIndex: 2, offset: .49 },
      { width: slot.width + "px", transform: "none", zIndex: 2 },
    ]);
    for (const child of recall.children) if (child !== minis) fade(child, 1, 0, .06, .17);
    fade(origin, 1, 0, .11, .33);
    animate(result, [
      { transform: "none", easing: ease },
      { transform: `translateY(${shift + height / 2 + 12}px) rotate(1.2deg)`, offset: .48, easing: land },
      { transform: tilt },
    ]);
    fade(face, 1, 0, .53, .78);
    fade(corner, 0, 1, .78, .96);
    pull.onfinish = () => { if (motion === job) settle(); };
    job.playing = true;
  }

  function setEdit(value) {
    body.readOnly = !value;
    label(edit, value ? "cardDone" : "cardEdit");
    if (value) focus(body);
  }
  function setExpanded(value) {
    expanded = value;
    result.classList.toggle("expanded", value);
    expand.setAttribute("aria-expanded", String(value));
    label(expand, value ? "cardCollapse" : "cardExpand");
  }
  function resetCopy() {
    clearTimeout(copiedTimer);
    label(copy, "cardCopy");
    copy.disabled = !body.value.trim();
  }

  // The display consumes explicit UI actions only. No path, input attachment or
  // intermediate workspace artifact is automatically treated as an output.
  function renderResult({ id, text: value, title, files = [] }) {
    const filesBox = $("result-files"), all = $("save-all");
    filesBox.replaceChildren();
    $("deliveries").hidden = !files.length;
    filesBox.scrollLeft = 0;
    all.hidden = files.length < 2;
    all.onclick = all.hidden ? null : () => save(id);
    for (const [index, file] of files.entries()) {
      const tile = document.createElement("button");
      tile.className = "file";
      tile.title = text("cardSaveImage").replace("{name}", file.name);
      tile.setAttribute("aria-label", tile.title);
      tile.addEventListener("click", () => save(id, index));
      const caption = document.createElement("span"), stem = document.createElement("span");
      caption.className = "filename";
      const dot = file.name.lastIndexOf(".");
      stem.textContent = dot > 0 ? file.name.slice(0, dot) : file.name;
      caption.append(stem, dot > 0 ? file.name.slice(dot) : "");
      const glyph = icon(file);
      tile.append(glyph, caption);
      filesBox.append(tile);
      if (file.preview) void preview(tile, glyph, file.preview);
    }
    $("result-title").hidden = !title || !value;
    $("result-title").textContent = title || "";
    body.hidden = copy.hidden = edit.hidden = expand.hidden = !value;
    body.value = value || "";
    body.scrollTop = 0;
    clearStatus();
    setEdit(false);
    setExpanded(false);
    resetCopy();
  }
  function clearStatus() {
    status.textContent = "";
    status.classList.toggle("saved", false);
  }
  function save(id, index) {
    if (disposed || id !== saved?.id) return;
    return deliver(async () => {
      saving = true;
      try {
        const count = await (index === undefined
          ? action("save_images", { id }) : action("save_image", { id, index }));
        if (count && !disposed && id === saved?.id) {
          status.classList.toggle("saved", true);
          status.textContent = text(count === 1 ? "cardSavedImage" : "cardSavedImages").replace("{count}", count);
        }
      } finally {
        saving = false;
        // A platform save panel temporarily takes focus from the WebView.
        if (!document.hasFocus()) setTimeout(() => {
          if (!disposed && !saving && phase === "output" && !document.hasFocus()) dismiss();
        }, 250);
      }
    });
  }
  async function deliver(task) {
    if (disposed || copying || busy() || motion || phase !== "output") return;
    copying = true;
    clearStatus();
    try { await task(); }
    catch (error) { status.textContent = text(String(error)) || text("workflowOperationFailed"); }
    finally { copying = false; }
  }
  copy.addEventListener("click", () => deliver(async () => {
    const value = body.value;
    await action("copy_result", { id: saved.id, text: value });
    if (disposed || value !== body.value) return;
    label(copy, "cardCopied");
    copiedTimer = setTimeout(resetCopy, 1700);
  }));
  body.addEventListener("input", resetCopy);
  edit.addEventListener("click", () => setEdit(body.readOnly));
  expand.addEventListener("click", () => setExpanded(!expanded));
  recall.addEventListener("click", () => void swap("compare"));
  corner.addEventListener("click", () => void swap("output"));
  $("rerun").addEventListener("click", () => { if (!copying && !motion) run(); });
  function back() {
    if (busy() || copying || motion) return;
    void perform(async () => {
      try { await action("discard_result", { id: saved.id }); }
      catch (error) {
        status.textContent = text(String(error)) || text("workflowOperationFailed");
        return;
      }
      saved = null;
      renderResult({});
      show("input");
    }).then(focusFront);
  }
  $("back-input").addEventListener("click", back);
  restoreButton.addEventListener("click", () => void perform(async () => {
    await action("restore", { id: saved.id });
    restore(saved);
  }).then(focusFront));

  window.addEventListener("form-running", event => {
    if (!pending || pending.id || disposed) return;
    pending.id = event.detail;
    stop.disabled = false;
    show("running", true);
  });
  async function halt() {
    if (!pending?.id || stop.disabled) return;
    stop.disabled = true;
    try { await action("stop", { id: pending.id }); }
    catch { if (phase === "running") stop.disabled = false; }
  }
  stop.addEventListener("click", halt);
  async function submitRun(send) {
    const request = pending = { from: phase, text: typed?.value, items: [...attachments.values()].map(item => item.data) };
    clearStatus();
    try {
      const reply = await send();
      if (disposed || pending !== request) return;
      if (reply?.diagnostic) {
        if (phase === "output") show("compare");
        return reply;
      }
      if (reply?.stopped) return show(request.from);
      const data = reply?.result;
      if (!data?.id || (request.id && data.id !== request.id) || (!data.text && !data.files?.length)) {
        throw "workflowOperationFailed";
      }
      saved = { id: data.id, text: request.text, items: request.items };
      renderResult(data);
      show("output", true);
    } catch (error) {
      if (disposed) return;
      if (error === "workflowFormStale") return dismiss();
      show(request.from);
      if (phase !== "output") throw error;
      status.textContent = text(String(error)) || text("workflowOperationFailed");
    } finally { pending = null; }
  }
  function escape() {
    if (motion) settle();
    else if (phase === "running") void halt();
    else if (phase === "compare") void swap("output");
    else if (phase !== "output") return false;
    else if (!body.readOnly) { setEdit(false); focus(edit); }
    else if (expanded) setExpanded(false);
    else back();
    return true;
  }
  document.addEventListener("visibilitychange", () => { if (document.hidden) settle(); });
  reduced.addEventListener("change", settle);
  window.addEventListener("resize", () => { if (motion?.playing) settle(); });
  window.addEventListener("blur", () => {
    if (!saving && (phase === "output" || phase === "running")) dismiss();
  });
  return {
    refresh, escape, submit: submitRun, focus: focusFront,
    get acceptsInput() { return acceptsInput(); },
    get moving() { return !!motion; },
    dispose() {
      disposed = true;
      pending = saved = null;
      finishEntrance();
      motion?.animations.forEach(animation => animation.cancel());
      motion = null;
      clearTimeout(copiedTimer);
    },
  };
};

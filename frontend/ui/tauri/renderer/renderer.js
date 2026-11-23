"use strict";

const api = window.companion;
const { use: useLanguage, text } = window.synumiLocale;
const byId = (id) => document.getElementById(id);
let state = { phase: "paused" }, pending = false;
const editor = byId("refined"), maxBytes = 128 * 1024;
const apply = byId("apply");
const review = byId("review");
const shortcutGuide = byId("shortcut-guide");
let acceptedText = "", editedSinceRender = false;

if (CSS.supports("backdrop-filter", "url(#review-rim-lens)")) {
  const rim = new Image();
  rim.src = document.querySelector("#review-rim-lens feImage").getAttribute("href");
  void rim.decode().then(() => apply.setAttribute("data-lens-ready", ""), () => {});
}

function updateEditor() {
  const ready = state.phase === "ready";
  apply.disabled = !ready || pending || !editor.value.trim();
  editor.readOnly = !ready || pending;
}

new ResizeObserver(() => {
  if (state.phase === "ready") {
    void api.resize(state.id, Math.ceil(review.getBoundingClientRect().height)).catch(() => {});
  }
}).observe(review);

editor.addEventListener("input", () => {
  if (state.phase !== "ready" || pending) return;
  if (new TextEncoder().encode(editor.value).length > maxBytes) {
    editor.value = acceptedText;
    byId("edit-status").textContent = text("editTooLarge");
    return;
  }
  byId("edit-status").textContent = "";
  acceptedText = editor.value; editedSinceRender = true;
  state = { ...state, refined: acceptedText, unchanged: acceptedText === state.original };
  updateEditor();
  void api.edit(state.id, acceptedText).catch(() => {});
});

function render(value) {
  useLanguage(value.ui_language ?? "system");
  const enteringGuide = value.phase === "welcome" && state.phase !== "welcome";
  state = value; pending = false;
  const guide = state.phase === "welcome";
  const ready = state.phase === "ready";
  review.hidden = guide;
  shortcutGuide.hidden = !guide;
  if (guide) {
    const keys = (state.shortcut || "Ctrl+Alt+R").split("+");
    byId("shortcut-keys").replaceChildren(...keys.flatMap((key, index) => {
      const cap = document.createElement("kbd");
      cap.textContent = key;
      if (!index) return [cap];
      const separator = document.createElement("span");
      separator.textContent = "+";
      separator.setAttribute("aria-hidden", "true");
      return [separator, cap];
    }));
    if (enteringGuide) shortcutGuide.focus({ preventScroll: true });
  }
  editor.hidden = !ready;
  editor.value = ready ? state.refined || "" : "";
  acceptedText = editor.value; editedSinceRender = false;
  byId("edit-status").textContent = "";
  byId("apply").hidden = !["refining", "ready", "failed", "applying"].includes(state.phase);
  const phaseMessages = { refining: "refining", failed: "refinementFailed", applying: "applying" };
  const status = byId("review-status");
  status.hidden = ready;
  status.textContent = ready ? "" : text(state.message_key ?? phaseMessages[state.phase]) || state.message || "";
  updateEditor();
  if (ready) editor.focus({ preventScroll: true });
}

async function applyRefinement() {
  if (pending || state.phase !== "ready" || !state.id || !editor.value.trim()) return;
  pending = true; updateEditor();
  try { await api.decide(state.id, "apply", editedSinceRender ? editor.value : undefined); }
  finally { pending = false; updateEditor(); }
}

apply.addEventListener("click", () => void applyRefinement());
byId("guide-drag").addEventListener("mousedown", (event) => {
  if (state.phase !== "welcome" || event.button !== 0) return;
  event.preventDefault();
  void api.dragGuide().catch(() => {});
});
byId("guide-close").addEventListener("click", () => void api.dismiss());
byId("guide-done").addEventListener("click", () => void api.dismiss());
document.addEventListener("keydown", (event) => {
  if (event.isComposing) return;
  if (event.key === "Escape") { event.preventDefault(); void api.dismiss(); }
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && state.phase === "ready") {
    event.preventDefault(); void applyRefinement();
  }
});
api.onState(render);
void api.state().then(render);

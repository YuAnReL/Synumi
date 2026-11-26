"use strict";

const api = window.companion;
const { use: useLanguage, text } = window.synumiLocale;
const byId = (id) => document.getElementById(id);
let state = { phase: "paused" }, pending = false;
const editor = byId("refined"), maxBytes = 128 * 1024;
const apply = byId("apply");
const clipboardAction = byId("clipboard-action");
const review = byId("review");
const reviewDrag = byId("review-drag");
const shortcutGuide = byId("shortcut-guide");
let acceptedText = "", editedSinceRender = false;
let enterReviewId;

if (CSS.supports("backdrop-filter", "url(#review-rim-lens)")) {
  const rim = new Image();
  rim.src = document.querySelector("#review-rim-lens feImage").getAttribute("href");
  void rim.decode().then(() => apply.setAttribute("data-lens-ready", ""), () => {});
}

function hasTextPanel(phase) {
  return phase === "ready" || phase === "confirming";
}

function updateEditor() {
  const ready = state.phase === "ready";
  apply.disabled = !hasTextPanel(state.phase) || pending || !editor.value.trim();
  editor.readOnly = !ready || pending;
}

new ResizeObserver(() => {
  if (hasTextPanel(state.phase)) {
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
  byId("edit-status").textContent = state.copy_only ? text("copyOnlyHelp") : "";
  acceptedText = editor.value; editedSinceRender = true;
  state = { ...state, refined: acceptedText, unchanged: acceptedText === state.original };
  updateEditor();
  void api.edit(state.id, acceptedText).catch(() => {});
});

function render(value) {
  useLanguage(value.ui_language ?? "system");
  const enteringGuide = value.phase === "welcome" && state.phase !== "welcome";
  if (value.id !== state.id || value.phase !== state.phase) enterReviewId = undefined;
  state = value; pending = false;
  const guide = state.phase === "welcome";
  const ready = state.phase === "ready";
  const confirming = state.phase === "confirming";
  const showText = hasTextPanel(state.phase);
  review.hidden = guide;
  review.setAttribute("aria-label", text(confirming ? "clipboardOriginal" : "review"));
  review.setAttribute("data-phase", state.phase);
  review.setAttribute("data-clipboard", String(Boolean(state.clipboard)));
  reviewDrag.hidden = !showText && state.phase !== "refining";
  review.style.maxHeight = showText ? `${state.max_height}px` : "";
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
  editor.hidden = !showText;
  editor.value = confirming ? state.original : ready ? state.refined || "" : "";
  editor.setAttribute("aria-label", text(confirming ? "clipboardOriginal" : "editRefinement"));
  editor.setAttribute("placeholder", confirming || state.copy_only ? "" : text("enterText"));
  acceptedText = editor.value; editedSinceRender = false;
  const help = text(confirming ? "clipboardConfirmHelp" : state.copy_only ? "copyOnlyHelp" : "reviewHelp");
  byId("edit-status").textContent = confirming || (ready && state.copy_only) ? help : "";
  byId("review-help").textContent = help;
  const actionLabel = text(confirming ? "refineClipboard" : state.copy_only ? "copySuggestion" : "apply");
  clipboardAction.hidden = !state.clipboard;
  clipboardAction.textContent = state.clipboard ? actionLabel : "";
  apply.setAttribute("aria-label", actionLabel);
  apply.setAttribute("title", `${actionLabel} (Enter)`);
  apply.hidden = !showText && (state.clipboard || !["refining", "failed", "applying"].includes(state.phase));
  const phaseMessages = { refining: "refining", failed: "refinementFailed", applying: "applying" };
  const status = byId("review-status");
  status.hidden = showText;
  status.textContent = showText ? "" : text(state.message_key ?? phaseMessages[state.phase]) || state.message || "";
  updateEditor();
  if (showText) editor.focus({ preventScroll: true });
}

async function finishReview() {
  if (pending || !hasTextPanel(state.phase) || !state.id || !editor.value.trim()) return;
  const id = state.id;
  pending = true; updateEditor();
  try {
    if (state.phase === "confirming") {
      await api.decide(id, "refine");
    } else if (state.copy_only) {
      try {
        await navigator.clipboard.writeText(editor.value);
        if (state.id === id) byId("edit-status").textContent = text("suggestionCopied");
      } catch {
        if (state.id === id) {
          editor.focus({ preventScroll: true });
          editor.select();
          byId("edit-status").textContent = text("copySelection");
        }
      }
    } else {
      await api.decide(id, "apply", editedSinceRender ? editor.value : undefined);
    }
  } finally {
    if (state.id === id) { pending = false; updateEditor(); }
  }
}

apply.addEventListener("click", () => void finishReview());
reviewDrag.addEventListener("mousedown", (event) => {
  if (reviewDrag.hidden || event.button !== 0) return;
  event.preventDefault();
  void api.drag(state.id).catch(() => {});
});
byId("guide-drag").addEventListener("mousedown", (event) => {
  if (state.phase !== "welcome" || event.button !== 0) return;
  event.preventDefault();
  void api.drag().catch(() => {});
});
byId("guide-close").addEventListener("click", () => void api.dismiss());
byId("guide-done").addEventListener("click", () => void api.dismiss());
window.addEventListener("blur", () => { enterReviewId = undefined; });
document.addEventListener("keydown", (event) => {
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === "Escape") {
    enterReviewId = undefined;
    event.preventDefault();
    void api.dismiss();
  }
  if (event.key === "Enter" && !event.shiftKey && !event.altKey && hasTextPanel(state.phase)) {
    event.preventDefault();
    if (!event.repeat && !apply.disabled) enterReviewId = state.id;
  }
});
document.addEventListener("keyup", (event) => {
  if (event.key !== "Enter") return;
  const id = enterReviewId;
  enterReviewId = undefined;
  if (id === undefined || id !== state.id || event.isComposing || event.keyCode === 229) return;
  // Wait for release so a held Enter cannot repeat into the original input after Apply.
  event.preventDefault();
  void finishReview();
});
api.onState(render);
api.onWorkArea(({ id, max_height }) => {
  if (hasTextPanel(state.phase) && state.id === id) review.style.maxHeight = `${max_height}px`;
});
void api.state().then(render);

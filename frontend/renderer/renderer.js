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
const guideSetup = byId("guide-setup"), guideShortcuts = byId("guide-shortcuts");
const guideNext = byId("guide-next"), guideBack = byId("guide-back"), guideDone = byId("guide-done");
const guideRecording = byId("guide-recording"), guideRecordingMotion = byId("guide-recording-motion");
let acceptedText = "", editedSinceRender = false;
let enterReviewId;

if (CSS.supports("backdrop-filter", "url(#review-rim-lens)")) {
  const rim = new Image();
  rim.src = document.querySelector("#review-rim-lens feImage").getAttribute("href");
  void rim.decode().then(() => apply.setAttribute("data-lens-ready", ""), () => {});
}

function canDecide(phase) {
  return phase === "ready";
}

function showsText(value) {
  return canDecide(value.phase) || (value.phase === "refining" && Boolean(value.preview));
}

function updateEditor() {
  const ready = state.phase === "ready";
  apply.disabled = !canDecide(state.phase) || state.display_only || pending || !editor.value.trim();
  editor.readOnly = !ready || state.display_only || pending;
}

new ResizeObserver(() => {
  if (showsText(state)) {
    void api.resize(state.id, Math.ceil(review.getBoundingClientRect().height)).catch(() => {});
  }
}).observe(review);

editor.addEventListener("input", () => {
  if (state.phase !== "ready" || state.display_only || pending) return;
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

function showGuideRecording(visible) {
  if (!visible) {
    guideRecording.removeAttribute("src");
    guideRecordingMotion.removeAttribute("srcset");
    return;
  }
  const filename = `guide-setup-${document.documentElement.lang}`;
  const animation = `${filename}.gif`;
  if (guideRecordingMotion.getAttribute("srcset") === animation) return;
  guideRecordingMotion.setAttribute("srcset", animation);
  guideRecording.setAttribute("src", `${filename}.webp`);
}

function showGuidePage(setup, focusHeading = false) {
  guideSetup.hidden = !setup;
  guideShortcuts.hidden = setup;
  guideNext.hidden = !setup;
  guideBack.hidden = setup;
  guideDone.hidden = setup;
  showGuideRecording(setup);
  byId("guide-progress").textContent = text(setup ? "guideSetupStep" : "guideShortcutsStep");
  const heading = setup ? "guide-setup-title" : "shortcut-title";
  shortcutGuide.setAttribute("aria-labelledby", heading);
  if (focusHeading) byId(heading).focus({ preventScroll: true });
}

function render(value) {
  useLanguage(value.ui_language ?? "system");
  if (state.phase === "refining" && value.phase === "refining" &&
      state.id === value.id && state.preview && value.preview &&
      state.ui_language === value.ui_language && state.max_height === value.max_height) {
    if (editor.value !== value.preview) {
      editor.value = value.preview;
      editor.scrollTop = editor.scrollHeight;
    }
    state = value;
    return;
  }
  if (state.phase === "ready" && value.phase === "ready" &&
      state.id === value.id && state.ui_language === value.ui_language) {
    state = editedSinceRender ? { ...value, refined: acceptedText, unchanged: acceptedText === value.original } : value;
    review.style.maxHeight = `${state.max_height}px`;
    return;
  }
  const wasGuide = state.phase === "welcome";
  const enteringGuide = value.phase === "welcome" && !wasGuide;
  if (value.id !== state.id || value.phase !== state.phase) enterReviewId = undefined;
  state = value; pending = false;
  const guide = state.phase === "welcome";
  const ready = state.phase === "ready";
  const streaming = state.phase === "refining" && Boolean(state.preview);
  const showText = showsText(state);
  review.hidden = guide;
  review.setAttribute("aria-label", text("review"));
  review.setAttribute("data-phase", state.phase);
  review.setAttribute("data-clipboard", String(Boolean(state.clipboard)));
  reviewDrag.hidden = !showText && state.phase !== "refining";
  review.style.maxHeight = showText ? `${state.max_height}px` : "";
  shortcutGuide.hidden = !guide;
  if (guide) {
    const mac = state.platform === "macos";
    byId("guide-settings-location").textContent = text(mac ? "guideSettingsMac" : "guideSettingsWindows");
    byId("guide-accessibility").hidden = !mac;
    showGuidePage(enteringGuide || !guideSetup.hidden);
    const keys = (state.shortcut || (mac ? "Super+Alt+Shift+Space" : "Ctrl+Alt+R")).split("+");
    byId("shortcut-keys").replaceChildren(...keys.flatMap((key, index) => {
      const cap = document.createElement("kbd");
      cap.textContent = mac ? ({ Super: "⌘", Alt: "⌥", Ctrl: "⌃", Shift: "⇧" }[key] || key) : key;
      if (!index) return [cap];
      const separator = document.createElement("span");
      separator.textContent = "+";
      separator.setAttribute("aria-hidden", "true");
      return [separator, cap];
    }));
    if (enteringGuide) shortcutGuide.focus({ preventScroll: true });
  } else if (wasGuide) {
    showGuideRecording(false);
  }
  editor.hidden = !showText;
  editor.value = ready ? state.refined || "" : streaming ? state.preview : "";
  editor.setAttribute("aria-label", text(streaming ? "streamingPreview" : state.display_only ? "workflowResult" : "editRefinement"));
  editor.setAttribute("placeholder", streaming || state.copy_only ? "" : text("enterText"));
  acceptedText = editor.value; editedSinceRender = false;
  const help = text(streaming ? "refining" : state.display_only ? "workflowResultHelp" : state.copy_only ? "copyOnlyHelp" : "reviewHelp");
  byId("edit-status").textContent = streaming || (ready && state.copy_only) ? help : "";
  byId("review-help").textContent = help;
  const actionLabel = text(state.copy_only ? "copySuggestion" : "apply");
  clipboardAction.hidden = !state.clipboard || state.display_only;
  clipboardAction.textContent = state.clipboard ? actionLabel : "";
  apply.setAttribute("aria-label", actionLabel);
  apply.setAttribute("title", `${actionLabel} (Enter)`);
  apply.hidden = Boolean(state.display_only) || (!showText && (state.clipboard || !["refining", "failed", "applying"].includes(state.phase)));
  const phaseMessages = { refining: "refining", failed: "refinementFailed", applying: "applying" };
  const status = byId("review-status");
  status.hidden = showText;
  status.textContent = showText ? "" : text(state.message_key ?? phaseMessages[state.phase]) || state.message || "";
  if (!showText && state.document_number) status.textContent = `#${state.document_number} · ${status.textContent}`;
  updateEditor();
  if (canDecide(state.phase)) editor.focus({ preventScroll: true });
}

async function finishReview() {
  if (pending || state.display_only || !canDecide(state.phase) || !state.id || !editor.value.trim()) return;
  const id = state.id;
  pending = true; updateEditor();
  try {
    if (state.copy_only) {
      try {
        if (state.native_clipboard) {
          if (!await api.decide(id, "copy", editor.value)) throw new Error("Copy failed");
        } else {
          await navigator.clipboard.writeText(editor.value);
        }
      } catch {
        if (state.id === id) {
          editor.focus({ preventScroll: true });
          editor.select();
          byId("edit-status").textContent = text(state.platform === "macos" ? "copySelectionMac" : "copySelection");
        }
        return;
      }
      if (!state.native_clipboard && state.id === id) await api.decide(id, "keep");
    } else {
      await api.decide(id, "apply", editedSinceRender ? editor.value : undefined);
    }
  } finally {
    if (state.id === id) { pending = false; updateEditor(); }
  }
}

apply.addEventListener("click", () => void finishReview());
function dragReview(event) {
  if (reviewDrag.hidden || event.button !== 0) return;
  event.preventDefault();
  void api.drag(state.id).catch(() => {});
}
reviewDrag.addEventListener("mousedown", dragReview);
byId("review-status").addEventListener("mousedown", event => {
  if (state.phase === "refining" && !showsText(state)) dragReview(event);
});
byId("guide-drag").addEventListener("mousedown", (event) => {
  if (state.phase !== "welcome" || event.button !== 0) return;
  event.preventDefault();
  void api.drag().catch(() => {});
});
byId("guide-close").addEventListener("click", () => void api.dismiss());
guideNext.addEventListener("click", () => showGuidePage(false, true));
guideBack.addEventListener("click", () => showGuidePage(true, true));
guideDone.addEventListener("click", () => void api.dismiss());
window.addEventListener("blur", () => { enterReviewId = undefined; });
document.addEventListener("keydown", (event) => {
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === "Escape") {
    enterReviewId = undefined;
    event.preventDefault();
    void api.dismiss();
  }
  if (event.key === "Enter" && !event.shiftKey && !event.altKey && canDecide(state.phase)) {
    event.preventDefault();
    if (!event.repeat && !apply.disabled) enterReviewId = state.id;
  }
});
document.addEventListener("keyup", (event) => {
  if (event.key !== "Enter") return;
  const id = enterReviewId;
  enterReviewId = undefined;
  if (id === undefined || id !== state.id || event.isComposing || event.keyCode === 229) return;
  // Wait for release so a held Enter cannot repeat into the original input when the review closes.
  event.preventDefault();
  void finishReview();
});
api.onState(render);
api.onWorkArea(({ id, max_height }) => {
  if (showsText(state) && state.id === id) review.style.maxHeight = `${max_height}px`;
});
void api.state().then(render);

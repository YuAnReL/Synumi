"use strict";

(() => {
  const samples = {
    grammar: {
      original: "I want the refiner shows a card above chat box. User can choose send the refined sentence or keep original.",
      refined: "I want the refiner to show a card above the chat box. The user can choose to send the refined sentence or keep the original.",
    },
    unchanged: { original: "Can you explain how this works?", refined: "Can you explain how this works?" },
    error: { original: "Please help me improve this sentence.", error: true },
  };
  const get = (id) => document.getElementById(id);
  const draft = get("draft");
  const card = get("review-card");
  const example = get("example");
  let pending = null;
  let nextId = 0;

  function resizeDraft() {
    draft.style.height = "auto";
    draft.style.height = Math.min(draft.scrollHeight, 160) + "px";
    get("review-button").disabled = Boolean(pending) || !draft.value.trim();
  }

  function reset() {
    if (pending) clearTimeout(pending.timer);
    pending = null;
    card.hidden = true;
    draft.readOnly = false;
    example.disabled = false;
    get("composer-status").textContent = "Enter to review · Shift+Enter for a new line";
    resizeDraft();
  }

  function keepEditing() {
    reset();
    draft.focus();
  }

  function decide(version) {
    if (!pending || pending.status === "refining" || (version === "refined" && pending.status === "error")) return;
    const text = version === "refined" ? pending.refined : pending.original;
    const message = document.createElement("article");
    message.className = "message";
    const content = document.createElement("pre");
    const span = document.createElement("span");
    span.textContent = text;
    content.append(span);
    const label = document.createElement("p");
    label.className = "message-label";
    label.textContent = `Preview: ${version} version selected`;
    message.append(content, label);
    get("messages").append(message);
    get("empty-state").hidden = true;
    draft.value = "";
    reset();
    draft.focus();
    message.scrollIntoView({ block: "nearest", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  }

  function review() {
    if (pending || !draft.value.trim()) return;
    const original = draft.value;
    const sample = Object.values(samples).find((value) => value.original === original);
    const request = { id: ++nextId, original, refined: sample?.refined ?? original, status: "refining" };
    pending = request;
    draft.readOnly = true;
    example.disabled = true;
    get("review-button").disabled = true;
    card.dataset.state = "refining";
    get("review-title").textContent = "Refining your message";
    get("review-status").textContent = "Checking the wording…";
    get("refined-text").hidden = true;
    get("original-details").hidden = true;
    get("original-details").open = false;
    get("send-refined").hidden = true;
    get("send-original").hidden = true;
    get("composer-status").textContent = "Your message is waiting for review";
    card.hidden = false;
    request.timer = setTimeout(() => {
      if (pending?.id !== request.id) return;
      request.status = sample?.error ? "error" : "ready";
      card.dataset.state = request.status;
      get("review-title").textContent = sample?.error ? "Refinement unavailable" : "Refined message";
      get("review-status").textContent = sample?.error ? "You can send your original message or keep editing." : !sample ? "Custom text stays unchanged in this preview." : request.refined === original ? "Your message already reads clearly." : "Check that the wording still says what you mean.";
      get("refined-content").textContent = sample?.error ? original : request.refined;
      get("original-content").textContent = original;
      get("refined-text").hidden = false;
      get("original-details").hidden = Boolean(sample?.error) || request.refined === original;
      get("send-refined").hidden = Boolean(sample?.error) || request.refined === original;
      get("send-original").hidden = false;
      get("composer-status").textContent = "Choose a version above · Esc to keep editing";
      // Focus the card itself rather than a sending button. A second Enter
      // must never select a version accidentally.
      get("refined-text").focus({ preventScroll: true });
    }, 650);
  }

  function chooseExample() {
    reset();
    draft.value = samples[example.value].original;
    resizeDraft();
    draft.focus();
  }

  get("composer").addEventListener("submit", (event) => { event.preventDefault(); review(); });
  draft.addEventListener("input", resizeDraft);
  draft.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      review();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && pending) { event.preventDefault(); keepEditing(); }
  });
  example.addEventListener("change", chooseExample);
  get("close-review").addEventListener("click", keepEditing);
  get("keep-editing").addEventListener("click", keepEditing);
  get("send-original").addEventListener("click", () => decide("original"));
  get("send-refined").addEventListener("click", () => decide("refined"));
  chooseExample();
})();

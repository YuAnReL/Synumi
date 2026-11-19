"use strict";

// Present the same renderer API. Only the review commands exist in this host.
(() => {
  const { core: { invoke }, event: { listen } } = window.__TAURI__;
  let listener;
  let updates = Promise.resolve();
  const subscription = listen("review-changed", () => {
    updates = updates.then(() => invoke("review_state")).then((state) => listener?.(state)).catch(() => {});
  });
  const unavailable = async () => ({ ok: false, message: "Configure this preview before launch." });
  window.companion = Object.freeze({
    state: () => subscription.then(() => invoke("review_state")),
    decide: (id, action, text) => invoke("review_decision", { id, action, text }),
    edit: (id, text) => invoke("review_edit", { id, text }),
    dismiss: () => invoke("review_dismiss"),
    settings: unavailable, save: unavailable, startup: unavailable, model: unavailable,
    check: unavailable, provider: unavailable, account: unavailable,
    onState: (callback) => {
      listener = callback;
      return () => { listener = undefined; void subscription.then((unlisten) => unlisten()); };
    },
  });
})();

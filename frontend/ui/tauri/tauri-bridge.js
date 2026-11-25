"use strict";

// Keep review commands and notifications scoped to the review window.
(() => {
  const { core: { invoke }, event: { listen } } = window.__TAURI__;
  let listener, workAreaListener;
  let updates = Promise.resolve();
  const subscription = listen("review-changed", () => {
    updates = updates.then(() => invoke("review_state")).then((state) => listener?.(state)).catch(() => {});
  });
  const workAreaSubscription = listen("review-work-area-changed", ({ payload }) => workAreaListener?.(payload));
  window.companion = Object.freeze({
    state: () => Promise.all([subscription, workAreaSubscription]).then(() => invoke("review_state")),
    decide: (id, action, text) => invoke("review_decision", { id, action, text }),
    edit: (id, text) => invoke("review_edit", { id, text }),
    resize: (id, height) => invoke("review_resize", { id, height }),
    dismiss: () => invoke("review_dismiss"),
    drag: (id) => invoke("popup_drag", { id }),
    onState: (callback) => {
      listener = callback;
      return () => { listener = undefined; void subscription.then((unlisten) => unlisten()); };
    },
    onWorkArea: (callback) => {
      workAreaListener = callback;
      return () => { workAreaListener = undefined; void workAreaSubscription.then((unlisten) => unlisten()); };
    },
  });
})();

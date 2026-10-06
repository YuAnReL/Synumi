"use strict";

async function showReview(window, payload, clipboard) {
  const refinement = payload.refinement;
  const ready = refinement?.status === "success" && typeof refinement.refined_text === "string";
  const send = { title: refinement ? "Send original" : "Send to Codex" };
  const direct = payload.delivery_mode === "direct";
  const copy = { title: direct ? "Send refined" : "Copy refined text" };
  const cancel = { title: "Don't send", isCloseAffordance: true };
  const detail = ready
    ? `Original:\n${refinement.original_text}\n\nRefined:\n${refinement.refined_text}\n\n${direct ? "Send refined submits the revised text directly to Codex." : "Copy refined text blocks this submission. Paste the revision into Codex and submit again."}`
    : refinement
      ? `Refinement unavailable: ${refinement.error}\n\nOriginal:\n${refinement.original_text}`
      : payload.prompt;
  const choice = await window.showInformationMessage(
    ready ? "Review your refined message" : "Review your message before Codex continues",
    { modal: true, detail },
    send,
    ...(ready ? [copy] : []),
    cancel,
  );
  if (ready && choice === copy) {
    if (direct) return "replace";
    await clipboard.writeText(refinement.refined_text);
    return "copy";
  }
  return choice === send ? "send" : "cancel";
}

module.exports = { showReview };

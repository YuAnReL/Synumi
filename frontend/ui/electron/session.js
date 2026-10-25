"use strict";

const { randomUUID } = require("node:crypto");
const { MAX_BYTES, failureMessage } = require("./backend-client");

const messages = {
  unsupported_platform: "Input access currently supports Windows. Other operating systems are still being developed.",
  composer_unavailable: "Could not access the focused input. Your draft has not been updated. Try the shortcut again.",
  stale_draft: "The draft, input context, or active application changed. Review the current input again.",
  expired: "This review expired. Review the current input again.",
  application_unknown: "Could not confirm the update. Check the original input before continuing. Word Refiner did not send it.",
  refinement_unavailable: "Could not refine this draft. Check the backend and model settings, then try again.",
  verification_unavailable: "Could not check the original input. Word Refiner has not updated it. Focus it and try the shortcut again.",
};

const composerMessages = {
  vscode_not_foreground: "Windows did not report VS Code as the active window. Return to the original input and try the shortcut again.",
  input_not_focused: "Windows could not confirm keyboard focus in the input. Click inside the draft, then try the shortcut again.",
  foreground_changed: "The active window changed while the input was being checked. Return to the draft and try again.",
  composer_not_found: "Could not uniquely identify a Codex input in the active VS Code window. Check the Codex view and try again.",
  unsupported_context: "Could not verify this Codex conversation layout. This view may not be supported by the current connector.",
  unsupported_composer: "This input does not provide the editing access Word Refiner needs. Your draft has not been updated.",
  accessibility_unavailable: "Windows accessibility could not read the input. Your draft has not been updated. Try again.",
  accessibility_timeout: "Windows accessibility took too long to check the input. Your draft has not been updated. Try again.",
  empty_draft: "Windows reported an empty input. Type a draft, then try the shortcut again.",
  draft_too_large: "The draft exceeds the 128 KiB refinement limit. Shorten it, then try again.",
  bounds_unavailable: "Windows could not locate the input on screen. Make the input visible, then try again.",
  protected_input: "Password and protected fields cannot be refined. Focus an ordinary text input and try again.",
  read_only_input: "This input is read-only. Focus an editable text input and try again.",
  unsupported_input: "This control does not expose supported text editing access. Focus another input and try again.",
  incomplete_input: "Windows did not expose the complete input text. Shorten it or use another input before refining.",
  context_too_large: "This input's surrounding view is too complex to verify safely. Try a simpler input or view.",
  own_window: "Focus a text input in another application, then press the refinement shortcut.",
};

const staleMessages = {
  window_changed: "The original application window closed or changed. Review the current input again.",
  foreground_changed: "Another window became active. Return to the original input and review it again.",
  companion_changed: "The review window changed. Return to the original input and review it again.",
  destination_changed: "The original input or conversation changed. Review the current input again.",
  text_changed: "The text in the original input changed. Review the current draft again.",
  context_changed: "The input context, conversation, attachments, or settings changed. Review the current input again.",
  focus_denied: "Could not return focus to the original input. Focus it and review the draft again.",
};

class CompanionSession {
  constructor({ composer, refine, publish, companion = () => undefined, interval = 2000, timeout = 300000 }) {
    Object.assign(this, { composer, refine, publish, companion, interval, timeout });
    this.active = null;
  }

  emit(job, phase, extra = {}) {
    job.phase = phase;
    job.view = { id: job.id, phase, ...(job.snapshot?.bounds ? { bounds: job.snapshot.bounds } : {}), ...extra };
    if (!job.suspended) this.publish(job.view);
  }

  suspend(job) {
    if (this.active !== job) return;
    job.visibilityEpoch = (job.visibilityEpoch || 0) + 1;
    if (job.suspended) return;
    job.suspended = true;
    // Clear the renderer while the private session retains the pending result.
    this.publish({ id: job.id, phase: "suspended" });
  }

  async check(job, signal = job.watchAbort.signal) {
    if (this.active !== job || !job.snapshot || signal.aborted) return false;
    const epoch = job.visibilityEpoch;
    try { await this.composer.verify(job.snapshot, signal, this.companion()); }
    catch (error) {
      if (!signal.aborted && this.active === job) {
        if (error.message === "stale_draft" && error.reason === "foreground_changed") this.suspend(job);
        else this.finish(job, error.message === "stale_draft" ? "stale_draft" : "verification_unavailable", error.reason);
      }
      return false;
    }
    if (signal.aborted || this.active !== job || epoch !== job.visibilityEpoch) return false;
    if (job.suspended) {
      job.suspended = false;
      if (job.view) this.publish(job.view);
    }
    return true;
  }

  async start() {
    if (this.active) return false;
    const job = { id: randomUUID(), abort: new AbortController(), watchAbort: new AbortController(), phase: "capturing", visibilityEpoch: 0 };
    this.active = job;
    try {
      // Capture BEFORE opening the floating card, while the native input owns focus.
      const { snapshot } = await this.composer.capture(undefined, job.abort.signal, this.companion());
      if (job.abort.signal.aborted) return false;
      if (!snapshot || typeof snapshot.text !== "string") throw new Error("composer_unavailable");
      if (!snapshot.text.trim() || Buffer.byteLength(snapshot.text) > MAX_BYTES) {
        const error = new Error("composer_unavailable");
        error.reason = !snapshot.text.trim() ? "empty_draft" : "draft_too_large";
        throw error;
      }
      job.snapshot = snapshot;
      job.timer = setTimeout(() => this.finish(job, "expired"), this.timeout);
      this.emit(job, "refining", { original: snapshot.text, bounds: snapshot.bounds });
      job.monitor = this.watch(job);
      if (this.composer.waitForForeground) job.foregroundMonitor = this.watchForeground(job);
      let result;
      try { result = await this.refine(snapshot.text, job.abort.signal); }
      catch (error) { if (job.abort.signal.aborted) return false;
        result = { status: "error", reason: error.message === "invalid_refinement" ? "invalid_model_output" : undefined }; }
      if (this.active !== job || job.abort.signal.aborted) return false;
      // A fast response must not reopen the card over an unrelated application.
      await this.check(job, job.abort.signal);
      if (this.active !== job || job.abort.signal.aborted) return false;
      if (result.status !== "success") {
        this.emit(job, "failed", { original: snapshot.text,
          message: failureMessage(result.reason) || messages.refinement_unavailable });
      } else {
        if (typeof result.refined_text !== "string" || !result.refined_text.trim() ||
            Buffer.byteLength(result.refined_text) > MAX_BYTES) throw new Error("refinement_unavailable");
        job.refined = result.refined_text;
        this.emit(job, "ready", { original: snapshot.text, refined: job.refined,
          unchanged: snapshot.text === job.refined });
      }
      return true;
    } catch (error) {
      if (this.active === job) this.finish(job, Object.hasOwn(messages, error.message) ? error.message : "composer_unavailable", error.reason);
      return false;
    }
  }

  edit(id, text) {
    const job = this.active;
    if (!job || job.id !== id || job.phase !== "ready" || typeof text !== "string" || Buffer.byteLength(text) > MAX_BYTES) return false;
    // Editing is not approval. Accept late input events while hidden so a
    // window switch cannot lose the user's last keystrokes.
    job.refined = text;
    job.view = { ...job.view, refined: text, unchanged: text === job.snapshot.text };
    return true;
  }

  async decide(id, action, text) {
    const job = this.active;
    if (!job || job.id !== id || job.phase === "applying" || !["apply", "keep", "cancel"].includes(action)) return false;
    if (action !== "apply") { this.finish(job, action); return true; }
    if (job.phase !== "ready" || job.suspended) return false;
    const replacement = text === undefined ? job.refined : text;
    if (typeof replacement !== "string" || !replacement.trim() || Buffer.byteLength(replacement) > MAX_BYTES) return false;
    // Consume this decision before awaiting anything. Stop expiry/polling so an
    // in-progress write cannot be cancelled and mistaken for a failed no-op.
    clearTimeout(job.timer); job.watchAbort.abort();
    this.emit(job, "applying");
    let writing = false;
    try {
      await Promise.all([job.monitor, job.foregroundMonitor]);
      if (this.active !== job || job.abort.signal.aborted) return false;
      await this.composer.verify(job.snapshot, job.abort.signal, this.companion());
      writing = true;
      const response = await this.composer.apply(job.snapshot, replacement, job.abort.signal, this.companion());
      if (response.applied !== true || response.submitted !== false) throw new Error("application_unknown");
      this.finish(job, "applied");
      return true;
    } catch (error) {
      const reason = writing && !["stale_draft", "composer_unavailable"].includes(error.message)
        ? "application_unknown" : error.message === "stale_draft" ? "stale_draft" : "composer_unavailable";
      this.finish(job, reason, error.reason);
      return false;
    }
  }

  cancel() {
    const job = this.active;
    if (!job || job.phase === "applying") return false;
    this.finish(job, "cancel"); return true;
  }

  finish(job, reason, detail, silent = job.suspended) {
    if (this.active !== job) return;
    clearTimeout(job.timer); job.watchAbort.abort(); job.abort.abort();
    this.active = null;
    job.suspended = false;
    // Terminal states contain no captured or refined text.
    const details = reason === "stale_draft" ? staleMessages : reason === "composer_unavailable" ? composerMessages : {};
    this.emit(job, reason, { silent: Boolean(silent), message: Object.hasOwn(details, detail) ? details[detail]
      : Object.hasOwn(messages, reason) ? messages[reason] : "" });
    job.snapshot = null; job.refined = null; job.view = null;
  }

  async watch(job) {
    const signal = job.watchAbort.signal;
    while (!signal.aborted) {
      await new Promise((resolve) => {
        const wake = () => { clearTimeout(timer); signal.removeEventListener("abort", wake); resolve(); };
        const timer = setTimeout(wake, this.interval);
        signal.addEventListener("abort", wake, { once: true });
        if (signal.aborted) wake();
      });
      if (signal.aborted) return;
      if (job.suspended && job.foreground === "away") continue;
      await this.check(job, signal);
    }
  }

  async watchForeground(job) {
    const signal = job.watchAbort.signal;
    let previous = "target";
    while (!signal.aborted) {
      try {
        const foreground = await this.composer.waitForForeground(job.snapshot, previous, signal, this.companion());
        if (signal.aborted || this.active !== job) return;
        previous = foreground;
        job.foreground = foreground;
        if (foreground === "away") this.suspend(job);
        else if (job.suspended) await this.check(job, signal);
      } catch (error) {
        if (!signal.aborted && this.active === job) this.finish(job,
          error.message === "stale_draft" ? "stale_draft" : "verification_unavailable", error.reason, true);
        return;
      }
    }
  }
}

module.exports = { CompanionSession };

"use strict";

// The native host owns the microphone and the attachment. Playback stays in
// this window. A late reply cannot replace a new take or reopen a closed view.
window.createRecorder = function (container, invoke, { onBusy, onRecorded, startLabel, startIcon } = {}) {
  const { text } = window.synumiLocale;
  const row = document.createElement("div");
  row.className = "audio-recorder";
  const label = document.createElement("span");
  label.className = "recording-time";
  const message = document.createElement("span");
  message.setAttribute("role", "status");
  function button(key, click) {
    const node = document.createElement("button");
    node.type = "button";
    node.className = "secondary";
    node.textContent = text(key);
    node.addEventListener("click", click);
    row.append(node);
    return node;
  }
  const record = button("recordingStart", () => void (take ? finish(take) : start()));
  const cancel = button("recordingCancel", () => discard());
  const play = button("recordingPlay", () => void preview());
  row.append(label, message);
  container.append(row);
  let take = null, clip = null, player = null, disabled = false, disposed = false;

  function time(ms) {
    const seconds = Math.floor(ms / 1000);
    return Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
  }
  function draw() {
    record.textContent = take ? text("recordingStop") : clip ? text("recordingAgain") : startLabel || text("recordingStart");
    if (!take && startIcon) record.append(startIcon);
    record.disabled = take ? !take.ready || Boolean(take.stopping) : disabled;
    record.setAttribute("aria-pressed", String(Boolean(take)));
    cancel.hidden = !take;
    cancel.disabled = Boolean(take?.stopping);
    play.hidden = !clip || Boolean(take);
    play.disabled = disabled;
    play.textContent = text(player ? "recordingStopPlay" : "recordingPlay");
    label.textContent = take ? (take.ready ? time(take.elapsed_ms) + " / " + time(take.limit_ms) : text("recordingStarting"))
      : clip ? time(Math.max(1000, clip.elapsed_ms)) : "";
  }
  function silence() {
    const previous = player;
    player = null;
    if (previous) void previous.close().catch(() => {});
  }
  async function preview() {
    if (player) { silence(); draw(); return; }
    if (!clip || take || disabled) return;
    let context;
    try {
      context = player = new window.AudioContext();
      message.textContent = "";
      draw();
      const encoded = atob(clip.audio);
      const bytes = new Uint8Array(encoded.length);
      for (let i = 0; i < bytes.length; i++) bytes[i] = encoded.charCodeAt(i);
      const buffer = await context.decodeAudioData(bytes.buffer);
      if (player !== context) return;
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.onended = () => { if (player === context) { silence(); draw(); } };
      source.start();
    } catch {
      if (context && context !== player) return;
      silence();
      message.textContent = text("recordingPlaybackFailed");
      draw();
    }
  }
  function release() {
    clearInterval(take.timer);
    take = null;
    onBusy?.(false);
    draw();
  }
  function discard() {
    if (!take) return;
    const { id } = take;
    release();
    if (id) void invoke({ op: "cancel", id }).catch(() => {});
  }
  function fail(current, error) {
    if (take !== current) return;
    discard();
    message.textContent = text(String(error)) || text("recordingUnavailable");
  }
  async function refresh(current) {
    if (current !== take || current.polling || current.stopping) return;
    current.polling = true;
    try {
      const result = await invoke({ op: "status", id: current.id });
      if (take !== current || current.stopping) return;
      Object.assign(current, result);
      draw();
      if (result.done && document.hasFocus()) await finish(current);
    } catch (error) {
      if (!current.stopping) fail(current, error);
    } finally { current.polling = false; }
  }
  async function start() {
    if (disabled || disposed) return;
    silence();
    message.textContent = "";
    const current = take = {};
    onBusy?.(true);
    draw();
    try {
      const { id } = await invoke({ op: "start" });
      if (take !== current) { await invoke({ op: "cancel", id }); return; }
      current.id = id;
      current.timer = setInterval(() => void refresh(current), 300);
      await refresh(current);
    } catch (error) { fail(current, error); }
  }
  async function finish(current) {
    if (!current.ready || current.stopping) return;
    current.stopping = true;
    draw();
    try {
      const result = await invoke({ op: "stop", id: current.id });
      if (take !== current) return;
      onRecorded?.(result);
      clip = result;
      release();
    } catch (error) { fail(current, error); }
  }
  draw();
  return {
    cancelTake() { if (!take) return false; if (!take.stopping) discard(); return true; },
    restore(saved) { silence(); clip = saved; draw(); },
    disable(value) { disabled = value; if (value) silence(); draw(); },
    clear() { silence(); clip = null; message.textContent = ""; draw(); },
    reset() { discard(); this.clear(); },
    dispose() { disposed = true; discard(); silence(); clip = null; }
  };
};

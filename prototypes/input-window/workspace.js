"use strict";

const byId = id => document.getElementById(id);
const workspace = byId("workspace");
const files = byId("files");
const picker = byId("picker");
const draft = byId("draft");
const run = byId("run");
const demo = byId("demo");
const record = byId("record");
const ghost = document.querySelector(".drag-ghost");
const classes = workspace.classList;
const demoText = "结合这些资料，帮我整理一份会议纪要。";
let recording = null;
let demoStart, demoDrop, leaveTimer;
let sampleText = false;

function update() {
  const filled = files.childElementCount > 0;
  classes.toggle("filled", filled);
  byId("choose").hidden = filled;
  byId("tray").hidden = !filled;
  run.disabled = recording !== null || (!filled && !draft.value.trim());
  byId("notice").textContent = "";
  demo.querySelector("span").textContent = !ghost.hidden ? "停止演示"
    : files.querySelector(".sample") || sampleText ? "移除示例" : "演示拖放";
}

function fitText() {
  draft.style.height = "auto";
  draft.style.height = draft.scrollHeight + "px";
  update();
}
draft.oninput = () => {
  sampleText = false;
  fitText();
};
window.addEventListener("resize", fitText);

function fileIcon(name) {
  const ext = name.split(".").pop().toLowerCase();
  if (["doc", "docx", "rtf"].includes(ext)) return "word";
  if (["xls", "xlsx", "csv"].includes(ext)) return "excel";
  if (["mp3", "m4a", "aac", "wav", "flac", "ogg", "webm"].includes(ext)) return "sound";
  if (["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp"].includes(ext)) return "photo";
  return "sheet";
}

function glyph(name) {
  const ns = "http://www.w3.org/2000/svg";
  const icon = document.createElementNS(ns, "svg");
  const use = document.createElementNS(ns, "use");
  icon.setAttribute("aria-hidden", "true");
  use.setAttribute("href", "#" + name);
  icon.append(use);
  return icon;
}

function appendFile(file, sample) {
  const tile = document.createElement("li");
  tile.className = sample ? "file sample" : "file";
  const label = document.createElement("span");
  label.className = "filename";
  label.textContent = file.name;
  tile.title = file.name;
  const kind = fileIcon(file.name);
  let icon = glyph(kind);
  let url;
  if (kind === "photo" && file instanceof File && /^image\/(png|jpeg|webp|gif|avif|bmp)$/.test(file.type)) {
    const preview = new Image();
    preview.alt = "";
    preview.draggable = false;
    url = URL.createObjectURL(file);
    preview.onerror = () => preview.replaceWith(glyph(kind));
    preview.src = url;
    icon = preview;
  }
  const remove = document.createElement("button");
  remove.className = "remove";
  remove.type = "button";
  remove.setAttribute("aria-label", "移除 " + file.name);
  remove.textContent = "×";
  remove.onclick = () => {
    const next = tile.nextElementSibling || tile.previousElementSibling;
    if (url) URL.revokeObjectURL(url);
    tile.remove();
    update();
    (next?.querySelector("button") || draft).focus();
  };
  tile.append(icon, label, remove);
  files.append(tile);
}

function addFiles(items, sample = false) {
  stopDemo();
  for (const item of items) appendFile(item, sample);
  update();
  files.scrollLeft = files.scrollWidth;
}
byId("choose").onclick = byId("more").onclick = () => picker.click();
picker.onchange = () => {
  addFiles(picker.files);
  picker.value = "";
};
document.addEventListener("paste", event => {
  if (!event.clipboardData?.files.length) return;
  event.preventDefault();
  addFiles(event.clipboardData.files);
});

// Use the whole preview surface as the approach area. Crossing child boundaries
// must not collapse the shelf. Text drags keep the browser's normal behavior.
function hover(event) {
  if (!event.dataTransfer.types.includes("Files")) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = "copy";
  clearTimeout(leaveTimer);
  if (!ghost.hidden) stopDemo();
  classes.add("dragging");
}
function leave() {
  clearTimeout(leaveTimer);
  classes.remove("dragging");
}
document.addEventListener("dragenter", hover);
document.addEventListener("dragover", hover);
document.addEventListener("dragleave", event => {
  if (!event.relatedTarget && ghost.hidden) {
    clearTimeout(leaveTimer);
    leaveTimer = setTimeout(leave, 65);
  }
});
document.addEventListener("drop", event => {
  if (!event.dataTransfer.types.includes("Files")) return;
  event.preventDefault();
  leave();
  const items = [...event.dataTransfer.items].filter(item => item.kind === "file");
  const dropped = items.length ? items.filter(item => !item.webkitGetAsEntry?.()?.isDirectory)
    .map(item => item.getAsFile()).filter(Boolean) : event.dataTransfer.files;
  addFiles(dropped);
  if (dropped.length < items.length) byId("notice").textContent = "请拖入单个或多个文件，暂不支持文件夹。";
});

// Demonstrate the same transitions without accessing the user's devices.
function stopDemo() {
  clearTimeout(demoStart);
  clearTimeout(demoDrop);
  ghost.hidden = true;
  leave();
  update();
}
demo.onclick = () => {
  if (!ghost.hidden) return stopDemo();
  const samples = files.querySelectorAll(".sample");
  if (samples.length || sampleText) {
    samples.forEach(tile => tile.remove());
    if (sampleText) draft.value = "";
    sampleText = false;
    fitText();
    return;
  }
  ghost.hidden = false;
  update();
  demoStart = setTimeout(() => classes.add("dragging"), 380);
  demoDrop = setTimeout(() => {
    addFiles(["报告.docx", "预算.xlsx", "录音.m4a", "截图.png"].map(name => ({ name })), true);
    if (!draft.value && !files.querySelector(".file:not(.sample)")) {
      sampleText = true;
      draft.value = demoText;
      fitText();
    }
  }, 1800);
};

let captures = 0, takes = 0;
byId("capture").onclick = () => addFiles([{ name: "截图 " + ++captures + ".png" }]);
function finishRecording(keep) {
  clearInterval(recording);
  recording = null;
  record.setAttribute("aria-pressed", "false");
  record.querySelector("span").textContent = "录音";
  byId("cancel").hidden = true;
  if (keep) addFiles([{ name: "录音 " + ++takes + ".m4a" }]);
  update();
}
record.onclick = () => {
  if (recording !== null) return finishRecording(true);
  stopDemo();
  const start = Date.now();
  function tick() {
    const seconds = Math.floor((Date.now() - start) / 1000);
    if (seconds >= 120) return finishRecording(true);
    record.querySelector("span").textContent = "停止 " + Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
  }
  record.setAttribute("aria-pressed", "true");
  byId("cancel").hidden = false;
  recording = setInterval(tick, 250);
  tick();
  update();
};
byId("cancel").onclick = () => {
  finishRecording(false);
  record.focus();
};
run.onclick = () => {
  byId("notice").textContent = "已模拟运行 · 附件 " + files.childElementCount + " 个 · 未发送任何内容";
};
document.addEventListener("keydown", event => {
  if (event.key === "Escape") {
    stopDemo();
    if (recording !== null) finishRecording(false);
  }
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter" && !event.isComposing) {
    event.preventDefault();
    run.click();
  }
  if (event.key === "Delete" && event.target.matches(".remove")) event.target.click();
});
function theme(dark) {
  document.documentElement.classList.toggle("dark", dark);
  byId("theme").textContent = dark ? "切换亮色" : "切换深色";
}
byId("theme").onclick = () => theme(!document.documentElement.classList.contains("dark"));
theme(matchMedia("(prefers-color-scheme: dark)").matches);
fitText();

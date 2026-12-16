"use strict";

const $ = id => document.getElementById(id);
const workspace = $("workspace");
const buttons = [...document.querySelectorAll("[data-view]")];
const sample = { text: $("draft").defaultValue, files: ["评审记录.docx", "项目排期.xlsx"] };
const media = { shot: "评审截图.png", record: "会议录音.m4a" };
const stages = ["正在整理输入资料", "正在提取会议要点", "正在生成纪要和任务清单"];
let files = [], phase = "input", last = null, pending = null, output = "";
let slow = false, recording = false, editing = false, wide = false;
let frame, noteTimer, copyTimer, transition;

function icon(symbol, className = "icon") {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  const use = document.createElementNS(ns, "use");
  use.setAttribute("href", "#" + symbol);
  svg.setAttribute("class", className);
  svg.setAttribute("aria-hidden", "true");
  svg.append(use);
  return svg;
}

function art(name) {
  if (/\.docx?$/i.test(name)) return icon("word", "art");
  if (/\.xlsx?$/i.test(name)) return icon("excel", "art");
  if (/\.(mp3|wav|m4a)$/i.test(name)) return icon("mic", "art icon small");
  if (/\.(png|jpe?g)$/i.test(name)) return icon("capture", "art icon small");
  return icon("file", "art");
}

function tile(name, save) {
  const item = document.createElement(save ? "button" : "div");
  item.className = "file";
  item.title = (save ? "保存 " : "") + name;
  const label = document.createElement("span");
  label.textContent = name;
  item.append(art(name), label);
  if (save) item.onclick = save;
  return item;
}

function snapshot() {
  return { text: $("draft").value, files: [...files] };
}
function changed() {
  return last && (last.text !== $("draft").value || files.length !== last.files.length ||
    files.some((file, i) => file !== last.files[i]));
}
function sync() {
  const dirty = changed();
  const valid = files.length > 0 || !!$("draft").value.trim();
  $("run").disabled = !valid || recording;
  $("rerun").disabled = !valid || recording || phase === "running";
  $("revert").hidden = !dirty || phase !== "compare";
  $("originTitle").textContent = dirty && !pending ? "已修改输入" : "原始输入";
  $("summary").textContent = $("draft").value.trim() || files.join("、");
  $("summary").title = $("summary").textContent;
  $("draft").style.height = "";
  if (phase === "input" || phase === "compare") {
    const draft = $("draft");
    if (draft.scrollHeight > draft.clientHeight) draft.style.height = draft.scrollHeight + "px";
  }
}
function drawFiles() {
  $("files").replaceChildren(...files.map((name, i) => {
    const item = tile(name);
    const remove = document.createElement("button");
    remove.className = "remove";
    remove.title = "移除 " + name;
    remove.setAttribute("aria-label", remove.title);
    remove.append(icon("close"));
    remove.onclick = () => { files.splice(i, 1); drawFiles(); };
    item.append(remove);
    return item;
  }));
  $("shelf").classList.toggle("empty", files.length === 0);
  $("minis").replaceChildren(...files.slice(0, 3).map(art));
  if (files.length > 3) $("minis").append("+" + (files.length - 3));
  sync();
}
function load(source) {
  files = [...source.files];
  $("draft").value = source.text;
  drawFiles();
}
function add(names) {
  if (names.length + files.length > 8) return notice("最多可添加 8 份附件");
  files.push(...names);
  drawFiles();
  $("files").scrollLeft = $("files").scrollWidth;
}
function hint() {
  clearTimeout(noteTimer);
  const target = $("hint");
  const shortcut = value => {
    const key = document.createElement("kbd");
    key.textContent = value;
    return key;
  };
  if (phase === "input") {
    target.replaceChildren("点击风筝运行，或按 ", shortcut(/Mac/.test(navigator.platform) ? "⌘" : "Ctrl"), " + ", shortcut("Enter"));
  } else if (phase === "running") {
    target.textContent = last ? "新结果生成前，保留上一次输出" : "输入已保留，随时可以停止";
  } else if (phase === "compare") {
    target.textContent = "修改上方输入后重新运行，或点击顶部收起";
  } else {
    target.textContent = changed() ? "输入已修改，当前显示上一次结果" : "点击上方「原始输入」，对照或修改内容";
  }
}
function notice(text) {
  clearTimeout(noteTimer);
  $("hint").textContent = text;
  noteTimer = setTimeout(hint, 2350);
}
function fold(id, show, interactive = show) {
  $(id).classList.toggle("open", show);
  $(id).inert = !interactive;
}
function show(next) {
  // Match the source shelf to the small tab, and keep the main card in place
  // while its contents change. Re-runs leave the old result mounted below it.
  const morph = (phase === "input" && next === "running" && !last) ||
    (phase === "running" && !$("result").classList.contains("open") && ["input", "output"].includes(next));
  if (transition) {
    transition.skipTransition();
    transition = null;
    document.documentElement.classList.remove("morph");
  }
  if (!morph || !document.startViewTransition || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    render(next);
    return;
  }
  document.documentElement.classList.add("morph");
  const animation = document.startViewTransition(() => {
    if (transition === animation) render(next);
  });
  transition = animation;
  animation.finished.finally(() => {
    if (transition !== animation) return;
    transition = null;
    document.documentElement.classList.remove("morph");
  });
}
function render(next) {
  const compare = next === "compare", busy = next === "running";
  phase = workspace.dataset.phase = next;
  workspace.classList.remove("dragging");
  fold("origin", next !== "input", !busy);
  fold("source", next === "input" || compare);
  fold("progress", busy);
  fold("result", compare || next === "output" || (busy && !!last), !busy);
  $("recall").setAttribute("aria-expanded", compare);
  $("restore").textContent = compare ? "收起" : busy ? "已保留" : "查看";
  $("run").querySelector("span").textContent = compare ? "重新运行" : "运行";
  $("rerun").hidden = compare;
  for (const button of buttons) {
    if (button.dataset.view === phase) button.setAttribute("aria-current", "step");
    else button.removeAttribute("aria-current");
  }
  sync();
  hint();
}
function zoom(value) {
  wide = value;
  document.querySelector("article").classList.toggle("large", wide);
  $("zoom").querySelector("span").textContent = wide ? "收起" : "展开";
  $("zoom").setAttribute("aria-expanded", wide);
  $("content").scrollTop = 0;
}
function paintText() {
  const [summary, ...sections] = output.split("\n\n");
  const [title, ...lines] = summary.split("\n");
  const heading = document.createElement("h2");
  heading.textContent = title;
  const more = document.createElement("div");
  more.className = "extra";
  more.textContent = sections.join("\n\n");
  $("content").replaceChildren(heading, lines.join("\n"), more);
  $("copyText").disabled = !output.trim();
}
function setEditing(value) {
  if (editing && !value) {
    output = $("editText").value;
    paintText();
  }
  editing = value;
  $("content").hidden = editing;
  $("editText").hidden = !editing;
  $("edit").querySelector("span").textContent = value ? "完成" : "编辑";
  $("edit").querySelector("use").setAttribute("href", value ? "#tick" : "#pencil");
  if (editing) {
    $("editText").value = output;
    $("editText").focus();
  }
}
function finish(source) {
  last = source;
  pending = null;
  output = demoSamples.minutes;
  zoom(false);
  paintText();
  $("exports").replaceChildren(...demoSamples.names.map((name, i) => tile(name, () => save(i))));
  show("output");
}
function save(index) {
  demoSamples.download(index);
  notice(index === undefined ? "已下载两份示例文件的压缩包" : "已下载 " + demoSamples.names[index]);
}
function run() {
  if (phase === "running" || pending) return;
  if (recording) return notice("请先结束录音");
  if (!files.length && !$("draft").value.trim()) return notice("请先输入文本或添加文件");
  setEditing(false);
  zoom(false);
  pending = { source: snapshot(), from: phase };
  const time = performance.now();
  let elapsed = 0, prev = time, currentStep = -1;
  function tick(now) {
    elapsed += (now - prev) / (slow ? 2 : 1);
    prev = now;
    const progress = Math.min(1, elapsed / 4200);
    const step = Math.min(2, Math.floor(progress * 3));
    if (step !== currentStep) {
      currentStep = step;
      $("step").textContent = stages[step] + "…";
      $("count").textContent = (step + 1) + " / 3";
    }
    $("bar").style.transform = "scaleX(" + progress + ")";
    if (progress === 1) finish(pending.source);
    else frame = requestAnimationFrame(tick);
  }
  tick(time);
  show("running");
}
function stopRun() {
  if (!pending) return;
  cancelAnimationFrame(frame);
  const previous = pending.from;
  pending = null;
  show(previous);
  notice("已停止，输入和已有结果均已保留");
}
function record(active) {
  recording = active;
  $("record").setAttribute("aria-pressed", active);
  $("record").querySelector("span").textContent = active ? "结束录音" : "录音";
  sync();
}
function visit(view) {
  if (phase === view) return;
  if (recording) return notice("请先结束录音");
  if (pending) stopRun();
  if (view === "running") return run();
  setEditing(false);
  zoom(false);
  if (view !== "input" && !last) {
    if (!files.length && !$("draft").value.trim()) return notice("请先输入文本或添加文件");
    finish(snapshot());
  }
  show(view);
}
function resetCopy() {
  clearTimeout(copyTimer);
  $("copyText").querySelector("use").setAttribute("href", "#copy");
  $("copyText").querySelector("span").textContent = "复制文本";
}
function reset() {
  cancelAnimationFrame(frame);
  pending = last = null;
  setEditing(false);
  zoom(false);
  resetCopy();
  record(false);
  load(sample);
  show("input");
}

$("run").onclick = $("rerun").onclick = run;
$("stop").onclick = stopRun;
$("reset").onclick = reset;
$("recall").onclick = () => visit(phase === "compare" ? "output" : "compare");
$("back").onclick = () => visit("input");
$("revert").onclick = () => { load(last); notice("已还原上次运行使用的输入"); };
$("draft").oninput = sync;
$("edit").onclick = () => setEditing(!editing);
$("editText").oninput = () => { $("copyText").disabled = !$("editText").value.trim(); };
$("zoom").onclick = () => zoom(!wide);
$("save").onclick = () => save();
$("copyText").onclick = async () => {
  const content = editing ? $("editText").value : output;
  try {
    await navigator.clipboard.writeText(content);
    resetCopy();
    $("copyText").querySelector("use").setAttribute("href", "#tick");
    $("copyText").querySelector("span").textContent = "已复制";
    copyTimer = setTimeout(resetCopy, 1700);
  } catch {
    if (!editing) setEditing(true);
    $("editText").select();
    notice("文本已选中，请按 Ctrl / ⌘ + C 复制");
  }
};
$("slow").onclick = () => {
  slow = !slow;
  $("slow").setAttribute("aria-pressed", slow);
  document.documentElement.style.setProperty("--duration", slow ? "1040ms" : "520ms");
  notice(slow ? "已切换为 0.5 倍速" : "已恢复正常速度");
};
for (const button of buttons) button.onclick = () => visit(button.dataset.view);
$("add").onclick = () => $("picker").click();
$("picker").onchange = e => {
  add(Array.from(e.target.files, file => file.name));
  e.target.value = "";
};
$("shot").onclick = () => add([media.shot]);
$("record").onclick = () => {
  record(!recording);
  if (!recording) add([media.record]);
  else notice("模拟录音中，点击结束即可添加");
};
for (const type of ["dragover","drop"]) window.addEventListener(type, event => {
  if (!event.dataTransfer.types.includes("Files")) return;
  event.preventDefault();
  if ($("source").inert || !workspace.contains(event.target)) {
    workspace.classList.remove("dragging");
    return;
  }
  workspace.classList.toggle("dragging", type === "dragover");
  if (type === "drop") add(Array.from(event.dataTransfer.files, f => f.name));
});
workspace.ondragleave = e => {
  if (!workspace.contains(e.relatedTarget)) workspace.classList.remove("dragging");
};
document.addEventListener("keydown", event => {
  if (event.isComposing || event.repeat) return;
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    if (editing) setEditing(false);
    else run();
  }
  if (event.key === "Escape") {
    if (recording) { record(false); hint(); }
    else if (pending) stopRun();
    else if (editing) setEditing(false);
    else if (wide) zoom(false);
    else if (phase === "compare") visit("output");
    else if (phase === "output") visit("input");
  }
});
reset();

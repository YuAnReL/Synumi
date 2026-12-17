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
let deal = [];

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
  if (phase === "input" || phase === "compare") {
    const draft = $("draft");
    draft.style.height = "";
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
    target.replaceChildren("点击右下角查看结果，或按 ", shortcut("Esc"));
  } else {
    target.textContent = changed() ? "输入已修改，当前显示上一次结果" : "点击上方「原始输入」，查看或修改内容";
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
function settleDeck() {
  for (const motion of deal) {
    motion.onfinish = null;
    motion.cancel();
  }
  deal = [];
  // Commit the resting geometry before re-enabling the ordinary fold transition.
  workspace.classList.replace("dealing", "snap");
  workspace.style.height = "";
  $("inputCard").style.height = "";
  $("corner").hidden = phase !== "compare";
  void workspace.offsetHeight;
  workspace.classList.remove("snap");
}

function cardLayout() {
  const result = $("result");
  const input = $("inputCard");
  return {
    top: workspace.getBoundingClientRect().top, height: workspace.offsetHeight,
    tab: $("recall").offsetWidth, width: workspace.offsetWidth,
    inputY: input.offsetTop, inputHeight: input.offsetHeight,
    resultY: result.offsetTop, resultHeight: result.offsetHeight,
    tilt: getComputedStyle(result).transform
  };
}

function swapCards(next) {
  const drawing = next === "compare";
  workspace.classList.add("snap");
  const before = cardLayout();
  render(next);
  const after = cardLayout();
  workspace.classList.remove("snap");
  const front = drawing ? before : after;
  const back = drawing ? after : before;
  workspace.style.height = after.height + "px";
  workspace.classList.add("dealing");
  $("corner").hidden = false;
  $("run").querySelector("span").textContent = "重新运行";
  const timing = { duration: slow ? 1680 : 840, direction: drawing ? "normal" : "reverse", fill: "both" };
  const animate = (element, frames) => {
    const motion = element.animate(frames, timing);
    deal.push(motion);
    return motion;
  };
  const fade = (element, from, to, start, end) => animate(element, [
    { opacity: from }, { opacity: from, offset: start }, { opacity: to, offset: end }, { opacity: to }
  ]);

  // Pull the whole deck away, leaving enough room to exchange the two cards.
  const ease = "cubic-bezier(.42,0,.24,1)";
  const land = "cubic-bezier(.32,0,.25,1)";
  const spread = back.inputHeight + front.resultHeight + 24;
  const scale = Math.max(.5, Math.min(.81, (window.innerHeight - 100) / spread));
  const lift = (after.height - spread) / 2;
  const lower = lift + back.inputHeight + 24;
  const start = front.top - after.top, end = back.top - after.top;
  // Measure both sets of icons in the same card before applying any transforms.
  // Move matching icons along one path while the two faces cross-fade.
  const tiles = $("files").querySelectorAll(".art");
  const tray = $("files").getBoundingClientRect();
  $("minis").querySelectorAll("svg").forEach((mini, index) => {
    const tile = tiles[index];
    const a = mini.getBoundingClientRect(), b = tile.getBoundingClientRect();
    if (b.left < tray.left || b.right > tray.right) return;
    const dx = b.left - a.left + (b.width - a.width) / 2;
    const dy = b.top - a.top + (b.height - a.height) / 2;
    const move = (x, y, ratio) => `translate(${x}px,${y}px) scale(${ratio})`;
    for (const [icon, from, to] of [
      [mini, "none", move(dx, dy, b.width / a.width)],
      [tile, move(-dx, -dy, a.width / b.width), "none"]
    ]) {
      animate(icon, [{ transform: from }, { transform: from, offset: .08, easing: ease },
        { transform: to, offset: .36 }, { transform: to }]);
    }
  });
  const pullback = animate(workspace, [
    { transform: "scale(1)", easing: ease },
    { transform: `scale(${scale})`, offset: .48, easing: land },
    { transform: "scale(1)" }
  ]);

  // A single, opaque card starts at the tab's actual bounds. Its lower edge
  // is concealed by the result until the two surfaces have cleared each other.
  const inset = (front.width - front.tab) / 2;
  animate($("inputCard"), [
    { transform: `translate(${inset}px,${start}px)`, width: front.tab + "px",
      borderRadius: "18px", zIndex: 0, easing: ease },
    { transform: `translate(0,${lift}px) rotate(-1deg)`, width: back.width + "px",
      borderRadius: "var(--r)", zIndex: 0, offset: .48, easing: land },
    { zIndex: 2, offset: .49 },
    { transform: `translate(0,${end + back.inputY}px)`, zIndex: 2 }
  ]);
  $("inputCard").style.height = back.inputHeight + "px";
  for (const label of $("recall").children) {
    if (label !== $("minis")) fade(label, 1, 0, .06, .17);
  }
  fade($("origin"), 1, 0, .11, .33);
  animate($("result"), [
    { transform: `translateY(${start + front.resultY}px)`, height: front.resultHeight + "px", easing: ease },
    { transform: `translateY(${lower}px) rotate(1.2deg)`, height: front.resultHeight + "px", offset: .48, easing: land },
    { transform: `translateY(${end + back.resultY}px) ${back.tilt}`, height: back.resultHeight + "px" }
  ]);
  fade($("corner"), 0, 1, .53, .78);
  fade($("corner").querySelector("span"), 0, 1, .78, .96);
  deal.push($("hint").animate([{ opacity: 0 }, { opacity: 0, offset: .82 }, { opacity: 1 }],
    { ...timing, direction: "normal" }));
  pullback.onfinish = settleDeck;
}
function show(next) {
  if (deal.length) settleDeck();
  // Match the source shelf to the small tab, and keep the main card in place
  // while its contents change. Re-runs leave the old result mounted below it.
  const morph = (phase === "input" && next === "running" && !last) ||
    (phase === "running" && !$("result").classList.contains("open") && ["input", "output"].includes(next));
  if (transition) {
    transition.skipTransition();
    transition = null;
    document.documentElement.classList.remove("morph");
  }
  const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const swap = (phase === "output" && next === "compare") || (phase === "compare" && next === "output");
  if (swap && !reduce) {
    swapCards(next);
    return;
  }
  if (!morph || !document.startViewTransition || reduce) {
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
  fold("origin", next !== "input" && !compare, next === "output");
  fold("source", next === "input" || compare);
  fold("progress", busy);
  fold("result", compare || next === "output" || (busy && !!last), !busy);
  $("recall").setAttribute("aria-expanded", compare);
  $("restore").textContent = busy ? "已保留" : "查看";
  document.querySelector("article").inert = compare;
  $("corner").hidden = !compare;
  $("run").querySelector("span").textContent = compare ? "重新运行" : "运行";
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
$("recall").onclick = () => {
  visit("compare");
  $("draft").focus({ preventScroll: true });
};
$("corner").onclick = () => {
  visit("output");
  if (phase === "output") $("recall").focus({ preventScroll: true });
};
window.addEventListener("resize", () => { if (deal.length) settleDeck(); });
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

"use strict";

const byId = id => document.getElementById(id);
const query = new URLSearchParams(location.search);
const scene = byId("scene");
if (Array.from(scene.options).some(option => option.value === query.get("scene"))) {
  scene.value = query.get("scene");
}
const question = { modality: "text", label: "问题", required: true, methods: ["typing", "paste"] };
const report = { modality: "document", label: "参考文档", required: true, methods: ["file"] };
const image = { modality: "image", label: "图片", required: true, methods: ["file", "paste", "screenshot"] };
const audio = { modality: "audio", label: "会议音频", required: true, methods: ["file", "microphone"] };
const scenes = {
  document: ["文档问答", [report, question], "例如，第三季度有哪些支出超出了预算？"],
  text: ["润色文本", [{ ...question, label: "原文" }], "输入或粘贴要润色的文本…"],
  image: ["解读截图", [image, { ...question, label: "关注点", required: false }], "需要特别关注图片中的哪些细节？"],
  audio: ["整理会议纪要", [audio, { ...question, label: "备注", required: false }], "补充与会者姓名或会议背景…"],
  mixed: ["核对项目资料", [report, question, { ...image, required: false }, { ...audio, required: false }], "请说明要核对的内容…"],
};
const [name, fields, placeholder] = scenes[scene.value];
const summary = { status: "complete", format: "pdf", count: 12 };
const initial = scene.value === "document" ? { document: "第三季度预算执行报告.pdf" } : {};
let started, alternative = false;

// Only synthetic replies reach the renderer. The prototype never opens a picker or a device.
window.__TAURI__ = { core: { async invoke(command, { action } = {}) {
  if (command === "input_form_state") {
    return { name, fields, attachments: initial, document: summary, language: "zh-CN", uses_model: true };
  }
  byId("simulation").textContent = "";
  switch (action.kind) {
    case "file":
      if (action.modality === "document") {
        alternative = !alternative;
        return { name: alternative ? "年度项目计划.pdf" : "第三季度预算执行报告.pdf",
          document: { ...summary, count: alternative ? 8 : 12 } };
      }
      return { name: action.modality === "image" ? "产品草图.png" : "周会.wav" };
    case "paste_image": return { name: "" };
    case "screenshot": {
      const canvas = document.createElement("canvas");
      canvas.width = 288;
      canvas.height = 144;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#eeecfc";
      ctx.fillRect(0, 0, 288, 144);
      ctx.fillStyle = "#6556b8";
      [36, 57, 48, 75, 96, 82, 105, 92].forEach((h, i) => ctx.fillRect(24 + i * 31, 126 - h, 22, h));
      return { name: "截图.png", preview: canvas.toDataURL().split(",")[1] };
    }
    case "recording": {
      if (action.command.op === "start") { started = Date.now(); return { id: "demo" }; }
      const elapsed_ms = Math.min(120000, Date.now() - started);
      if (action.command.op === "status") return { ready: true, elapsed_ms, limit_ms: 120000, done: elapsed_ms >= 120000 };
      if (action.command.op === "stop") return { name: "会议录音.wav", elapsed_ms };
      return null;
    }
    case "submit":
      byId("simulation").textContent = "已通过表单检查。本次演示到此结束，未运行工作流。";
      return null;
    case "cancel":
      byId("input-form").hidden = true;
      byId("reopen").hidden = false;
      byId("reopen").focus();
      return null;
    case "remove": return null;
    default: throw "workflowInputFormInvalid";
  }
} } };

function layout(proposed) {
  document.body.classList.toggle("proposal", proposed);
  byId("current").setAttribute("aria-pressed", String(!proposed));
  byId("proposed").setAttribute("aria-pressed", String(proposed));
  const input = document.querySelector("textarea");
  if (input) input.placeholder = proposed ? placeholder : "";
}
function theme(dark) {
  byId("dark").media = dark ? "all" : "not all";
  byId("theme").textContent = dark ? "切换亮色" : "切换深色";
}
function reload() {
  const params = new URLSearchParams({ scene: scene.value, theme: byId("dark").media === "all" ? "dark" : "light",
    layout: document.body.classList.contains("proposal") ? "new" : "old" });
  location.search = params.toString();
}
byId("current").onclick = () => layout(false);
byId("proposed").onclick = () => layout(true);
byId("theme").onclick = () => theme(byId("dark").media !== "all");
byId("reset").onclick = byId("reopen").onclick = scene.onchange = reload;
theme(query.has("theme") ? query.get("theme") === "dark" : matchMedia("(prefers-color-scheme: dark)").matches);

// The mock state resolves before DOMContentLoaded. Keep both layouts on the same live controls.
document.addEventListener("DOMContentLoaded", () => {
  const groups = document.querySelectorAll(".form-field");
  groups.forEach((group, i) => {
    const field = fields[i];
    group.classList.add(field.modality);
    const legend = group.querySelector("legend");
    const original = document.createElement("span");
    original.className = "old";
    original.textContent = legend.textContent;
    const label = document.createElement("span");
    label.className = "new";
    label.textContent = field.label;
    const requirement = document.createElement("small");
    requirement.textContent = field.required ? "必填" : "选填";
    label.append(requirement);
    legend.replaceChildren(original, label);
    if (field.modality === "document" || field.modality === "audio") {
      const hint = document.createElement("span");
      hint.className = "new limit";
      hint.textContent = field.modality === "audio" ? "录音最长 2 分钟 · 16 MiB" : "PDF、DOCX、XLSX、UTF-8 文本 · 16 MiB";
      legend.append(hint);
    }
    if (field.modality === "document") {
      const attachment = group.querySelector(".form-attachment");
      const details = document.createElement("div");
      details.className = "new document-info";
      details.setAttribute("aria-live", "polite");
      const filename = document.createElement("strong");
      const info = document.createElement("span");
      details.append(filename, info);
      group.append(details);
      function showSummary() {
        const [file, ...parts] = attachment.textContent.split(" · ");
        details.hidden = !file;
        filename.textContent = file;
        info.textContent = parts.join(" · ");
      }
      new MutationObserver(showSummary).observe(attachment, { childList: true });
      showSummary();
    }
    const recorder = group.querySelector(".audio-recorder");
    if (recorder) {
      recorder.querySelectorAll("button")[2].addEventListener("click", event => {
        event.stopImmediatePropagation();
        byId("simulation").textContent = "模拟录音没有音频内容，无法试听。";
      }, true);
    }
  });
  const doc = fields.includes(report);
  const voice = fields.some(field => field.modality === "audio");
  byId("privacy").textContent = [
    doc ? "文档在本机解析，历史仅保留格式和解析状态。" : "",
    voice ? "音频可能保存在历史记录中。" : "",
    scene.value === "text" ? "运行时，原文将发送给所选模型。" : "模型输入会发给所选提供方。",
  ].join("");
  byId("form-content").addEventListener("input", () => { byId("simulation").textContent = ""; });
  layout(query.get("layout") !== "old");
});

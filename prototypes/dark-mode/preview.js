"use strict";

const themeOptions = document.querySelector(".theme-options");
const systemTheme = window.matchMedia("(prefers-color-scheme: dark)");

function refreshTheme() {
  const chosen = themeOptions.querySelector("input:checked").value;
  document.documentElement.dataset.previewTheme = chosen === "system"
    ? (systemTheme.matches ? "dark" : "light")
    : chosen;
}

themeOptions.addEventListener("change", refreshTheme);
systemTheme.addEventListener("change", refreshTheme);
refreshTheme();

const tabList = document.querySelector(".settings-tabs");
const tabs = Array.from(tabList.querySelectorAll("[role=tab]"));
const settingsContent = document.getElementById("settings-content");
const save = document.getElementById("settings-save");

function showPanel(active) {
  for (const tab of tabs) {
    const selected = tab === active;
    tab.setAttribute("aria-selected", String(selected));
    tab.tabIndex = selected ? 0 : -1;
    document.getElementById(tab.getAttribute("aria-controls")).hidden = !selected;
  }
  settingsContent.scrollTop = 0;
  save.textContent = active.id === "provider-tab" ? "保存并测试连接" : "保存常规设置";
}

for (const tab of tabs) tab.addEventListener("click", () => showPanel(tab));
tabList.addEventListener("keydown", (event) => {
  const index = tabs.indexOf(event.target);
  if (index === -1) return;
  const next = {
    Home: tabs[0], End: tabs.at(-1),
    ArrowLeft: tabs[(index + tabs.length - 1) % tabs.length],
    ArrowRight: tabs[(index + 1) % tabs.length],
  }[event.key];
  if (!next) return;
  event.preventDefault();
  showPanel(next);
  next.focus();
});

const statePicker = document.getElementById("preview-review-state");
const review = document.getElementById("review");
const draft = document.getElementById("refined");
const grip = document.getElementById("review-drag");
const apply = document.getElementById("apply");
const status = document.getElementById("review-status");
const messages = { working: "正在润色…", error: "暂时无法获取建议。请重试。" };

function showReview() {
  const state = statePicker.value;
  const ready = state === "ready";
  review.dataset.state = state;
  draft.hidden = !ready;
  apply.hidden = !ready;
  grip.hidden = state === "error";
  status.hidden = ready;
  status.textContent = messages[state] ?? "";
}

statePicker.addEventListener("change", showReview);
showReview();

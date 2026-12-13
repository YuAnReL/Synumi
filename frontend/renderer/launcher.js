"use strict";

(() => {
  const { core, event } = window.__TAURI__;
  const { text, use } = window.synumiLocale;
  const rows = document.getElementById("launcher-rows");
  const close = document.getElementById("launcher-close");
  const status = document.getElementById("launcher-status");
  let visibleRows = [], expanded = null, query = 0, running = false;
  const local = (key) => text(key) || key;
  const modeName = (mode) => text("workflow" + mode[0].toUpperCase() + mode.slice(1));
  const action = (action, workflowId = null) => core.invoke("launcher_action", { action, workflowId });

  function element(tag, value) {
    const node = document.createElement(tag);
    if (value) node.textContent = value;
    return node;
  }
  function reason(diagnostic) {
    if (diagnostic.status === "error") return text("workflowInputFault_" + diagnostic.code) || text("workflowOperationFailed");
    const missing = diagnostic.missingModalities ?? [];
    return missing.length ? text("workflowLauncherMissing").replace("{modalities}", missing.map(modeName).join(", "))
      : text("workflowInputNoMatch");
  }
  async function activate(row) {
    if (!row.matched && !row.interactive) {
      expanded = expanded === row.id ? null : row.id;
      render();
      return;
    }
    if (running) return;
    running = true;
    status.textContent = "";
    try { await action("run", row.id); }
    catch (error) {
      status.textContent = text(String(error)) || text("workflowOperationFailed");
      running = false;
    }
  }
  function render() {
    const focused = document.activeElement?.dataset.workflowId;
    const chooseFirst = document.activeElement === document.body;
    const groups = [
      ["workflowLauncherReady", visibleRows.filter((row) => row.matched)],
      ["workflowLauncherInteractive", visibleRows.filter((row) => row.interactive)],
      ["workflowLauncherChecking", visibleRows.filter((row) => !row.interactive && !row.diagnostic)],
      ["workflowLauncherUnavailable", visibleRows.filter((row) => !row.interactive && row.diagnostic && !row.matched)],
    ];
    const sections = [];
    const buttons = [];
    for (const [label, items] of groups) {
      if (!items.length) continue;
      const section = element("section");
      section.className = "launcher-group";
      const list = element("ul");
      section.append(element("h2", text(label)), list);
      for (const row of items) {
        const item = element("li");
        const button = element("button");
        button.type = "button";
        button.className = "launcher-row";
        button.dataset.workflowId = row.id;
        const title = element("span", row.builtin && row.name === "Polish text" ? text("workflowPolishText") : row.name);
        button.append(title);
        if (row.shortcut) button.append(element("kbd", row.shortcut));
        item.append(button);
        list.append(item);
        if (!row.diagnostic && !row.interactive) { button.disabled = true; continue; }
        buttons.push(button);
        button.addEventListener("click", () => void activate(row));
        if (row.matched || row.interactive) continue;
        button.setAttribute("data-unmatched", "");
        button.setAttribute("aria-expanded", String(expanded === row.id));
        const summary = element("span", reason(row.diagnostic));
        summary.className = "launcher-reason";
        title.append(summary);
        if (row.copyTextToRetry) {
          const hint = element("span", text("workflowLauncherCopyTextToRetry"));
          hint.className = "launcher-reason";
          title.append(hint);
        }
        if (expanded !== row.id) continue;
        const detail = element("div");
        detail.className = "launcher-detail";
        for (const check of row.diagnostic.failedChecks ?? []) {
          detail.append(element("p", [check.modality && modeName(check.modality), check.source,
            local(check.condition), local(check.reason)].filter(Boolean).join(" · ")));
        }
        if (!detail.children.length) detail.append(element("p", reason(row.diagnostic)));
        item.append(detail);
      }
      sections.push(section);
    }
    rows.replaceChildren(...sections);
    const next = buttons.find((button) => button.dataset.workflowId === focused);
    if (next || chooseFirst) (next ?? buttons[0])?.focus();
  }
  async function refresh() {
    const request = ++query;
    const state = await core.invoke("launcher_state");
    if (request !== query) return;
    use(state.language);
    visibleRows = state.rows;
    render();
  }
  const dismiss = () => void action("dismiss").catch(() => {});
  close.addEventListener("click", dismiss);
  document.addEventListener("keydown", (key) => {
    if (key.key === "Escape") {
      key.preventDefault();
      if (expanded) { expanded = null; render(); }
      else dismiss();
    }
    if (key.key === "Enter" && key.repeat) key.preventDefault();
    if (key.key !== "ArrowDown" && key.key !== "ArrowUp") return;
    const buttons = Array.from(rows.querySelectorAll("button:not(:disabled)"));
    if (!buttons.length) return;
    const current = buttons.indexOf(document.activeElement);
    const step = key.key === "ArrowDown" ? 1 : -1;
    const index = current < 0 ? (step > 0 ? 0 : buttons.length - 1) : (current + step + buttons.length) % buttons.length;
    key.preventDefault();
    buttons[index].focus();
  });
  const load = () => void refresh().catch(() => { status.textContent = text("workflowLauncherStale"); });
  use("system");
  event.listen("workflow-launcher-changed", load).then(load, load);
})();

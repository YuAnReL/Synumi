"use strict";

const panel = document.querySelector(".tray-panel");
const choose = window.trayMenu?.choose || ((action) => window.__TAURI__.core.invoke("tray_action", { action }));
panel.querySelector('[data-action="settings"]').hidden = !window.trayMenu;
const buttons = [...panel.querySelectorAll("button:not([hidden])")];

for (const button of buttons) {
  button.addEventListener("click", () => void choose(button.dataset.action));
}
if (document.hasFocus()) buttons[0].focus();
window.addEventListener("focus", () => buttons[0].focus());
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    event.preventDefault();
    void choose("dismiss");
  } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
    event.preventDefault();
    const index = buttons.indexOf(document.activeElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (index + (event.key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
    buttons[next].focus();
  }
});

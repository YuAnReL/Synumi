"use strict";

const panel = document.querySelector(".tray-panel");
const choose = (action) => window.__TAURI__.core.invoke("tray_action", { action });
const buttons = [...panel.querySelectorAll("button")];
const { use: useLanguage } = window.synumiLocale;
useLanguage("system");
void choose("language").then(useLanguage).catch(() => {});

for (const button of buttons) {
  button.addEventListener("click", () => void choose(button.dataset.action));
}
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    event.preventDefault();
    void choose("dismiss");
  } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
    event.preventDefault();
    const index = buttons.indexOf(document.activeElement);
    const last = buttons.length - 1;
    const next = {
      Home: 0,
      End: last,
      ArrowUp: index <= 0 ? last : index - 1,
      ArrowDown: index === last ? 0 : index + 1,
    }[event.key];
    buttons[next].focus();
  }
});

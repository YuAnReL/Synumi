"use strict";

// Optional offline browser checks against the actual desktop assets. No sample
// data or Playwright dependency is shipped to the app.
const assert = require("node:assert/strict");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { join } = require("node:path");
const { chromium } = require("playwright");

test("desktop workflow cards", async t => {
  const browser = await chromium.launch({ channel: process.platform === "win32" ? "msedge" : undefined });
  t.after(() => browser.close());
  const errors = [];
  async function open(width, language, filesOnly = false) {
    const page = await browser.newPage({
      offline: true, viewport: { width, height: 180 },
      reducedMotion: width < 400 ? "reduce" : "no-preference",
      colorScheme: width < 400 ? "dark" : "light",
    });
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(4500);
    await page.exposeFunction("resizeForm", height => page.setViewportSize({ width, height: Math.min(520, height) }));
    await page.addInitScript(({ language, filesOnly }) => {
      window.saves = [];
      window.__TAURI__ = { core: { async invoke(command, { action } = {}) {
        if (command === "input_form_state") return {
          language, name: "Notes", inline_result: true,
          fields: [{ modality: "text", label: "Text", methods: ["typing", "paste"] },
            { modality: "document", label: "Documents", methods: ["file"] }],
          attachments: ["same.docx", "same.docx"].map((name, i) => ({ name, id: String(i), modality: "document" })),
        };
        if (action.kind === "resize") return window.resizeForm(action.height);
        if (action.kind === "save_image") { window.saves.push(action.index); return 1; }
        if (action.kind === "save_images") { window.saves.push("all"); return 7; }
        if (action.kind === "submit") {
          window.dispatchEvent(new CustomEvent("form-running", { detail: "run" }));
          const files = Array.from({ length: 7 }, (_, i) => ({
            name: "result".repeat(12) + i + ".png", modality: "image",
          }));
          return { result: { id: "run", files, title: "Title", text: filesOnly ? null : "line\n".repeat(45) } };
        }
      } } };
    }, { language, filesOnly });
    await page.goto(pathToFileURL(join(__dirname, "../../frontend/renderer/input-form.html")).href);
    await page.fill("#form-editor textarea", "Synthetic input");
    await page.click("#form-submit");
    await page.waitForSelector("#result-card:visible");
    await page.evaluate(() => Promise.all(document.getAnimations().map(anim => anim.finished.catch(() => {}))));
    return page;
  }

  await t.test("the same input travels in both directions and settles in the result slot", async () => {
    const page = await open(644, "zh-CN");
    const box = id => page.locator("#" + id).boundingBox();
    const before = await box("result-card");
    await page.evaluate(() => {
      window.initial = document.querySelector("#form-editor textarea");
      window.initial.setSelectionRange(2, 5);
      document.getElementById("recall").click();
    });
    await page.waitForSelector(".dealing");
    const mid = await page.evaluate(() => {
      for (const anim of document.getAnimations()) {
        anim.pause();
        anim.currentTime = 840 * .48;
      }
      const a = document.getElementById("input-card").getBoundingClientRect();
      const b = document.getElementById("result-card").getBoundingClientRect();
      return { clear: a.bottom < b.top, inside: a.top >= 0 && b.bottom <= innerHeight, width: a.width };
    });
    assert.ok(mid.clear && mid.inside && mid.width < 560, JSON.stringify(mid));
    await page.evaluate(() => document.getAnimations().forEach(anim => anim.finish()));
    await page.waitForSelector(".compare:not(.dealing)");
    await page.waitForFunction(h => innerHeight === h, Math.ceil(before.y + before.height + 66));
    assert.deepEqual(await box("input-card"), before);
    assert.ok(await page.evaluate(() => document.activeElement === window.initial && window.initial.selectionStart === 2));
    await page.click("#corner span");
    await page.waitForSelector(".stacked:not(.dealing):not(.compare)");
    await page.waitForTimeout(540);
    assert.deepEqual(await box("result-card"), before);
    assert.equal(await page.evaluate(() => document.activeElement.id), "recall");
    const collapsed = await box("result-text");
    await page.click("#expand-result");
    await page.waitForFunction(h => document.getElementById("result-text").offsetHeight > h, collapsed.height);
    assert.ok((await box("input-form")).height <= 520);
    await page.keyboard.press("Escape");
    assert.equal(await page.getAttribute("#expand-result", "aria-expanded"), "false");
    await page.click("#recall");
    await page.waitForSelector(".dealing");
    await page.evaluate(() => window.dispatchEvent(new Event("resize")));
    await page.waitForSelector(".compare:not(.dealing)");
    assert.equal(await page.evaluate(() => document.getElementById("input-form").inert), false);
    await page.close();
  });

  for (const [language, filesOnly] of [["en", false], ["zh-TW", true]]) {
    await t.test(language + " narrow window with reduced motion", async () => {
      const page = await open(360, language, filesOnly);
      assert.equal(await page.isHidden("#copy-result"), filesOnly);
      assert.equal(await page.isHidden("#result-text"), filesOnly);
      assert.ok(await page.evaluate(() => {
        const files = document.getElementById("result-files");
        return files.scrollWidth > files.clientWidth && document.body.scrollWidth <= innerWidth &&
          document.getElementById("result-tools").getBoundingClientRect().right <= innerWidth;
      }));
      await page.click("#result-files button:first-child");
      await page.click("#save-all");
      assert.deepEqual(await page.evaluate(() => window.saves), [0, "all"]);
      await page.click("#recall");
      await page.waitForSelector(".compare:not(.dealing)");
      await page.click("#corner span");
      await page.waitForSelector(".stacked:not(.compare)");
      await page.close();
    });
  }
  assert.deepEqual(errors, []);
});

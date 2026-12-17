"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const { join } = require("node:path");
const { chromium } = require("playwright");

test("workflow transition demo", async t => {
  const browser = await chromium.launch({ channel: process.platform === "win32" ? "msedge" : undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ offline: true, viewport: { width: 1100, height: 800 } });
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  const open = () => page.goto(pathToFileURL(join(__dirname, "index.html")).href);
  const phase = name => page.waitForSelector(`#workspace[data-phase="${name}"]`);
  const summary = page.locator("#summary");
  const names = page.locator("#files .file > span");
  const draft = page.locator("#draft");
  const click = id => page.locator("#" + id).click();
  const settle = () => page.waitForSelector("#workspace:not(.dealing)");
  async function returnByCorner() {
    await settle();
    const source = await page.locator("#source").boundingBox();
    const result = await page.locator("#result").boundingBox();
    const label = await page.locator("#corner span").boundingBox();
    assert.ok(result.y < source.y + source.height / 2, "the cards overlap");
    assert.ok(label.y >= source.y + source.height, "the return action is fully exposed");
    assert.equal(await page.locator("article").evaluate(el => el.inert), true);
    await page.mouse.click(label.x + label.width / 2, label.y + label.height / 2);
    await phase("output");
    await settle();
    assert.equal(await page.locator("article").evaluate(el => el.inert), false);
  }
  await open();

  await t.test("the tab travels with the input and both directions pull back into the same slot", async () => {
    await page.click('[data-view="output"]');
    await page.evaluate(() => Promise.all(document.getAnimations().filter(a => a instanceof CSSTransition).map(a => a.finished)));
    const slot = await page.locator("article").boundingBox();
    const tab = await page.locator("#recall").boundingBox();
    for (const id of ["recall", "corner"]) {
      // Seek the real browser animation so slow machines sample the same frame.
      const { strip, widths } = await page.evaluate(id => {
        document.getElementById(id).click();
        const animations = document.getElementById("workspace").getAnimations({ subtree: true })
          .filter(a => a.effect.getTiming().iterations === 1);
        const seek = fraction => {
          for (const animation of animations) {
            animation.pause();
            animation.currentTime = fraction * animation.effect.getTiming().duration;
          }
        };
        const rect = id => document.getElementById(id).getBoundingClientRect();
        seek(id === "recall" ? 0 : 1);
        const strip = rect("inputCard").toJSON();
        seek(.5);
        const widths = [rect("source").width, rect("result").width];
        for (const animation of animations) animation.finish();
        return { strip, widths };
      }, id);
      for (const key of ["x", "y", "width"]) assert.ok(Math.abs(strip[key] - tab[key]) < 1, key);
      assert.ok(widths.every(width => width > 0 && width < slot.width * .9));
      await settle();
      const card = await page.locator(id === "recall" ? "#source" : "article").boundingBox();
      for (const key of ["x", "y", "width", "height"]) assert.ok(Math.abs(card[key] - slot[key]) < 1, key);
    }
    await open();
  });

  await t.test("the input folds, stop preserves the draft and the same files", async () => {
    await draft.fill("本次评审的行动项");
    await page.setInputFiles("#picker", { name: "test.txt", mimeType: "text/plain", buffer: Buffer.from("sample") });
    const files = await names.allTextContents();
    assert.equal(files.length, 3);
    await click("run");
    await phase("running");
    assert.equal(await summary.textContent(), "本次评审的行动项");
    await click("stop");
    await phase("input");
    assert.equal(await draft.inputValue(), "本次评审的行动项");
    assert.deepEqual(await names.allTextContents(), files);
  });

  await t.test("completion, editing and cancelling a rerun keep the previous output available", async () => {
    await draft.press("Control+Enter");
    await phase("output");
    await click("zoom");
    assert.ok(await page.locator(".extra").isVisible());
    await click("edit");
    await page.fill("#editText", "编辑后的摘要");
    await click("edit");
    await click("recall");
    await phase("compare");
    await draft.fill("新输入");
    await page.locator("#files .remove").first().click({ force: true });
    assert.equal(await names.count(), 2);
    await click("run");
    await phase("running");
    assert.ok(await page.locator("#content").isVisible());
    assert.match(await page.textContent("#content"), /编辑后的摘要/);
    await page.keyboard.press("Escape");
    await phase("compare");
    assert.equal(await draft.inputValue(), "新输入");
    assert.match(await page.textContent("#content"), /编辑后的摘要/);
    await click("revert");
    assert.equal(await draft.inputValue(), "本次评审的行动项");
    assert.equal(await names.count(), 3);
  });

  await t.test("drawing the input and returning by the tilted corner preserve both cards", async () => {
    await draft.fill("修改后保留的输入");
    await returnByCorner();
    assert.equal(await summary.textContent(), "修改后保留的输入");
    assert.match(await page.textContent("#content"), /编辑后的摘要/);
    await click("recall");
    await settle();
    assert.equal(await draft.inputValue(), "修改后保留的输入");
    assert.equal(await names.count(), 3);
    await page.keyboard.press("Escape");
    await phase("output");
    await settle();
    await click("recall");
    await settle();
  });

  await t.test("reset cancels pending completion and compact screens have no horizontal overflow", async () => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 360, height: 740 });
    await click("run");
    await phase("running");
    await click("reset");
    await phase("input");
    await page.waitForTimeout(4300);
    assert.equal(await page.getAttribute("#workspace", "data-phase"), "input");
    assert.equal(await names.count(), 2);
    for (const view of ["output", "compare", "input"]) {
      await page.click(`[data-view="${view}"]`);
      await phase(view);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 360);
      if (view === "compare") await returnByCorner();
    }
  });
  assert.deepEqual(errors, []);
});

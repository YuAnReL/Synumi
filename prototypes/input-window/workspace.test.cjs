"use strict";

// Optional browser regression checks for the local prototype, using an existing Playwright installation.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
const { join } = require("node:path");
const { chromium } = require("playwright");

test("file workspace", async t => {
  const browser = await chromium.launch({ channel: process.platform === "win32" ? "msedge" : undefined });
  t.after(() => browser.close());
  const page = await browser.newPage({ offline: true, viewport: { width: 820, height: 600 }, reducedMotion: "reduce" });
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  const open = () => page.goto(pathToFileURL(join(__dirname, "workspace.html")).href);
  const body = page.locator(".composer");
  const shelf = page.locator("#shelf");
  const draft = page.locator("#draft");
  const run = page.locator("#run");
  const names = page.locator(".filename");
  const drag = (selector, type, dataTransfer) => page.dispatchEvent(selector, type, { dataTransfer });

  await t.test("approaching over text expands upward, crossing controls stays open, leaving cancels", async () => {
    await open();
    const start = await body.boundingBox();
    const compact = await shelf.boundingBox();
    assert.equal(compact.x, start.x);
    assert.ok(Math.abs(compact.x + compact.width - (await run.boundingBox()).x) < 1);
    const data = await page.evaluateHandle(() => {
      const transfer = new DataTransfer();
      transfer.items.add(new File(["example"], "one.docx"));
      transfer.items.add(new File(["example"], "two.docx"));
      transfer.items.add(new File(["example"], "<b>note</b>.txt"));
      return transfer;
    });
    await drag("#draft", "dragenter", data);
    const expanded = await shelf.boundingBox();
    assert.ok(expanded.height > compact.height * 2);
    assert.deepEqual(await body.boundingBox(), start);
    await drag("#draft", "dragleave", data);
    await drag("#capture", "dragover", data);
    await drag("#shelf", "drop", data);
    assert.deepEqual(await names.allTextContents(), ["one.docx", "two.docx", "<b>note</b>.txt"]);
    assert.equal(await names.locator("b").count(), 0);
    const filled = await shelf.boundingBox();
    assert.ok(filled.height < expanded.height && filled.height > compact.height);
    assert.deepEqual(await body.boundingBox(), start);
    await drag("#shelf", "dragenter", data);
    await drag("#shelf", "dragleave", data);
    await page.locator(".target").waitFor({ state: "hidden" });
    assert.deepEqual(await shelf.boundingBox(), filled);
    assert.equal(await names.count(), 3);
    await data.dispose();
    for (let i = 0; i < 3; i++) {
      await page.locator(".remove").first().focus();
      await page.keyboard.press("Delete");
    }
    assert.equal(await run.isDisabled(), true);
    assert.deepEqual(await shelf.boundingBox(), compact);
  });

  await t.test("real file input and user edits survive adding and removing demo data", async () => {
    await open();
    await draft.fill("A test draft.");
    await page.setInputFiles("#picker", { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("notes") });
    await page.click("#demo");
    await page.locator(".sample").first().waitFor();
    assert.equal(await names.count(), 5);
    await page.click("#demo");
    assert.deepEqual(await names.allTextContents(), ["notes.txt"]);
    assert.equal(await draft.inputValue(), "A test draft.");
    await page.click("#record");
    assert.equal(await run.isDisabled(), true);
    await page.keyboard.press("Escape");
    assert.equal(await names.count(), 1);
    assert.equal(await run.isEnabled(), true);
    await page.click("#capture");
    await page.click("#record");
    await page.click("#record");
    assert.equal(await names.count(), 3);
    await page.keyboard.press("Control+Enter");
    assert.match(await page.locator("#notice").textContent(), /附件 3 个/);
  });

  await t.test("narrow window scrolls the files independently of text and run action", async () => {
    await page.setViewportSize({ width: 360, height: 640 });
    await open();
    await page.setInputFiles("#picker", Array.from({ length: 10 }, (_, i) => ({
      name: "long-file-name-".repeat(4) + i + ".txt", mimeType: "text/plain", buffer: Buffer.from("a"),
    })));
    assert.ok(await page.locator("#files").evaluate(el => el.scrollWidth > el.clientWidth));
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    const box = await run.boundingBox();
    assert.ok(box.x + box.width <= 360);
    await draft.fill("line\n".repeat(30));
    assert.ok(await draft.evaluate(el => el.scrollHeight > el.clientHeight));
  });
  assert.deepEqual(errors, []);
});

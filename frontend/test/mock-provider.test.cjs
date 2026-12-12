"use strict";

const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const path = require("node:path");
const { setTimeout: delay } = require("node:timers/promises");
const { test } = require("node:test");

test("the documented mock provider supports a scripted Agent draft and preserves translated literals", { timeout: 10000 }, async (t) => {
  const provider = spawn(process.execPath, [path.join(__dirname, "mock-provider.cjs")], {
    env: { ...process.env, SYNUMI_MOCK_STREAM_PAUSE_MS: "0" },
    stdio: ["ignore", "pipe", "ignore"],
  });
  t.after(() => provider.kill());
  const settings = await Promise.race([
    (async () => {
      let output = "";
      for await (const chunk of provider.stdout) {
        output += chunk;
        if (output.endsWith("}\n")) return JSON.parse(output);
      }
      assert.fail("The mock provider did not print its settings");
    })(),
    once(provider, "error").then(([error]) => { throw error; }),
    delay(7000, undefined, { ref: false }).then(() => assert.fail("The mock provider did not start")),
  ]);
  const complete = async (instructions, input) => {
    const response = await fetch(settings.base_url + "/chat/completions", {
      method: "POST",
      headers: { Authorization: "Bearer synthetic-preview-key", "Content-Type": "application/json" },
      body: JSON.stringify({ stream: true, messages: [
        { role: "system", content: instructions },
        { role: "user", content: JSON.stringify(input) },
      ] }),
    });
    assert.equal(response.status, 200);
    const events = (await response.text()).split("\n").filter((line) => line.startsWith("data: "));
    assert.equal(events.pop(), "data: [DONE]");
    return JSON.parse(events.map((line) => JSON.parse(line.slice(6)).choices[0].delta.content).join(""));
  };

  const input = {
    instruction: "Read a recent clipboard image or use a file.",
    user_input_modalities: [],
  };
  const draft = await complete("Author a Synumi workflow.", input);
  assert.equal(draft.kind, "draft");
  const definition = JSON.parse(draft.definition);
  assert.equal(definition.version, 5);
  const inputNode = definition.nodes.find((node) => node.type === "input");
  assert.deepEqual(inputNode.sources, { clipboard: "clipboard", entry: "file" });
  assert.deepEqual(inputNode.requires, ["image"]);
  assert.ok(draft.scripts.some(({ path }) => path === inputNode.script));
  assert.equal((await complete("Author a Synumi workflow.", { ...input, last_result: { error: null } })).kind, "finish");

  const formDraft = await complete("Author a Synumi workflow.", { instruction: "Open an input form to take a note." });
  const formDefinition = JSON.parse(formDraft.definition);
  assert.equal(formDefinition.version, 6);
  assert.equal(formDefinition.nodes[0].mode, "interactive");
  assert.deepEqual(formDefinition.nodes[0].fields.map(({ modality, required }) => [modality, required]), [["text", true]]);

  const translation = await complete("Preserve every token of the form __SYNUMI_LITERAL_", {
    text: "I has a question about __SYNUMI_LITERAL_0__.",
    parameters: { translate: true, target_language: "zh-CN" },
  });
  assert.equal(translation.text, "我有一个关于 __SYNUMI_LITERAL_0__ 的问题。");
});

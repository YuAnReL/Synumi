"use strict";

function workflowGraphFixture(revision) {
  const nodes = [
    { id: "input", name: "Meeting materials", type: "input", source: "file", modalities: ["text", "audio", "image"] },
    { id: "prepare", name: "Prepare materials", type: "program", script: "scripts/pass.js" },
    { id: "branch", name: "Has action items?", type: "branch",
      cases: [{ exit: "has_actions", when: { op: "contains", value: "task" } }], default: "no_actions" },
    { id: "summary", name: "Summarize actions", type: "llm", modalities: ["text"],
      instructions: revision === "initial" ? "Summarize the action items." : "Summarize the action items and include owners." },
    { id: "notes", name: "Keep meeting notes", type: "llm", modalities: ["text"],
      instructions: "Return the notes in one paragraph." },
    { id: "join", name: "Format result", type: "program", script: "scripts/pass.js" },
    { id: "output", name: "Show result", type: "output", action: "show" },
  ];
  const routes = [
    { from: "input", to: "prepare" }, { from: "prepare", to: "branch" },
    { from: "branch", to: "summary", exit: "has_actions" },
    { from: "branch", to: "notes", exit: "no_actions" },
    { from: "summary", to: "join" }, { from: "notes", to: "join" },
  ];
  if (revision === "add_node") {
    nodes.splice(nodes.length - 1, 0,
      { id: "review", name: "Review result", type: "llm", modalities: ["text"], instructions: "Check the formatting." });
    routes.push({ from: "join", to: "review" }, { from: "review", to: "output" });
  } else {
    routes.push({ from: "join", to: "output" });
  }
  const wires = [
    ...routes.map(({ from, to }) => ({ from, to, field: "text" })),
    ...["audio", "vision"].map((field) => ({ from: "input", to: "prepare", field })),
  ];
  return {
    version: 3, name: "Meeting materials and notes", nodes, routes, wires,
    scripts: { "scripts/pass.js": "function run(input) { return input; }" },
  };
}

module.exports = { workflowGraphFixture };

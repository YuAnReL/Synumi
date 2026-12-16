import assert from "node:assert/strict";
import test from "node:test";
import { buildGraph, positionInspector, runPath, topologyKey } from "../workflow-graph/model.mjs";
import fixture from "./workflow-graph-fixture.cjs";

test("document wires are visible across steps and alongside text", () => {
  const { edges } = buildGraph({
    nodes: ["source", "first", "second"].map(id => ({ id })),
    routes: [{ from: "source", to: "first" }, { from: "first", to: "second" }],
    wires: [{ from: "source", to: "first", field: "document" },
      { from: "source", to: "first", field: "text" },
      { from: "source", to: "second", field: "document" }],
  });
  assert.deepEqual(edges.find(e => e.target === "first").modalities, ["text", "document"]);
  assert.equal(edges.find(e => !e.carriesExecution).targetHandle, "document");
});

test("the node inspector flips horizontally and stays within the canvas", () => {
  const canvas = { width: 650, height: 330 };
  const right = positionInspector({ left: 18, right: 200, top: 242, bottom: 305 }, canvas, 298);
  assert.equal(right.side, "right");
  assert.ok(right.left > 200 && right.left + right.width <= canvas.width);
  assert.ok(right.top + 298 <= canvas.height);
  const left = positionInspector({ left: 470, right: 620, top: 22, bottom: 83 }, canvas, 200);
  assert.equal(left.side, "left");
  assert.ok(left.left >= 0 && left.left + left.width < 470);
});

test("a narrow canvas places the inspector below or above the selected node", () => {
  const canvas = { width: 350, height: 340 };
  const below = positionInspector({ left: 85, right: 265, top: 20, bottom: 80 }, canvas, 300);
  assert.equal(below.side, "below");
  assert.ok(below.top > 80 && below.top + below.maxHeight <= canvas.height);
  const above = positionInspector({ left: 85, right: 265, top: 234, bottom: 300 }, canvas, 300);
  assert.equal(above.side, "above");
  assert.ok(above.top >= 0 && above.top + above.maxHeight < 234);
  assert.equal(positionInspector({ left: 380, right: 560, top: 20, bottom: 80 }, canvas, 110), null);
});

test("the inspector fits within a compact canvas when there is no room beside the node", () => {
  const canvas = { width: 350, height: 128 };
  const inspector = positionInspector({ left: 100, right: 250, top: 34, bottom: 94 }, canvas, 300);
  assert.equal(inspector.side, "overlay");
  assert.ok(inspector.top + inspector.maxHeight <= canvas.height);
});

test("the report highlights only control pairs actually visited until the failure", () => {
  const steps = [
    { id: "input", status: "ok" }, { id: "branch", status: "ok" },
    { id: "notes", status: "failed" }, { id: "summary", status: "skipped" },
    { id: "output", status: "skipped" },
  ];
  assert.deepEqual([...runPath(steps)].map(JSON.parse), [["input", "branch"], ["branch", "notes"]]);
});

test("the workflow graph draws one connection for all data going to the same target", () => {
  const { edges, positions } = buildGraph(fixture.workflowGraphFixture("initial"));
  const [incoming] = edges.filter(({ source }) => source === "input");
  assert.equal(edges.filter(({ source }) => source === "input").length, 1);
  assert.equal(incoming.target, "prepare");
  assert.deepEqual(incoming.modalities, ["text", "audio", "vision"]);
  assert.deepEqual(positions.get("input").outputs, [incoming.sourceHandle]);
  assert.deepEqual(positions.get("prepare").inputs, [incoming.targetHandle]);
  assert.ok(edges.every(({ modalities, carriesExecution }) => modalities.length > 0 && carriesExecution));
  assert.deepEqual(
    edges.filter(({ source }) => source === "branch").map(({ target, label }) => ({ target, label })),
    [{ target: "summary", label: "has_actions" }, { target: "notes", label: "no_actions" }],
  );
});

test("a whole file and a question are separate stripes on one connection", () => {
  const workflow = fixture.workflowGraphFixture("initial");
  workflow.wires = [
    { from: "input", to: "prepare", field: "file" },
    { from: "input", to: "prepare", field: "text" },
  ];
  const edge = buildGraph(workflow).edges.find(({ source }) => source === "input");
  assert.deepEqual(edge.modalities, ["text", "file"]);
});

test("execution runs left to right with parallel branches stacked without overlap", () => {
  const { positions } = buildGraph(fixture.workflowGraphFixture("initial"));
  const input = positions.get("input");
  const prepare = positions.get("prepare");
  const branch = positions.get("branch");
  const summary = positions.get("summary");
  const notes = positions.get("notes");
  const join = positions.get("join");
  const output = positions.get("output");
  const centerY = ({ position, initialHeight }) => position.y + initialHeight / 2;

  const path = [input, prepare, branch, summary, join, output];
  for (const [index, node] of path.slice(1).entries()) {
    assert.ok(node.position.x > path[index].position.x + path[index].initialWidth);
  }
  assert.equal(centerY(input), centerY(prepare));
  assert.equal(centerY(prepare), centerY(branch));
  assert.equal(centerY(branch), centerY(join));
  assert.equal(summary.position.x, notes.position.x);
  assert.ok(summary.position.y + summary.initialHeight < notes.position.y);
  assert.equal((summary.position.y + notes.position.y + notes.initialHeight) / 2, centerY(join));
});

test("execution-only steps and data that skips a step stay distinct", () => {
  const workflow = fixture.workflowGraphFixture("initial");
  workflow.wires = workflow.wires.filter(({ from, to }) => from !== "branch" || to !== "notes");
  workflow.wires.push({ from: "prepare", to: "notes", field: "text" }, { from: "prepare", to: "notes", field: "audio" });
  const { edges } = buildGraph(workflow);
  const next = edges.find(({ source, target }) => source === "branch" && target === "notes");
  const skipped = edges.filter(({ source, target }) => source === "prepare" && target === "notes");
  assert.deepEqual(next.modalities, []);
  assert.equal(next.label, "no_actions");
  assert.equal(next.carriesExecution, true);
  assert.equal(skipped.length, 1);
  assert.deepEqual(skipped[0].modalities, ["text", "audio"]);
  assert.equal(skipped[0].carriesExecution, false);
});

test("updating a prompt or reordering the definition leaves the layout key alone", () => {
  const initial = fixture.workflowGraphFixture("initial");
  const edited = fixture.workflowGraphFixture("edit_prompt");
  assert.notDeepEqual(edited.nodes, initial.nodes);
  edited.nodes.reverse();
  edited.routes.reverse();
  edited.wires.reverse();
  assert.equal(topologyKey(edited), topologyKey(initial));
  assert.notEqual(topologyKey(fixture.workflowGraphFixture("add_node")), topologyKey(initial));
});

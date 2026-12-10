import assert from "node:assert/strict";
import test from "node:test";
import { buildGraph, topologyKey } from "../workflow-graph/model.mjs";
import fixture from "./workflow-graph-fixture.cjs";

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
  assert.equal(positions.get("summary").position.y, positions.get("notes").position.y);
  assert.notEqual(positions.get("summary").position.x, positions.get("notes").position.x);
  assert.ok(positions.get("join").position.y > positions.get("notes").position.y);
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

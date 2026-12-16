import React, { memo, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import {
  Background, BaseEdge, Handle, MarkerType, Position, ReactFlow, getNodesBounds, getSmoothStepPath,
  getViewportForBounds, useUpdateNodeInternals,
} from "@xyflow/react";
import { buildGraph, runPath, topologyKey } from "./model.mjs";
import { inspectorId, NodeInspector } from "./inspector.jsx";
import "@xyflow/react/dist/style.css";
import "./style.css";

const colors = { execution: "#748397", text: "#816cc8", audio: "#df803b", vision: "#447db7", file: "#188779", document: "#188779" };
const canvasPadding = 16;
const minCanvasHeight = 128;
const maxCanvasHeight = 224;
const minZoom = 0.02;
const zoomKeys = ["Control", "Meta"];

function Ports({ ports, side }) {
  const input = side === "input";
  return ports.map((port, index) => {
    const types = port.split("+");
    const combined = types.length > 1;
    const label = types.join(" + ");
    const segments = types.map((type, i) => `${colors[type]} ${i * 100 / types.length}% ${(i + 1) * 100 / types.length}%`);
    const background = combined ? `linear-gradient(90deg, ${segments.join(", ")})` : colors[port];
    return (
      <Handle key={port} id={port} type={input ? "target" : "source"}
        position={input ? Position.Left : Position.Right} isConnectable={false}
        title={port === "execution" ? undefined : label}
        style={{ top: `${100 * (index + 1) / (ports.length + 1)}%`, background }} />
    );
  });
}

function BundledEdge({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, label, markerEnd, data }) {
  const [path, labelX, labelY] = getSmoothStepPath({
    sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition,
  });
  const { modalities, carriesExecution } = data;
  const segment = 9;
  const period = segment * modalities.length + (carriesExecution ? 0 : 6);
  return (
    <>
      {modalities.map((modality, index) => (
        <path key={modality} className="workflow-bundle-stripe" d={path} fill="none" stroke={colors[modality]}
          strokeWidth={3} pointerEvents="none"
          strokeDasharray={carriesExecution && index === 0 ? undefined : `${segment} ${period - segment}`}
          strokeDashoffset={-index * segment} />
      ))}
      <BaseEdge path={path} label={label} labelX={labelX} labelY={labelY} markerEnd={markerEnd}
        style={{ stroke: "transparent", strokeWidth: 2 }} />
    </>
  );
}
const edgeTypes = { bundle: BundledEdge };

const Card = memo(function Card({ id, data }) {
  const updateInternals = useUpdateNodeInternals();
  useLayoutEffect(() => { updateInternals(id); }, [id, data.inputs, data.outputs, updateInternals]);
  return (
    <article className="workflow-card nopan" data-type={data.type} data-agent-change={data.change}
      data-run-state={data.runState}
      data-selected={data.selected || undefined}>
      <button type="button" className="workflow-card-title"
        aria-label={[data.name, data.kind, data.changeLabel].filter(Boolean).join(" · ")}
        aria-haspopup="dialog" aria-expanded={data.selected} aria-controls={data.selected ? inspectorId : undefined}
        title={data.name}>
        <strong>{data.name}</strong>
        <span>{[data.kind, { ok: "✓", failed: "!", skipped: "–" }[data.runState]].filter(Boolean).join(" · ")}</span>
      </button>
      <Ports ports={data.inputs} side="input" />
      <Ports ports={data.outputs} side="output" />
    </article>
  );
});
const nodeTypes = { workflow: Card };

export function mountWorkflowGraph(container, { onPick, onDismiss, showLineKeys }) {
  const root = createRoot(container);
  let instance;
  let layoutKey;
  let layout;
  let edges;
  let visibleRun;
  let autoFit = true;
  let bounds;
  let lastFit;
  let renderedNodes = new Map();
  let orderedNodes = [];
  const viewportFor = (width, height) => getViewportForBounds(bounds, width, height,
    minZoom, 1, `${canvasPadding}px`);
  const refit = () => {
    const width = container.clientWidth;
    if (!width || !bounds?.width) return;
    const { zoom } = viewportFor(width, maxCanvasHeight);
    const contentHeight = Math.ceil(bounds.height * zoom) + 2 * canvasPadding;
    container.style.height = `${Math.max(minCanvasHeight, Math.min(maxCanvasHeight, contentHeight))}px`;
    const height = container.clientHeight;
    if (!autoFit || !instance || (lastFit?.bounds === bounds && lastFit.width === width && lastFit.height === height)) return;
    lastFit = { bounds, width, height };
    return instance.setViewport(viewportFor(width, height));
  };
  const setInstance = (value) => { instance = value; refit(); };
  const resizeObserver = new ResizeObserver(refit);
  resizeObserver.observe(container);
  const pickNode = (_, node) => onPick(node.id);
  const closeInspector = () => {
    container.querySelector(".workflow-card[data-selected] .workflow-card-title")?.focus({ preventScroll: true });
    onDismiss();
  };
  const handleInspectorKey = (event) => {
    if (event.key === "Escape" && container.querySelector("#" + inspectorId)) {
      event.stopPropagation();
      closeInspector();
    }
  };

  return {
    refit,
    update(workflow, { selected, labels, changes, changeLabel, run, inspector, text }) {
      const nextKey = topologyKey(workflow);
      const newTopology = nextKey !== layoutKey;
      const newRun = run !== visibleRun;
      visibleRun = run;
      if (newTopology) {
        layoutKey = nextKey;
        layout = buildGraph(workflow);
        showLineKeys({
          executionOnly: layout.edges.some((edge) => edge.modalities.length === 0),
          dataOnly: layout.edges.some((edge) => !edge.carriesExecution),
        });
      }
      if (newTopology || newRun) {
        const path = runPath(run);
        edges = layout.edges.map(({ modalities, carriesExecution, ...edge }) => {
          const combined = modalities.length > 1;
          const kind = modalities[0] ?? "execution";
          const runState = run ? (carriesExecution && path.has(edge.id) ? "visited" : "inactive") : "";
          return {
            ...edge,
            type: combined ? "bundle" : "smoothstep",
            data: { modalities, carriesExecution },
            className: runState ? "workflow-run-edge-" + runState : undefined,
            style: { stroke: colors[kind], strokeWidth: 2,
              strokeDasharray: kind === "execution" || !carriesExecution ? "5 4" : undefined },
            markerEnd: { type: MarkerType.ArrowClosed, color: colors[combined ? "execution" : kind], width: 15, height: 15 },
            ariaLabel: [modalities.join(" + ") || kind, edge.label, edge.source, edge.target].filter(Boolean).join(" · "),
          };
        });
      }

      const statuses = new Map(run?.map((step) => [step.id, step.status]) ?? []);
      const nodes = workflow.nodes.map((node) => {
        const { inputs, outputs, ...box } = layout.positions.get(node.id);
        const change = changes.get(node.id);
        const previous = renderedNodes.get(node.id);
        const isSelected = selected === node.id;
        const runState = run ? statuses.get(node.id) ?? "skipped" : undefined;
        if (previous?.position === box.position && previous.data.name === node.name
          && previous.data.type === node.type && previous.data.change === change
          && previous.data.selected === isSelected && previous.data.runState === runState) return previous;
        return { id: node.id, type: "workflow", ...box, data: {
          name: node.name, type: node.type, kind: labels[node.type], selected: isSelected,
          inputs, outputs, change, changeLabel: changeLabel(node), runState,
        } };
      });
      if (!newRun && !inspector && nodes.length === orderedNodes.length &&
          nodes.every((node, index) => node === orderedNodes[index])) return;
      orderedNodes = nodes;
      renderedNodes = new Map(nodes.map((node) => [node.id, node]));
      if (newTopology) {
        bounds = getNodesBounds(nodes);
        void refit();
      }
      root.render(
        <ReactFlow nodes={nodes} edges={edges} nodeTypes={nodeTypes} edgeTypes={edgeTypes} onInit={setInstance} onNodeClick={pickNode}
          onPaneClick={onDismiss} onKeyDown={handleInspectorKey} onMoveStart={(event) => { if (event) autoFit = false; }}
          aria-label="Workflow diagram"
          minZoom={minZoom} maxZoom={2.5} nodesDraggable={false} nodesConnectable={false}
          nodesFocusable={false} edgesFocusable={false} elementsSelectable={false}
          deleteKeyCode={null} zoomOnScroll={false} zoomActivationKeyCode={zoomKeys}
          zoomOnDoubleClick={false} preventScrolling={false}>
          <Background gap={20} size={1} />
          {inspector && <NodeInspector key={selected} selected={selected} detail={inspector} text={text} onClose={closeInspector} />}
        </ReactFlow>,
      );
    },
    fit: () => { autoFit = true; lastFit = undefined; return refit(); },
    zoomIn: () => { autoFit = false; return instance?.zoomIn(); },
    zoomOut: () => { autoFit = false; return instance?.zoomOut(); },
    destroy: () => { resizeObserver.disconnect(); root.unmount(); container.style.removeProperty("height"); },
  };
}

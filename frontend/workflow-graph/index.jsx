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

const colors = { execution: "#748397", text: "#816cc8", audio: "#df803b", vision: "#447db7" };
const fitOptions = { padding: 0.16, maxZoom: 1 };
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
      <div key={port} className={`workflow-port workflow-port-${side}`} style={{
        left: `${100 * (index + 1) / (ports.length + 1)}%`,
        maxWidth: `${100 / (ports.length + 1)}%`,
        color: combined ? "var(--text)" : colors[port],
      }}>
        <Handle id={port} type={input ? "target" : "source"} position={input ? Position.Top : Position.Bottom}
          isConnectable={false} style={{ background }} />
        {port !== "execution" && <span title={label}>{label}</span>}
      </div>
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
  let lastSize;
  let renderedNodes = new Map();
  let orderedNodes = [];
  const fitCanvas = () => {
    const { clientWidth, clientHeight } = container;
    if (!instance || !orderedNodes.length || !clientWidth || !clientHeight) return;
    const bounds = getNodesBounds(orderedNodes);
    return instance.setViewport(getViewportForBounds(bounds, clientWidth, clientHeight,
      minZoom, fitOptions.maxZoom, fitOptions.padding));
  };
  const refit = () => {
    if (!autoFit || !instance) return;
    const { clientWidth: width, clientHeight: height } = container;
    if (!width || !height || (lastSize?.width === width && lastSize.height === height)) return;
    lastSize = { width, height };
    void fitCanvas();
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
    fit: () => { autoFit = true; return fitCanvas(); },
    zoomIn: () => { autoFit = false; return instance?.zoomIn(); },
    zoomOut: () => { autoFit = false; return instance?.zoomOut(); },
    destroy: () => { resizeObserver.disconnect(); root.unmount(); },
  };
}

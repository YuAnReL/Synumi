import React, { Fragment, useLayoutEffect, useRef, useState } from "react";
import { useInternalNode, useReactFlow, useStore, useViewport } from "@xyflow/react";
import { positionInspector } from "./model.mjs";

export const inspectorId = "workflow-node-inspector";
const canvasWidth = (state) => state.width;
const canvasHeight = (state) => state.height;

function SourcePreview({ source, text }) {
  const [expanded, setExpanded] = useState(false);
  const preview = source.text?.slice(0, 241).split("\n", 6).slice(0, 5).join("\n")
    .slice(0, 240).trimEnd().replace(/[\uD800-\uDBFF]$/, "");
  const canExpand = preview !== undefined && preview !== source.text.trimEnd();
  return (
    <section className="workflow-inspector-source">
      <header>
        <h4>{source.label}</h4>
        {canExpand && <button type="button" className="secondary" aria-expanded={expanded}
          aria-controls={inspectorId + "-source"} onClick={() => setExpanded(!expanded)}>
          {text(expanded ? "workflowNodeCollapse" : "workflowNodeExpand")}
        </button>}
      </header>
      {source.path && <p className="muted">{source.path}</p>}
      {source.text ? <pre id={inspectorId + "-source"}>
        {canExpand && !expanded ? preview + "…" : source.text}
      </pre> : <p className="muted">{text("workflowNodeSourceUnavailable")}</p>}
    </section>
  );
}

export function NodeInspector({ selected, detail, text, onClose }) {
  const node = useInternalNode(selected);
  const { setCenter, viewportInitialized } = useReactFlow();
  const { x, y, zoom } = useViewport();
  const width = useStore(canvasWidth);
  const height = useStore(canvasHeight);
  const body = useRef(null);
  const opened = useRef(false);
  const focused = useRef(false);
  const [bodyHeight, setBodyHeight] = useState(0);
  const nodeWidth = node?.measured.width ?? node?.initialWidth;
  const nodeHeight = node?.measured.height ?? node?.initialHeight;
  const origin = node?.internals.positionAbsolute;
  const position = nodeWidth && nodeHeight && origin ? positionInspector({
    left: x + origin.x * zoom,
    right: x + (origin.x + nodeWidth) * zoom,
    top: y + origin.y * zoom,
    bottom: y + (origin.y + nodeHeight) * zoom,
  }, { width, height }, bodyHeight) : null;
  const visible = Boolean(position);
  useLayoutEffect(() => {
    if (opened.current || !origin || !nodeWidth || !nodeHeight || !viewportInitialized || !width || !height) return;
    opened.current = true;
    if (!visible) void setCenter(origin.x + nodeWidth / 2, origin.y + nodeHeight / 2, { zoom });
  }, [origin, nodeWidth, nodeHeight, viewportInitialized, width, height, visible, setCenter, zoom]);

  useLayoutEffect(() => {
    if (!visible) return;
    const element = body.current;
    const sync = () => setBodyHeight(element.offsetHeight);
    const observer = new ResizeObserver(sync);
    observer.observe(element);
    sync();
    return () => observer.disconnect();
  }, [visible]);

  useLayoutEffect(() => {
    if (visible && !focused.current) {
      focused.current = true;
      body.current.focus({ preventScroll: true });
    }
  }, [visible]);

  if (!position) return null;
  const { side, arrow, maxHeight, ...box } = position;
  const { name, kind, description, source, facts, warning, change, record, reasoning } = detail;
  return (
    <div className="workflow-inspector nopan nowheel" data-placement={side}
      style={{ ...box, "--workflow-inspector-arrow": arrow === undefined ? undefined : arrow + "px" }}>
      <section ref={body} className="workflow-inspector-body" id={inspectorId} role="dialog"
        aria-labelledby={inspectorId + "-title"} tabIndex={-1} style={{ maxHeight }}>
        <header className="workflow-inspector-title">
          <div>
            <h3 id={inspectorId + "-title"}>{name}</h3>
            <span className="muted">{[kind, change].filter(Boolean).join(" · ")}</span>
          </div>
          <button type="button" className="secondary workflow-inspector-close" onClick={onClose}
            aria-label={text("workflowNodeClose")}>×</button>
        </header>
        <p className="workflow-inspector-description">{description}</p>
        {reasoning && <label className="workflow-field nodrag">
          <span>{text("reasoning")}</span>
          <select value={reasoning.value} disabled={reasoning.disabled}
            onChange={event => reasoning.change(event.target.value)}>
            {!reasoning.options.some(o => o.value === reasoning.value) &&
              <option disabled value={reasoning.value}>{text("workflowReasoningUnsupported")}</option>}
            {reasoning.options.map(o => <option key={o.value} value={o.value}>{text(o.key)}</option>)}
          </select>
        </label>}
        {source && <SourcePreview key={source.path ?? source.label} source={source} text={text} />}
        {facts.length > 0 && <dl className="workflow-inspector-facts">
          {facts.map(([label, value], index) => <Fragment key={index}><dt>{label}</dt><dd>{value}</dd></Fragment>)}
        </dl>}
        {warning && <p className="workflow-inspector-error">{warning}</p>}
        {record && <details className="workflow-inspector-record">
          <summary>{text("workflowNodeRecord")} · {record.status}</summary>
          {record.error && <p className="workflow-inspector-error">{record.error}</p>}
          <pre>{record.values}</pre>
          {record.media.map((name) => <button key={name} type="button" className="secondary"
            onClick={() => record.saveMedia(name)}>{text("workflowTestDownloadMedia")} · {name}</button>)}
        </details>}
      </section>
    </div>
  );
}

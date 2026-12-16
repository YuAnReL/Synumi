const cardWidth = 152;
const cardHeight = 60;
const portSpacing = 16;
const columnGap = 72;
const rowGap = 24;
const fields = ["text", "audio", "vision", "file", "document"];
const executionPort = "execution";

export function positionInspector(node, canvas, contentHeight) {
  const { left, right, top, bottom } = node;
  const { width, height } = canvas;
  const inset = 10;
  const gap = 11;
  const maxWidth = 340;
  const clamp = (value, min, max) => Math.max(min, Math.min(value, max));
  if (width <= inset * 2 || height <= inset * 2 || right < 0 || left > width || bottom < 0 || top > height) return null;

  const maxHeight = Math.min(360, height - 2 * inset);
  const centerX = (left + right) / 2;
  const centerY = (top + bottom) / 2;
  const roomRight = width - inset - right - gap;
  const roomLeft = left - inset - gap;
  if (Math.max(roomRight, roomLeft) >= 196) {
    const side = roomRight >= Math.min(maxWidth, roomLeft) ? "right" : "left";
    const panelWidth = Math.min(maxWidth, side === "right" ? roomRight : roomLeft);
    const panelHeight = Math.min(contentHeight || 180, maxHeight);
    const y = clamp(centerY - 32, inset, height - inset - panelHeight);
    return { side, width: panelWidth, maxHeight, top: y,
      left: side === "right" ? right + gap : left - gap - panelWidth,
      arrow: clamp(centerY - y, 13, panelHeight - 13) };
  }

  const panelWidth = Math.min(maxWidth, width - 2 * inset);
  const x = clamp(centerX - panelWidth / 2, inset, width - inset - panelWidth);
  const roomBelow = height - inset - bottom - gap;
  const roomAbove = top - inset - gap;
  const available = Math.max(roomBelow, roomAbove);
  if (available < 120) {
    return { side: "overlay", width: panelWidth, maxHeight, top: inset, left: x };
  }
  const side = roomBelow >= roomAbove ? "below" : "above";
  const limit = Math.min(maxHeight, available);
  return { side, width: panelWidth, maxHeight: limit, left: x,
    top: side === "below" ? bottom + gap : top - gap - Math.min(contentHeight || 180, limit),
    arrow: clamp(centerX - x, 13, panelWidth - 13) };
}

export function runPath(steps = []) {
  const visited = steps.filter((step) => step.status !== "skipped");
  return new Set(visited.slice(0, -1).map((step, index) =>
    JSON.stringify([step.id, visited[index + 1].id])));
}

export function topologyKey({ nodes, routes, wires }) {
  return JSON.stringify([
    nodes.map(({ id }) => id).sort(),
    routes.map(({ from, to, exit }) => JSON.stringify([from, to, exit ?? null])).sort(),
    wires.map(({ from, to, field }) => JSON.stringify([from, to, field])).sort(),
  ]);
}

export function buildGraph({ nodes, routes, wires }) {
  const cards = new Map(nodes.map(({ id }) => [id, {
    id, inputs: new Set(), outputs: new Set(), next: [], incoming: 0, depth: 0,
  }]));
  const connections = new Map();
  function connection(from, to) {
    const key = JSON.stringify([from, to]);
    if (!connections.has(key)) {
      connections.set(key, { from, to, carriesExecution: false, exits: [], fields: new Set() });
    }
    return connections.get(key);
  }

  for (const { from, to, exit } of routes) {
    const pair = connection(from, to);
    pair.carriesExecution = true;
    if (exit) pair.exits.push(exit);
    cards.get(from).next.push(cards.get(to));
    cards.get(to).incoming++;
  }
  for (const { from, to, field } of wires) connection(from, to).fields.add(field);

  const edges = [];
  for (const [id, { from, to, carriesExecution, exits, fields: linkedFields }] of connections) {
    const modalities = fields.filter((field) => linkedFields.has(field));
    const port = modalities.join("+") || executionPort;
    cards.get(from).outputs.add(port);
    cards.get(to).inputs.add(port);
    edges.push({
      id, source: from, target: to, sourceHandle: port, targetHandle: port,
      modalities, carriesExecution, label: exits.sort().join(" / "),
    });
  }

  const queue = [...cards.values()].filter(({ incoming }) => incoming === 0);
  const columns = [];
  for (const card of queue) {
    (columns[card.depth] ??= []).push(card);
    for (const next of card.next) {
      next.depth = Math.max(next.depth, card.depth + 1);
      if (--next.incoming === 0) queue.push(next);
    }
  }

  const sortedPorts = (values) => [...values].sort();
  const positions = new Map();
  for (const [depth, column] of columns.entries()) {
    const heights = column.map((card) => Math.max(cardHeight,
      (Math.max(card.inputs.size, card.outputs.size) + 1) * portSpacing));
    const columnHeight = heights.reduce((total, height) => total + height, rowGap * (heights.length - 1));
    const x = depth * (cardWidth + columnGap);
    let y = -columnHeight / 2;
    for (const [index, card] of column.entries()) {
      const height = heights[index];
      positions.set(card.id, {
        position: { x, y },
        initialWidth: cardWidth,
        initialHeight: height,
        style: { width: cardWidth, height },
        inputs: sortedPorts(card.inputs),
        outputs: sortedPorts(card.outputs),
      });
      y += height + rowGap;
    }
  }
  return { positions, edges };
}

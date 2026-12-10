const cardWidth = 208;
const cardHeight = 76;
const portWidth = 52;
const columnGap = 36;
const rowGap = 46;
const fields = ["text", "audio", "vision"];
const executionPort = "execution";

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
  const rows = [];
  for (const card of queue) {
    (rows[card.depth] ??= []).push(card);
    for (const next of card.next) {
      next.depth = Math.max(next.depth, card.depth + 1);
      if (--next.incoming === 0) queue.push(next);
    }
  }

  const sortedPorts = (values) => [...values].sort();
  const positions = new Map();
  for (const [depth, row] of rows.entries()) {
    const sizes = row.map((card) => Math.max(cardWidth, Math.max(card.inputs.size, card.outputs.size) * portWidth));
    const width = sizes.reduce((total, size) => total + size, columnGap * (sizes.length - 1));
    let x = -width / 2;
    for (const [index, card] of row.entries()) {
      const inputs = sortedPorts(card.inputs);
      const outputs = sortedPorts(card.outputs);
      positions.set(card.id, {
        position: { x, y: depth * (cardHeight + rowGap) },
        style: { width: sizes[index], height: cardHeight },
        inputs, outputs,
      });
      x += sizes[index] + columnGap;
    }
  }
  return { positions, edges };
}

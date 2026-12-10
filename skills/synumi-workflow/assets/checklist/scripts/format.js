function run(input, parameters) {
  const limit = parameters.max_items;
  if (!Number.isInteger(limit) || limit < 1 || limit > 50) {
    throw new Error("Maximum items must be a whole number from 1 to 50.");
  }
  const items = input.text.split(/\r?\n/)
    .map(line => line.trim().replace(/^(?:[-*•]|\d+[.)])\s+/u, ""))
    .filter(Boolean)
    .slice(0, limit);
  const list = items.map((item, index) => {
    const marker = parameters.format === "numbered" ? `${index + 1}.` : "-";
    return `${marker} ${item}`;
  });
  return { text: list.join("\n") || "No checklist items." };
}

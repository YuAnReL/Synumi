function run(input) {
  const { blocks } = synumi.extractDocument(input.file);
  const lines = blocks.map((block) => {
    if (block.type === "page") return "[" + block.page + "]\n" + block.text;
    if (block.type === "table") return block.rows.map((row) => row.join("\t")).join("\n");
    if (block.type === "row") {
      return block.sheet + " [" + block.row + "]\t" + block.cells.map((cell) => cell.value ?? "").join("\t");
    }
    return block.text;
  });
  return { text: lines.join("\n") };
}

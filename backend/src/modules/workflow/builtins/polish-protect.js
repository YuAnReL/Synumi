function run(input) {
  const draft = input.text;
  if (typeof draft !== "string" || !draft.trim()) throw new Error("A draft is required.");
  let marker = "__SYNUMI_LITERAL_";
  while (draft.includes(marker)) marker += "_";
  const leading = draft.match(/^\s*/)[0];
  const trailing = draft.match(/\s*$/)[0];
  const literals = [];
  const protect = (text) => marker + (literals.push(text) - 1) + "__";
  const literalPattern = /(\x60+)[^\r\n]*?\1|https?:\/\/[^\s<>]+|(?:\b[A-Za-z]:[\\/]|\.{1,2}[\\/]|(?<![\p{L}\p{N}_])\/)[\p{L}\p{N}_./\\-]+|(?<![\p{L}\p{N}_-])[\p{L}\p{N}_-]+(?:[./\\][\p{L}\p{N}_-]+)*\.(?:py|js|ts|tsx|jsx|json|toml|yaml|yml|md|txt|css|html|sql|sh)(?![\p{L}\p{N}_])/gu;
  const fence = /^[ \t]{0,3}(\x60{3,}|~{3,})[^\r\n]*(?:\r?\n|$)/gm;
  const text = draft.trimEnd().slice(leading.length);
  const chunks = [];
  let start = 0;
  for (let opening = fence.exec(text); opening; opening = fence.exec(text)) {
    chunks.push(text.slice(start, opening.index).replace(literalPattern, protect));
    let closing = fence.exec(text);
    while (closing && (closing[1][0] !== opening[1][0] || closing[1].length < opening[1].length ||
      text.slice(closing.index + closing[0].indexOf(closing[1]) + closing[1].length, fence.lastIndex).trim())) {
      closing = fence.exec(text);
    }
    const end = closing ? fence.lastIndex : text.length;
    const block = text.slice(opening.index, end);
    const newline = block.match(/\r?\n$/)?.[0] ?? "";
    chunks.push(protect(block.slice(0, block.length - newline.length)) + newline);
    start = end;
    if (!closing) break;
  }
  chunks.push(text.slice(start).replace(literalPattern, protect));
  synumi.writeText(".synumi-polish-draft.json", JSON.stringify({ marker, literals, leading, trailing }));
  return { text: chunks.join("") };
}

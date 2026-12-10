function run(input) {
  const { marker, literals, leading, trailing } = JSON.parse(synumi.readText(".synumi-polish-draft.json"));
  const text = input.text?.trim();
  if (!text) throw new Error("The model returned an empty suggestion.");
  const pattern = new RegExp(marker + "\\d+__", "g");
  const tokens = text.match(pattern) ?? [];
  if (text.split(marker).length !== literals.length + 1 || tokens.length !== literals.length ||
    tokens.some((token, index) => token !== marker + index + "__")) {
    throw new Error("The model changed protected content.");
  }
  let next = 0;
  const result = text.replace(pattern, () => literals[next++]);
  return { text: leading + result + trailing };
}

async function run(input) {
  const image = await input.read("provided", "image");
  const question = await input.read("provided", "text");
  const text = question.status === "ok" ? question.data.text : "请简要说明截图中的主要内容。";
  return { status: "ready", data: { vision: image.data.vision, text } };
}

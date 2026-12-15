async function run(input) {
  const source = input.hasFormInput ? "$form" : "document";
  const result = await input.read(source, "file");
  if (result.status === "ok") return { status: "ready", data: result.data };
  return {
    status: "no_match",
    missingModalities: ["file"],
    failedChecks: [{ source, modality: "file", condition: "Readable document", reason: result.reason }],
  };
}

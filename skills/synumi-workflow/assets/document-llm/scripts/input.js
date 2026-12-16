async function run(input) {
  const source = input.hasFormInput ? "$form" : "materials";
  const result = await input.read(source, "document");
  if (result.status === "ok") return { status: "ready", data: result.data };
  return {
    status: "no_match",
    missingModalities: ["document"],
    failedChecks: [
      { source, modality: "document", condition: "读取至少一份可解析的文档", reason: result.reason }
    ]
  };
}

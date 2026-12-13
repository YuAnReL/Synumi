async function run(input) {
    const form = await input.read("$form", "text");
    if (form.status === "ok") return { status: "ready", data: form.data };
    const failedChecks = [];
    let focused;
    try {
        focused = await input.read("focused");
    } catch (error) {
        if (error.code !== "permission_denied") throw error;
        focused = { status: "unavailable", code: "unreadable", reason: error.message };
    }
    if (focused.status === "ok") return { status: "ready", data: focused.data };

    failedChecks.push({
        source: "focused",
        modality: "text",
        condition: "Read a draft from the current application.",
        reason: focused.reason,
    });
    if (focused.code === "unreadable") {
        const age = input.lastCopyAgeMs;
        if (age != null && age <= 15_000) {
            const copied = await input.read("clipboard", "text");
            if (copied.status === "ok") return { status: "ready", data: copied.data };
            failedChecks.push({
                source: "clipboard",
                modality: "text",
                condition: "Read text from the clipboard.",
                reason: copied.reason,
            });
        } else {
            failedChecks.push({
                source: "clipboard",
                modality: "text",
                condition: "Copy text within 15 seconds of the shortcut.",
                reason: age == null ? "No copy event was observed." : `The last copy was ${age} ms ago.`,
            });
        }
    }
    return { status: "no_match", missingModalities: ["text"], failedChecks };
}

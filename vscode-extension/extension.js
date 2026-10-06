"use strict";

const fs = require("node:fs/promises");
const path = require("node:path");
const vscode = require("vscode");
const { startReviewServer } = require("./review-server");
const { showReview } = require("./review-dialog");

const servers = new Map();
let starting = Promise.resolve();

async function startForWorkspaces() {
  const folders = (vscode.workspace.workspaceFolders || []).filter((folder) => folder.uri.scheme === "file");
  const currentRoots = new Set(folders.map((folder) => folder.uri.fsPath));
  for (const [root, server] of servers) {
    if (!currentRoots.has(root)) {
      await server.close();
      servers.delete(root);
    }
  }
  for (const folder of folders) {
    const root = folder.uri.fsPath;
    if (servers.has(root)) continue;
    try {
      await fs.access(path.join(root, "hooks", "word_refiner.py"));
    } catch {
      continue;
    }
    servers.set(root, await startReviewServer({ workspaceRoot: root, showReview: (payload) => showReview(vscode.window, payload, vscode.env.clipboard) }));
  }
  return servers.size;
}

function queueStartup() {
  starting = starting.catch(() => {}).then(startForWorkspaces);
  return starting;
}

function activate(context) {
  context.subscriptions.push(vscode.commands.registerCommand("wordRefinerReview.enableDirect", async () => {
    try {
      const folder = vscode.workspace.workspaceFolders?.find((item) => item.uri.scheme === "file");
      if (!folder) throw new Error("Open the Word Refiner project first.");
      const adapter = path.join(folder.uri.fsPath, "hooks", "codex_adapter.py");
      await fs.access(adapter);
      await fs.chmod(adapter, 0o755);
      await queueStartup();
      const config = vscode.workspace.getConfiguration("chatgpt");
      if (config.get("cliExecutable") !== adapter) {
        const previous = config.inspect("cliExecutable")?.globalValue;
        // Moving this project's adapter must preserve the pre-Word Refiner
        // executable instead of saving the obsolete adapter path as a backup.
        if (previous !== path.join(folder.uri.fsPath, "codex_adapter.py")) {
          await context.globalState.update("previousCliExecutable", { hadValue: previous !== undefined, value: previous ?? null });
        }
        await config.update("cliExecutable", adapter, vscode.ConfigurationTarget.Global);
      }
      vscode.window.showInformationMessage("Direct refinement enabled through Codex's development-only executable setting. Run Developer: Reload Window to activate it. Word Refiner: Disable Direct Refinement restores the previous setting.");
    } catch (error) {
      vscode.window.showErrorMessage("Could not enable direct refinement: " + error.message);
    }
  }));
  context.subscriptions.push(vscode.commands.registerCommand("wordRefinerReview.disableDirect", async () => {
    try {
      const config = vscode.workspace.getConfiguration("chatgpt");
      const current = config.get("cliExecutable");
      if (typeof current === "string" && path.basename(current) === "codex_adapter.py") {
        const previous = context.globalState.get("previousCliExecutable");
        await config.update("cliExecutable", previous?.hadValue ? previous.value : undefined, vscode.ConfigurationTarget.Global);
      }
      vscode.window.showInformationMessage("Direct refinement disabled. Run Developer: Reload Window to use the restored Codex executable.");
    } catch {
      vscode.window.showErrorMessage("Could not restore the Codex executable setting. Remove chatgpt.cliExecutable from your user settings manually.");
    }
  }));
  context.subscriptions.push(vscode.commands.registerCommand("wordRefinerReview.start", async () => {
    try {
      const count = await queueStartup();
      vscode.window.showInformationMessage(count
        ? "Word Refiner is ready. Submit a Codex message to review whether to send it."
        : "Open the Word Refiner project folder in this VS Code window first.");
    } catch {
      vscode.window.showErrorMessage("Word Refiner could not start message review. Check that the project's data folder is writable.");
    }
  }));
  context.subscriptions.push(vscode.workspace.onDidChangeWorkspaceFolders(() => {
    queueStartup().catch(() => vscode.window.showErrorMessage("Word Refiner could not start message review."));
  }));
  queueStartup().catch(() => vscode.window.showErrorMessage("Word Refiner could not start message review. Run 'Word Refiner: Start Message Review' after checking the data folder."));
}

async function deactivate() {
  await starting.catch(() => {});
  await Promise.all([...servers.values()].map((server) => server.close()));
  servers.clear();
}

module.exports = { activate, deactivate };

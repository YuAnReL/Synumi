"use strict";

const { packager } = require("@electron/packager");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { createHash } = require("node:crypto");
const { createReadStream } = require("node:fs");
const manifest = require("./package.json");

async function main() {
  const platform = process.argv[2] || process.platform;
  const arch = process.argv[3] || process.arch;
  const overwrite = process.argv.slice(4).includes("--overwrite");
  const outIndex = process.argv.indexOf("--out-name", 4);
  const outName = outIndex >= 0 ? process.argv[outIndex + 1] : "electron";
  if (!outName || !/^[a-z0-9][a-z0-9-]*$/.test(outName)) throw new Error("Invalid output folder name.");
  if (!["win32", "darwin", "linux"].includes(platform) || !["x64", "arm64"].includes(arch)) throw new Error("Unsupported package target.");
  const root = path.resolve(__dirname, "../../..");
  const zipDir = process.env.WORD_REFINER_ELECTRON_ZIP_DIR;
  if (zipDir) {
    const filename = `electron-v${manifest.devDependencies.electron}-${platform}-${arch}.zip`;
    const hash = createHash("sha256");
    for await (const chunk of createReadStream(path.join(zipDir, filename))) hash.update(chunk);
    if (hash.digest("hex") !== require("electron/checksums.json")[filename]) throw new Error("Invalid runtime checksum.");
  }
  const stage = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-electron-"));
  try {
    await fs.cp(path.join(root, "backend"), path.join(stage, "backend"), { recursive: true,
      filter: (source) => !source.includes("__pycache__") && !source.endsWith(".pyc") });
    const assets = [
      "frontend/shared/json-process.js", "frontend/platforms/windows/composer.js", "frontend/platforms/windows/composer.ps1",
      "frontend/platforms/windows/focused-input.ps1",
      ...["main.js", "preload.js", "session.js", "backend-client.js", "chatgpt-account.js", "model-settings.js", "login-startup.js", "window-policy.js", "assets/tray.png",
        "tray-preload.js", "renderer/tray.html", "renderer/tray.js", "renderer/index.html", "renderer/style.css",
        "renderer/renderer.js", "renderer/review-rim.png"].map((file) => `frontend/ui/electron/${file}`),
    ];
    for (const file of assets) {
      const target = path.join(stage, file); await fs.mkdir(path.dirname(target), { recursive: true });
      await fs.copyFile(path.join(root, file), target);
    }
    await fs.writeFile(path.join(stage, "package.json"), JSON.stringify({ name: manifest.name, version: manifest.version,
      description: manifest.description, author: manifest.author, main: "frontend/ui/electron/main.js",
      desktopName: manifest.desktopName }, null, 2));
    const outputs = await packager({ dir: stage, name: "Word Refiner", electronVersion: manifest.devDependencies.electron,
      platform, arch, out: path.join(root, "dist", outName), overwrite, asar: false,
      electronZipDir: zipDir, download: { checksums: require("electron/checksums.json") },
      appBundleId: "com.wordrefiner.Companion", appCategoryType: "public.app-category.productivity",
      prune: true, quiet: true });
    if (!outputs.length) throw new Error("Output already exists. Use --overwrite to rebuild.");
    for (const output of outputs) process.stdout.write(`${output}\n`);
  } finally { await fs.rm(stage, { recursive: true, force: true }); }
}

main().catch(() => { process.stderr.write("Could not build the Electron package. Check the target, dependencies, and output folder.\n"); process.exitCode = 1; });

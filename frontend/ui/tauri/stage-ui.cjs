"use strict";

const fs = require("node:fs");
const path = require("node:path");

const source = path.join(__dirname, "../electron/renderer");
const target = path.join(__dirname, "web-dist");
const icons = path.join(__dirname, "src-tauri/icons");

function replaceOnce(html, expected, replacement) {
  if (html.split(expected).length !== 2) throw new Error(`Shared renderer changed: ${expected}`);
  return html.replace(expected, replacement);
}

fs.mkdirSync(target, { recursive: true });
const html = fs.readFileSync(path.join(source, "index.html"), "utf8");
const ipcPolicy = replaceOnce(html, "connect-src 'none'", "connect-src ipc: http://ipc.localhost");
fs.writeFileSync(path.join(target, "index.html"), replaceOnce(ipcPolicy,
  '<script src="renderer.js"></script>', '<script src="tauri-bridge.js"></script>\n  <script src="renderer.js"></script>'));
for (const file of ["renderer.js", "style.css", "review-rim.png"]) fs.copyFileSync(path.join(source, file), path.join(target, file));
fs.writeFileSync(path.join(target, "tray.html"), replaceOnce(fs.readFileSync(path.join(source, "tray.html"), "utf8"),
  "connect-src 'none'", "connect-src ipc: http://ipc.localhost"));
fs.copyFileSync(path.join(source, "tray.js"), path.join(target, "tray.js"));
fs.copyFileSync(path.join(__dirname, "tauri-bridge.js"), path.join(target, "tauri-bridge.js"));

// Windows resource compilation expects an ICO. Keep the shared art in one place.
const png = fs.readFileSync(path.join(__dirname, "../electron/assets/tray.png"));
const width = png.readUInt32BE(16), height = png.readUInt32BE(20);
if (width < 1 || width > 256 || height < 1 || height > 256) throw new Error("Invalid tray icon dimensions");
const header = Buffer.alloc(22);
header.writeUInt16LE(1, 2); // Icon, one image.
header.writeUInt16LE(1, 4);
header[6] = width % 256;
header[7] = height % 256;
header.writeUInt16LE(1, 10);
header.writeUInt16LE(32, 12);
header.writeUInt32LE(png.length, 14);
header.writeUInt32LE(header.length, 18);
fs.mkdirSync(icons, { recursive: true });
fs.writeFileSync(path.join(icons, "icon.ico"), Buffer.concat([header, png]));

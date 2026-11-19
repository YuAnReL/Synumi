"use strict";

const REVIEW_SIZE = Object.freeze({ width: 624, height: 88 });

function placeCard(anchor, workArea, { width = REVIEW_SIZE.width, height = REVIEW_SIZE.height, gap = 12 } = {}) {
  width = Math.min(width, workArea.width); height = Math.min(height, workArea.height);
  const clamp = (value, low, high) => Math.max(low, Math.min(value, high));
  const x = anchor ? anchor.x + anchor.width - width : workArea.x + (workArea.width - width) / 2;
  let y = anchor ? anchor.y - height - gap : workArea.y + (workArea.height - height) / 2;
  if (anchor && y < workArea.y) y = anchor.y + anchor.height + gap;
  return { x: Math.round(clamp(x, workArea.x, workArea.x + workArea.width - width)),
    y: Math.round(clamp(y, workArea.y, workArea.y + workArea.height - height)), width, height };
}

function trustedSender(event, window, url) {
  return Boolean(window && !window.isDestroyed() && event.sender === window.webContents &&
    event.senderFrame === window.webContents.mainFrame && event.senderFrame?.url === url);
}

function nativeScope(window, platform = process.platform, pid = process.pid) {
  if (platform !== "win32" || !window || window.isDestroyed()) return undefined;
  const buffer = window.getNativeWindowHandle();
  return { process_id: pid, window_handle: (buffer.length === 8 ? buffer.readBigUInt64LE() : BigInt(buffer.readUInt32LE())).toString() };
}

function securePreferences(preload) {
  return { preload, nodeIntegration: false, contextIsolation: true, sandbox: true, webSecurity: true };
}

module.exports = { REVIEW_SIZE, placeCard, trustedSender, nativeScope, securePreferences };

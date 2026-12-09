import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import duck from "../src/assets/duck.json" with { type: "json" };

const cli = fileURLToPath(import.meta.resolve("@tauri-apps/cli/tauri.js"));
function exportIcons(source, directory, ...options) {
  execFileSync(process.execPath, [cli, "icon", source, "-o", directory, ...options], { stdio: "pipe" });
}

const size = 1024;
const width = duck.rows[0].length;
const height = duck.rows.length;
const cell = Math.floor(800 / Math.max(width, height));
const left = (size - width * cell) / 2;
const top = (size - height * cell) / 2;
const pixels = duck.rows.flatMap((row, y) =>
  Array.from(row, (ch, x) =>
    ch === "." ? "" : `<rect x="${x}" y="${y}" width="1" height="1" fill="${duck.colors[ch]}"/>`,
  ),
);
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
  <rect width="${size}" height="${size}" fill="#fffdf7"/>
  <g transform="translate(${left} ${top}) scale(${cell})" shape-rendering="crispEdges">${pixels.join("")}</g>
</svg>`;

const staging = mkdtempSync(join(tmpdir(), "ruddy-icons-"));
try {
  const source = join(staging, "duck.svg");
  const desktop = join(staging, "desktop");
  const mac = join(staging, "mac");
  writeFileSync(source, svg);
  exportIcons(source, desktop);
  exportIcons(source, staging, "-p", String(size));

  // The macOS template expects the full square artwork beside it.
  const master = join(staging, "app-icon.png");
  copyFileSync(join(staging, `${size}x${size}.png`), master);
  const template = join(staging, "app-icon-macos.svg");
  copyFileSync("app-icon-macos.svg", template);
  exportIcons(template, mac);

  const destination = "src-tauri/icons";
  mkdirSync(destination, { recursive: true });
  for (const entry of readdirSync(desktop, { withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const folder = entry.name === "icon.icns" ? mac : desktop;
    copyFileSync(join(folder, entry.name), join(destination, entry.name));
  }
  copyFileSync(master, "app-icon.png");
} finally {
  rmSync(staging, { recursive: true, force: true });
}

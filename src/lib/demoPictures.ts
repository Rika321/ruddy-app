// Sample pictures for the browser preview. They are drawn here, since the preview has no files to load:
// each stands in for a screenshot an agent took, or an image file it read.

import type { Picture } from "./types";

/** left, top, width, height in hundredths of the picture's width and height; fill; corner radius; "up" for an arrowhead. */
type Shape = [number, number, number, number, string, number?, "up"?];

function drawing(background: string, shapes: Shape[]): string {
  const marks = shapes.map(([left, top, width, height, fill, radius = 0, kind]) => {
    // The drawing is 160 by 100, so widths are stretched and heights are used as they are.
    const x = left * 1.6;
    const w = width * 1.6;
    if (kind === "up") return `<path d="M${x + w / 2} ${top}L${x + w} ${top + height}H${x}Z" fill="${fill}"/>`;
    return `<rect x="${x}" y="${top}" width="${w}" height="${height}" rx="${radius * 1.6}" fill="${fill}"/>`;
  });
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="800" viewBox="0 0 160 100">` +
    `<rect width="160" height="100" fill="${background}"/>${marks.join("")}</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

const MUSTARD = "#e9b949";
const INK = "#33271b";

const LIGHT = { page: "#fff8e8", surface: "#fffdf7", inset: "#fff8e8", bubble: "#f8e9bf", text: "#decfaf", edge: "#9a825f", ink: INK, band: MUSTARD };
const DARK = { page: "#211c14", surface: "#2d261b", inset: "#211c14", bubble: "#4b3c20", text: "#6c5834", edge: "#8b7b59", ink: "#fbf3dd", band: "#4b3c20" };
type Palette = typeof LIGHT;

/** The composer at the foot of a thread, with its send arrow. */
function composer(c: Palette): string {
  return drawing(c.surface, [
    [52, 12, 40, 14, c.bubble, 3],
    [8, 36, 56, 4, c.text, 2],
    [8, 45, 40, 4, c.text, 2],
    [6, 62, 88, 30, c.edge, 4],
    [7, 63.6, 86, 26.8, c.inset, 3.2],
    [10, 69, 30, 3.6, c.text, 1.8],
    [83, 74.5, 7, 11.2, MUSTARD, 4],
    [84.9, 77, 3.2, 3.6, INK, 0, "up"],
    [86.15, 80, 0.7, 3.4, INK],
  ]);
}

/** The whole window while a turn runs: projects on the left, the stop button beside send. */
function wholeWindow(c: Palette): string {
  return drawing(c.page, [
    [0, 0, 100, 9, c.band],
    [3, 16, 15, 4, c.bubble, 2],
    [3, 24, 15, 4, c.bubble, 2],
    [3, 32, 11, 4, c.bubble, 2],
    [23, 11.5, 75, 86, c.surface, 3],
    [62, 18, 30, 9, c.bubble, 2.5],
    [28, 34, 42, 3, c.text, 1.5],
    [28, 41, 30, 3, c.text, 1.5],
    [27, 70, 67, 23, c.edge, 3],
    [27.8, 71.3, 65.4, 20.4, c.inset, 2.4],
    [87, 80.5, 5, 8, MUSTARD, 4],
    [80.5, 80.5, 5, 8, c.edge, 4],
    [81.1, 81.5, 3.8, 6.1, c.surface, 4],
    [82.4, 83.5, 1.3, 2.1, c.ink, 0.3],
  ]);
}

/** The stop and send buttons, close up. */
function buttons(c: Palette): string {
  return drawing(c.surface, [
    [-6, 8, 112, 84, c.edge, 8],
    [-6, 11.2, 110, 77.6, c.inset, 6.4],
    [38, 26, 22, 35.2, c.edge, 12],
    [40, 29.2, 18, 28.8, c.surface, 10],
    [46.5, 39.6, 5, 8, c.ink, 1],
    [66, 26, 22, 35.2, MUSTARD, 12],
    [73.2, 33, 7.6, 9, INK, 0, "up"],
    [76.3, 41, 1.4, 12, INK],
  ]);
}

/** A design mock of the composer, as a picture file in the project. */
function mock(): string {
  return drawing("#faf1dc", [
    [7, 8.5, 86, 83, "#decfaf", 5],
    [8, 10.1, 84, 79.8, "#fffdf7", 4.2],
    [14, 20, 34, 5, "#725f48", 2],
    [14, 30, 52, 3.4, "#decfaf", 1.7],
    [14, 37, 44, 3.4, "#decfaf", 1.7],
    [14, 52, 72, 26, "#9a825f", 4],
    [15, 53.6, 70, 22.8, "#fff8e8", 3.2],
    [62.5, 59.6, 7.5, 12, "#9a825f", 5],
    [63.4, 61, 5.7, 9.1, "#fffdf7", 5],
    [65.4, 64.2, 1.7, 2.7, INK, 0.4],
    [73, 59.6, 7.5, 12, MUSTARD, 5],
  ]);
}

/**
 * A sprite an agent drew: squares on an 8 by 8 grid, 64 pixels a side, on a clear background.
 * `d` is the squares as a path, one run of a row after another.
 */
function sprite(fill: string, d: string): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="-2 -2 12 12" shape-rendering="crispEdges">` +
    `<path d="${d}" fill="${fill}"/></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

const DUCK = "#ad3b1f";

/** Where each sample picture is loaded from, by the file name its step carries. */
const SAMPLES: Record<string, string> = {
  // The six sprites of the sample thread Ruddy leads (demoTeam.ts).
  "duck-run-1.png": sprite(DUCK, "M2 1h3v1h-3zM1 2h5v1h-5zM0 3h1v1h-1zM2 3h5v3h-5zM7 4h1v1h-1zM3 6h1v1h-1zM5 6h1v1h-1z"),
  "duck-run-2.png": sprite(DUCK, "M2 1h3v1h-3zM1 2h5v1h-5zM0 3h1v1h-1zM2 3h5v3h-5zM7 4h1v1h-1zM2 6h1v1h-1zM6 6h1v1h-1z"),
  "duck-jump.png": sprite(DUCK, "M2 0h3v1h-3zM1 1h5v1h-5zM0 2h1v1h-1zM2 2h5v3h-5zM7 2h1v2h-1zM3 5h3v1h-3z"),
  "reed.png": sprite("#4f9a69", "M3 0h1v8h-1zM5 2h1v6h-1zM1 3h1v5h-1zM6 4h1v1h-1z"),
  "coin.png": sprite("#d9a520", "M3 1h2v1h-2zM2 2h4v4h-4zM3 6h2v1h-2z"),
  "cloud.png": sprite("#7f97c9", "M4 2h2v1h-2zM2 3h5v1h-5zM1 4h6v2h-6z"),
  "composer-light.jpg": composer(LIGHT),
  "composer-dark.jpg": composer(DARK),
  "composer-running.png": mock(),
  "window-light.jpg": wholeWindow(LIGHT),
  "window-dark.jpg": wholeWindow(DARK),
  "buttons-light.jpg": buttons(LIGHT),
  "buttons-dark.jpg": buttons(DARK),
};

/** Whether there is a drawing for a file of this name. */
export function hasSample(file: string): boolean {
  return file in SAMPLES;
}

/** A file that is not among the samples has nothing to load, as with a picture the app no longer keeps. */
export function sampleUrl(picture: Picture): string {
  return SAMPLES[picture.file] ?? "data:image/png;base64,AAAA";
}

/** What a step carries of a sample picture. Screenshots come back as JPEGs of the page, 1280 by 800. */
export function sample(file: string, kilobytes: number, width = 1280, height = 800): Picture {
  return {
    file,
    mediaType: file.endsWith(".png") ? "image/png" : "image/jpeg",
    width,
    height,
    bytes: kilobytes * 1024,
  };
}

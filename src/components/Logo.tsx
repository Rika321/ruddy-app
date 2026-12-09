import duck from "../assets/duck.json";

const FILL: Record<string, string> = duck.colors;

/** The drawing with a one-cell ring round it ("o"), which the dark theme fills
    so the dark cap does not sink into a dark background. */
function withEdge(rows: string[]): string[] {
  const blank = ".".repeat(rows[0].length + 2);
  const grid = [blank, ...rows.map((row) => `.${row}.`), blank];
  const filled = (x: number, y: number) => (grid[y]?.[x] ?? ".") !== ".";
  return grid.map((row, y) =>
    [...row]
      .map((ch, x) =>
        ch === "." && (filled(x - 1, y) || filled(x + 1, y) || filled(x, y - 1) || filled(x, y + 1)) ? "o" : ch,
      )
      .join(""),
  );
}

/** One path per letter, made of the row runs of that letter. */
function paths(rows: string[]): [string, string][] {
  const out = new Map<string, string>();
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; ) {
      const ch = row[x];
      let end = x + 1;
      while (row[end] === ch) end++;
      if (ch !== ".") out.set(ch, `${out.get(ch) ?? ""}M${x} ${y}h${end - x}v1h${x - end}z`);
      x = end;
    }
  });
  return [...out];
}

const ROWS = withEdge(duck.rows);
const WIDTH = ROWS[0].length;
const HEIGHT = ROWS.length;
const PATHS = paths(ROWS);

/** Ruddy's pixel duck. `cell` is the size of one pixel in CSS pixels; keep it a
    whole number so every cell lands on whole screen pixels. */
export function Logo({ cell = 2 }: { cell?: number }) {
  return (
    <svg
      className="logo"
      viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
      width={WIDTH * cell}
      height={HEIGHT * cell}
      aria-hidden="true"
    >
      {PATHS.map(([ch, d]) =>
        ch === "o" ? <path key={ch} className="edge" d={d} /> : <path key={ch} fill={FILL[ch]} d={d} />,
      )}
    </svg>
  );
}

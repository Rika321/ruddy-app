import "../apps.css";

/** An app on the computer, drawn as a tile with its first letter, coloured by its name. */
const TILES = ["var(--tile-b)", "var(--tile-c)", "var(--tile-d)"];

export function AppTile({ name, size = 16 }: { name: string; size?: number }) {
  const letter = (name.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase();
  let hash = 0;
  for (const char of name.toLowerCase()) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return (
    <span
      className="app-tile"
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        // A small tile keeps its letter readable.
        fontSize: size <= 16 ? 10 : size <= 24 ? 12 : Math.round(size * 0.45),
        borderRadius: Math.round(size * 0.26),
        background: TILES[hash % TILES.length],
      }}
    >
      {letter}
    </span>
  );
}

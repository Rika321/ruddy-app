import { hash } from "../lib/format";

// Four 8×8 creatures from the mock. Each rect is [x, y, width, height, part]:
// "k" is the body, "e" the eyes.
type Rect = [number, number, number, number, "k" | "e"];

const CREATURES: Rect[][] = [
  [
    [3, 0, 2, 2, "k"],
    [1, 2, 6, 4, "k"],
    [2, 3, 1, 1, "e"],
    [5, 3, 1, 1, "e"],
    [2, 6, 1, 2, "k"],
    [5, 6, 1, 2, "k"],
  ],
  [
    [1, 1, 2, 2, "k"],
    [5, 1, 2, 2, "k"],
    [1, 2, 6, 4, "k"],
    [2, 3, 1, 1, "e"],
    [5, 3, 1, 1, "e"],
    [3, 6, 2, 1, "k"],
  ],
  [
    [2, 1, 4, 1, "k"],
    [1, 2, 6, 4, "k"],
    [2, 4, 1, 1, "e"],
    [5, 4, 1, 1, "e"],
    [1, 6, 1, 1, "k"],
    [3, 6, 2, 1, "k"],
    [6, 6, 1, 1, "k"],
  ],
  [
    [1, 1, 2, 2, "k"],
    [5, 1, 2, 2, "k"],
    [1, 3, 6, 3, "k"],
    [2, 4, 4, 1, "e"],
    [1, 6, 2, 1, "k"],
    [5, 6, 2, 1, "k"],
  ],
];

/** A project's pixel creature. The same seed always gives the same one. */
export function Avatar({ seed, size = 36, round = false }: { seed: string; size?: number; round?: boolean }) {
  const h = hash(seed);
  const creature = CREATURES[h % CREATURES.length];
  const tile = (h >>> 3) % 4;
  return (
    <span className={round ? "avatar round" : "avatar"} style={size === 36 ? undefined : { width: size, height: size }}>
      <svg viewBox="0 0 8 8" width={size} height={size} aria-hidden="true">
        <rect width="8" height="8" className={`t${tile}`} />
        {creature.map(([x, y, width, height, part], index) => (
          <rect key={index} x={x} y={y} width={width} height={height} className={part} />
        ))}
      </svg>
    </span>
  );
}

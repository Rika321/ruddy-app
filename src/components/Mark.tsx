/** A small line mark on the team's controls: add, take off, picked, back. */
export function Mark({ name, size }: { name: "plus" | "close" | "check" | "back"; size: number }) {
  const paths = { plus: "M12 5v14M5 12h14", close: "M6 6l12 12M18 6 6 18", check: "m5 12.5 4.5 4.5L19 7.5", back: "m15 6-6 6 6 6" };
  return (
    <svg className="tp-mark" viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={paths[name]} />
    </svg>
  );
}

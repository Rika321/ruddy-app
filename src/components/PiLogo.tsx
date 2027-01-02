import { useId } from "react";
import { piMark } from "../lib/piLogos";
import type { PiShape } from "../lib/piLogos";

// Most provider outlines from LobeHub Icons (MIT, github.com/lobehub/lobe-icons); piLogos.ts names each one's source.

/** The same attributes, with every `url(#id)` among them pointing at this copy's own defs. */
function own<T extends object>(uid: string, attributes: T): T {
  return Object.fromEntries(
    Object.entries(attributes).map(([key, value]) => [key, typeof value === "string" ? value.replace(/url\(#/g, `url(#${uid}-`) : value]),
  ) as T;
}

function Shapes({ shapes, uid }: { shapes: PiShape[]; uid: string }) {
  return shapes.map((shape, i) => {
    switch (shape.tag) {
      case "g": {
        const { tag: _, shapes: inside, ...rest } = shape;
        return (
          <g key={i} {...own(uid, rest)}>
            <Shapes shapes={inside} uid={uid} />
          </g>
        );
      }
      case "path": {
        const { tag: _, ...rest } = shape;
        return <path key={i} {...own(uid, rest)} />;
      }
      case "circle": {
        const { tag: _, ...rest } = shape;
        return <circle key={i} {...own(uid, rest)} />;
      }
      case "rect": {
        const { tag: _, ...rest } = shape;
        return <rect key={i} {...own(uid, rest)} />;
      }
    }
  });
}

/** Decorative: the provider's name is always written next to it. An id that is not known gets a plug. */
export function PiLogo({ id, big }: { id: string; big?: boolean }) {
  // The open provider is drawn twice, in the list and at the top, so each copy needs ids of its own.
  const uid = `pi${useId().replace(/[^\w-]/g, "")}`;
  const { size, gradients = [], clips = [], shapes } = piMark(id);
  const across = big ? size.header : size.list;
  return (
    <svg className="pip-logo" viewBox="0 0 24 24" width={across} height={across} aria-hidden="true">
      {(gradients.length > 0 || clips.length > 0) && (
        <defs>
          {gradients.map(({ id: name, stops, ...rest }) => (
            <linearGradient key={name} id={`${uid}-${name}`} {...own(uid, rest)}>
              {stops.map((stop, i) => (
                <stop key={i} {...stop} />
              ))}
            </linearGradient>
          ))}
          {clips.map(({ id: name, shapes: inside, ...rest }) => (
            <clipPath key={name} id={`${uid}-${name}`} {...own(uid, rest)}>
              <Shapes shapes={inside} uid={uid} />
            </clipPath>
          ))}
        </defs>
      )}
      <Shapes shapes={shapes} uid={uid} />
    </svg>
  );
}

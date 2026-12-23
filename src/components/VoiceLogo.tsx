import { useId } from "react";
import { isMac } from "../lib/platform";

/*
 * The marks of what can listen, in their own colours. The brands' paths are LobeHub Icons' (MIT,
 * github.com/lobehub/lobe-icons), all on a 24 × 24 grid; the link for a server of your own is Ruddy's.
 */

const APPLE =
  "M11.932 6.908c.95 0 2.727-1.291 4.595-1.1.782.032 2.976.316 4.388 2.38-.113.069-2.622 1.528-2.593 4.565.034 3.617 3.166 4.828 3.221 4.85-.029.086-.506 1.723-1.658 3.416-1.002 1.463-2.039 2.919-3.675 2.95-1.606.03-2.125-.955-3.96-.955s-2.409.923-3.931.984c-1.581.06-2.78-1.58-3.79-3.037-2.065-2.98-3.64-8.422-1.527-12.087 1.051-1.824 2.93-2.98 4.969-3.009 1.549-.032 3.011 1.043 3.96 1.043zM16.552 0c.153 1.407-.411 2.817-1.251 3.833-.837 1.013-2.214 1.804-3.555 1.7-.185-1.378.495-2.814 1.27-3.712C13.883.805 15.346.05 16.553 0z";

/** The apple's stripes, top to bottom: colour, y, height. */
const STRIPES: [string, number, number][] = [
  ["#61BB46", 0, 10.5],
  ["#FDB827", 10.5, 2.7],
  ["#F5821F", 13.2, 2.7],
  ["#E03A3E", 15.9, 2.7],
  ["#963D97", 18.6, 2.7],
  ["#009DDC", 21.3, 2.7],
];

const PANES: [string, string][] = [
  ["#F25022", "M11.49 2H2v9.492h9.492V2h-.002z"],
  ["#7FBA00", "M22 2h-9.492v9.492H22V2z"],
  ["#00A4EF", "M11.49 12.508H2V22h9.492v-9.492h-.002z"],
  ["#FFB900", "M22 12.508h-9.492V22H22v-9.492z"],
];

const OPENAI =
  "M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z";

const GROQ =
  "M12.036 2c-3.853-.035-7 3-7.036 6.781-.035 3.782 3.055 6.872 6.908 6.907h2.42v-2.566h-2.292c-2.407.028-4.38-1.866-4.408-4.23-.029-2.362 1.901-4.298 4.308-4.326h.1c2.407 0 4.358 1.915 4.365 4.278v6.305c0 2.342-1.944 4.25-4.323 4.279a4.375 4.375 0 01-3.033-1.252l-1.851 1.818A7 7 0 0012.029 22h.092c3.803-.056 6.858-3.083 6.879-6.816v-6.5C18.907 4.963 15.817 2 12.036 2z";

const GEMINI =
  "M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z";

/** What fades over the spark's blue: colour, line it runs along, where it is gone. */
const FADES = [
  { color: "#08B962", x1: 7, x2: 11, y1: 15.5, y2: 12, end: 1 },
  { color: "#F94543", x1: 8, x2: 11.5, y1: 5.5, y2: 11, end: 1 },
  { color: "#FABC12", x1: 3.5, x2: 17.5, y1: 13.5, y2: 12, end: 0.46 },
];

const SILICONFLOW =
  "M22.956 6.521H12.522c-.577 0-1.044.468-1.044 1.044v3.13c0 .577-.466 1.044-1.043 1.044H1.044c-.577 0-1.044.467-1.044 1.044v4.174C0 17.533.467 18 1.044 18h10.434c.577 0 1.044-.467 1.044-1.043v-3.13c0-.578.466-1.044 1.043-1.044h9.391c.577 0 1.044-.467 1.044-1.044V7.565c0-.576-.467-1.044-1.044-1.044z";

function drawing(id: string, uid: string) {
  switch (id) {
    case "system":
      if (!isMac) return PANES.map(([fill, d]) => <path key={fill} fill={fill} d={d} />);
      return (
        <>
          <defs>
            <clipPath id={`${uid}-apple`}>
              <path d={APPLE} />
            </clipPath>
          </defs>
          <g clipPath={`url(#${uid}-apple)`}>
            {STRIPES.map(([fill, y, height]) => (
              <rect key={fill} fill={fill} x={0} y={y} width={24} height={height} />
            ))}
          </g>
        </>
      );
    case "openai":
      return <path fillRule="evenodd" fill="#10A37F" d={OPENAI} />;
    case "groq":
      return <path fillRule="evenodd" fill="#F55036" d={GROQ} />;
    case "gemini":
      return (
        <>
          <defs>
            {FADES.map(({ color, end, ...line }, at) => (
              <linearGradient key={color} id={`${uid}-fade${at}`} gradientUnits="userSpaceOnUse" {...line}>
                <stop stopColor={color} />
                <stop offset={end} stopColor={color} stopOpacity={0} />
              </linearGradient>
            ))}
          </defs>
          <path fill="#3186FF" d={GEMINI} />
          {FADES.map(({ color }, at) => (
            <path key={color} fill={`url(#${uid}-fade${at})`} d={GEMINI} />
          ))}
        </>
      );
    case "siliconflow":
      return <path fillRule="evenodd" clipRule="evenodd" fill="var(--vo-siliconflow, #6E29F6)" d={SILICONFLOW} />;
    case "custom":
      return (
        <g transform="rotate(-45 12 12)" fill="none" strokeWidth={2.6} strokeLinecap="round" strokeLinejoin="round">
          <path stroke="#2B85D8" d="M7.5 16.2H5.7a4.2 4.2 0 010-8.4h4.6a4.2 4.2 0 014.2 4.2" />
          <path stroke="#10A37F" d="M16.5 7.8h1.8a4.2 4.2 0 010 8.4h-4.6a4.2 4.2 0 01-4.2-4.2" />
        </g>
      );
    default:
      return null;
  }
}

/** Decorative: the provider's name is always written next to it. One without a mark gets its first letter. */
export function VoiceLogo({ id, name, size = 20 }: { id: string; name: string; size?: number }) {
  // Only what is safe inside url(#…): React puts punctuation round its ids.
  const uid = `vo${useId().replace(/[^\w-]/g, "")}`;
  const marks = drawing(id, uid);
  if (!marks) return <span className="vo-letters">{(name || id).slice(0, 1).toUpperCase()}</span>;
  return (
    <svg className="vo-logo" viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      {marks}
    </svg>
  );
}

import { useId } from "react";
import { isMac } from "../lib/platform";
import { AgentLogo } from "./AgentLogo";
import { iconShape } from "./Icon";

// Apple, Gemini and SiliconFlow outlines from LobeHub Icons (MIT, github.com/lobehub/lobe-icons).
const APPLE =
  "M11.932 6.908c.95 0 2.727-1.291 4.595-1.1.782.032 2.976.316 4.388 2.38-.113.069-2.622 1.528-2.593 4.565.034 3.617 3.166 4.828 3.221 4.85-.029.086-.506 1.723-1.658 3.416-1.002 1.463-2.039 2.919-3.675 2.95-1.606.03-2.125-.955-3.96-.955s-2.409.923-3.931.984c-1.581.06-2.78-1.58-3.79-3.037-2.065-2.98-3.64-8.422-1.527-12.087 1.051-1.824 2.93-2.98 4.969-3.009 1.549-.032 3.011 1.043 3.96 1.043zM16.552 0c.153 1.407-.411 2.817-1.251 3.833-.837 1.013-2.214 1.804-3.555 1.7-.185-1.378.495-2.814 1.27-3.712C13.883.805 15.346.05 16.553 0z";

const GEMINI =
  "M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z";

const SILICONFLOW =
  "M22.956 6.521H12.522c-.577 0-1.044.468-1.044 1.044v3.13c0 .577-.466 1.044-1.043 1.044H1.044c-.577 0-1.044.467-1.044 1.044v4.174C0 17.533.467 18 1.044 18h10.434c.577 0 1.044-.467 1.044-1.043v-3.13c0-.578.466-1.044 1.043-1.044h9.391c.577 0 1.044-.467 1.044-1.044V7.565c0-.576-.467-1.044-1.044-1.044z";

// The three coloured tips blend into the blue centre. Clip once so the edges stay clean at 20px.
const GEMINI_TIPS = [
  { color: "#08B962", x1: 7, y1: 19, x2: 14, y2: 13 },
  { color: "#F94543", x1: 9, y1: 5, x2: 14, y2: 10 },
  { color: "#FABC12", x1: 2.5, y1: 12, x2: 11, y2: 11 },
];

function GeminiSpark() {
  const uid = `vo${useId().replace(/[^\w-]/g, "")}`;
  return (
    <>
      <defs>
        <clipPath id={uid}>
          <path d={GEMINI} />
        </clipPath>
        {GEMINI_TIPS.map(({ color, ...line }, i) => (
          <linearGradient key={color} id={`${uid}-${i}`} gradientUnits="userSpaceOnUse" {...line}>
            <stop stopColor={color} />
            <stop offset={1} stopColor={color} stopOpacity={0} />
          </linearGradient>
        ))}
      </defs>
      <g clipPath={`url(#${uid})`}>
        <rect width={24} height={24} fill="#3186FF" />
        {GEMINI_TIPS.map(({ color }, i) => (
          <rect key={color} width={24} height={24} fill={`url(#${uid}-${i})`} />
        ))}
      </g>
    </>
  );
}

/** Decorative: the provider's name is always written next to it. */
export function VoiceLogo({ id, name, size = 20 }: { id: string; name: string; size?: number }) {
  const props = { className: "vo-logo", width: size, height: size, "aria-hidden": true };
  switch (id) {
    case "system":
      return isMac ? (
        <svg {...props} viewBox="0 0 24 24">
          <path fill="currentColor" d={APPLE} />
        </svg>
      ) : (
        <svg {...props} viewBox="0 0 20 20">
          <path fill="var(--vo-windows)" d="M1 1h8v8H1zM11 1h8v8h-8zM1 11h8v8H1zM11 11h8v8h-8z" />
        </svg>
      );
    case "openai":
      return <AgentLogo agent="codex" size={size} />;
    case "groq":
      // The bolt on Groq's orange app icon (console.groq.com/favicon.ico).
      return (
        <svg {...props} viewBox="0 0 20 20">
          <rect x={1} y={1} width={18} height={18} rx={4.5} fill="#F43E01" />
          <path fill="white" d="M11.4 3.3 5.8 10.6l3.8.4-1 5.7 5.6-7.3-3.8-.4z" />
        </svg>
      );
    case "gemini":
      return (
        <svg {...props} viewBox="1 1 22 22">
          <GeminiSpark />
        </svg>
      );
    case "siliconflow":
      return (
        <svg {...props} viewBox="0 0 20 20">
          <rect x={1} y={1} width={18} height={18} rx={4.5} fill="var(--vo-siliconflow)" />
          {/* Fit the 24-unit step inside the badge with 2px to either side. Its centre is at (12, 12.26). */}
          <path fill="white" transform={`translate(10 10) scale(${14 / 24}) translate(-12 -12.26)`} d={SILICONFLOW} />
        </svg>
      );
    case "custom":
      return (
        <svg className="i" viewBox="0 0 24 24" style={{ width: size, height: size }} aria-hidden="true">
          {iconShape("link")}
        </svg>
      );
    default:
      return (
        <span className="vo-letters" aria-hidden="true">
          {(name || id).slice(0, 1).toUpperCase()}
        </span>
      );
  }
}

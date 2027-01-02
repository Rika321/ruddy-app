import type { ReactNode } from "react";

const SHAPES = {
  plus: <path d="M4 12h16M12 4v16" strokeWidth="2.95" />,
  back: <path d="M20.6 12H3.6M10.7 5.1l-6.4 5.6q-1.5 1.3 0 2.6l6.4 5.6" strokeWidth="2.9" />,
  forward: <path d="M4 12h15.6M13.4 5.8l5.4 5.1q1.2 1.1 0 2.2l-5.4 5.1" strokeWidth="2.9" />,
  sidebar: (
    <>
      <path className="f" d="M9.2 4v16H8c-3.7 0-5.4-1.7-5.4-5.4V9.4C2.6 5.7 4.3 4 8 4Z" />
      <path d="M9.2 4H16c3.7 0 5.4 1.7 5.4 5.4v5.2C21.4 18.3 19.7 20 16 20H9.2" />
    </>
  ),
  panel: (
    <>
      <path className="f" d="M14.8 4v16H16c3.7 0 5.4-1.7 5.4-5.4V9.4C21.4 5.7 19.7 4 16 4Z" />
      <path d="M14.8 4H8C4.3 4 2.6 5.7 2.6 9.4v5.2C2.6 18.3 4.3 20 8 20h6.8" />
    </>
  ),
  stop: <rect className="f" x="5" y="5" width="14" height="14" rx="4.2" stroke="currentColor" strokeWidth="2.8" />,
  phone: (
    <>
      <rect className="f" x="5.8" y="2.5" width="12.4" height="19" rx="4" />
      <path d="M10.5 17.5h3" strokeWidth="2.2" />
    </>
  ),
  apps: (
    <>
      <rect className="f" x="3" y="3.2" width="7" height="7" rx="2.5" strokeWidth="2.2" />
      <rect className="f" x="14" y="3" width="7" height="7" rx="2.5" transform="rotate(12 17.5 6.5)" strokeWidth="2.2" />
      <rect className="f" x="3" y="14" width="7" height="7" rx="2.5" strokeWidth="2.2" />
      <rect className="f" x="14" y="14" width="7" height="7" rx="2.5" strokeWidth="2.2" />
    </>
  ),
  send: <path className="f" d="M9 18.6v-6.1H5.6c-1.7 0-2.5-1.7-1.3-3l5.8-6a2.6 2.6 0 0 1 3.8 0l5.8 6c1.2 1.3.4 3-1.3 3H15v6.1c0 1.7-1.2 2.6-3 2.6s-3-.9-3-2.6Z" />,
  fork: <path d="M2.8 12h3.5C10.5 12 10 6 15 6h5M6.3 12C10.5 12 10 18 15 18h5M17.4 2.8 20.8 6l-3.4 3.2M17.4 14.8l3.4 3.2-3.4 3.2" strokeWidth="2.55" />,
  compose: (
    <>
      <path d="M10.2 3.8H8.4C4.7 3.8 3 5.5 3 9.2v6.3C3 19.2 4.8 21 8.5 21h6.3c3.7 0 5.4-1.7 5.4-5.4v-1.8" />
      <path className="f" d="m16.6 3.6-6.9 7a3 3 0 0 0-.8 1.5l-.6 3.6 3.6-.6a3 3 0 0 0 1.5-.8l7-6.9a2.69 2.69 0 0 0-3.8-3.8Z" strokeWidth="2.3" />
    </>
  ),
  branch: (
    <>
      <path d="M6 3v12M9 18c5.5 0 9-3.5 9-9" />
      <circle className="f" cx="18" cy="6" r="3.35" />
      <circle className="f" cx="6" cy="18" r="3.35" />
    </>
  ),
  check: <path d="M3.5 12.1 8 17q1 1.1 2 0L20.5 6.4" strokeWidth="3.15" />,
  down: <path d="m5.1 8.8 5.5 5.4q1.4 1.4 2.8 0l5.5-5.4" strokeWidth="2.9" />,
  up: <path d="m5.1 15.2 5.5-5.4q1.4-1.4 2.8 0l5.5 5.4" strokeWidth="2.9" />,
  right: <path d="m8.8 5.1 5.4 5.5q1.4 1.4 0 2.8l-5.4 5.5" strokeWidth="2.9" />,
  copy: (
    <>
      <path d="M5 15.4c-1.6-.6-2.2-1.8-2.2-4.2V7.4c0-3.2 1.4-4.6 4.6-4.6h3.8c2.4 0 3.6.6 4.2 2.2" />
      <rect className="f" x="8.3" y="8.3" width="13" height="13" rx="4.1" />
    </>
  ),
  wrap: (
    <>
      <path d="M3 4.5h18M3 10.4h14.2a3.9 3.9 0 0 1 0 7.8h-5.6M3 18.2h3.4" strokeWidth="2.3" />
      <path d="m14.2 14.7-3 2.9q-.6.6 0 1.2l3 2.9" strokeWidth="2.25" />
    </>
  ),
  file: (
    <>
      <path className="f" d="M4.8 7.2c0-3.2 1.5-4.7 4.7-4.7H13c1 0 1.8.3 2.5 1l3.2 3.2c.7.7 1 1.5 1 2.5v7.6c0 3.2-1.5 4.7-4.7 4.7H9.5c-3.2 0-4.7-1.5-4.7-4.7Z" />
      <path d="M13 2.9v3.4c0 2 1 3 3 3h3.3" strokeWidth="2.05" />
    </>
  ),
  draft: (
    <>
      <g transform="rotate(-10 12 12)">
        <path className="f" d="m15.6 3.6-10 10c-.6.6-.9 1.2-1.1 2l-.8 4a.65.65 0 0 0 .8.8l4-.8a4 4 0 0 0 2-1.1l10-10a3.46 3.46 0 0 0-4.9-4.9Z" />
        <path d="m6.8 12.6 4.7 4.7" strokeWidth="2.05" />
      </g>
    </>
  ),
  sprout: (
    <>
      <path d="M11.8 21.2v-6.3q0-2.4 1-3.6" />
      <path className="f" d="M12.1 12.1C11.5 6.7 14.7 3.3 21 3c.5 5.9-3 9.6-8.9 9.1Z" />
      <path className="f" d="M11.8 14.7C6 15.2 3 12.4 3 7.3c5.4-.4 8.8 2.3 8.8 7.4Z" />
    </>
  ),
  pencil: (
    <>
      <path className="f" d="m14.9 3.7-10.3 10a4 4 0 0 0-1.1 2l-.8 4a.7.7 0 0 0 .9.9l4-.9a4 4 0 0 0 2-1.1L19.7 8.3a3.33 3.33 0 0 0-4.8-4.6Z" />
      <path d="m13.1 5.6 4.7 4.7" strokeWidth="2.05" />
      <path d="M14 20.4h7" />
    </>
  ),
  terminal: <path d="m4 5.7 5.2 5a1.7 1.7 0 0 1 0 2.6l-5.2 5M13.2 18.6H21" strokeWidth="2.9" />,
  clock: (
    <>
      <circle className="f" cx="12" cy="12" r="8.7" strokeWidth="2.6" />
      <path d="M12 7.6v4.2q0 .6.5 1l2.8 2" strokeWidth="2.6" />
    </>
  ),
  search: (
    <>
      <path d="M15.6 15.6 20.8 20.8" strokeWidth="3.65" />
      <path d="M2.95 10.2a7.25 7.25 0 1 0 14.5 0a7.25 7.25 0 1 0 -14.5 0Z" strokeWidth="2.8" className="f" />
      <path d="M7.1 9.5q.4-1.8 2.3-2.3" strokeWidth="1.85" />
    </>
  ),
  globe: (
    <>
      <circle className="f" cx="12" cy="12" r="9.45" />
      <path d="M2.8 12h18.4M12 2.7c-5.2 4-5.2 14.6 0 18.6 5.2-4 5.2-14.6 0-18.6Z" strokeWidth="1.95" />
    </>
  ),
  helper: (
    <>
      <path d="M12 4v3" />
      <circle cx="12" cy="3.4" r="2" fill="currentColor" stroke="none" />
      <path className="f" d="M2.5 14.1c0-4.6 2.4-7 7-7h5c4.6 0 7 2.4 7 7s-2.4 6.9-7 6.9h-5c-4.6 0-7-2.3-7-6.9Z" />
      <path d="M7.6 12.7v1.5m8.8-1.5v1.5" strokeWidth="2.65" />
      <path d="M10.3 16.1q1.7 1.6 3.4 0" strokeWidth="1.8" />
    </>
  ),
  tool: <path className="f" d="M10 10.1a6.25 6.25 0 0 1 7.6-7.4l-3.2 3.2a1.5 1.5 0 0 0 0 2.1L16 9.6a1.5 1.5 0 0 0 2.1 0l3.2-3.2a6.25 6.25 0 0 1-7.4 7.6l-6.2 6.3a2.83 2.83 0 0 1-4-4Z" strokeWidth="2.35" />,
  list: (
    <>
      <path d="M11 5.6h10M11 12h10M11 18.4h10" strokeWidth="2.55" />
      <path d="m2.8 5.5 1.5 1.4L7 4.1m-4.2 7.8 1.5 1.4L7 10.5m-4.2 7.8 1.5 1.4L7 16.9" strokeWidth="2.15" />
    </>
  ),
  alert: (
    <>
      <circle className="f" cx="12" cy="12" r="9.4" />
      <path d="M12 7.3v5" strokeWidth="2.8" />
      <circle cx="12" cy="16.6" r="1.45" fill="currentColor" stroke="none" />
    </>
  ),
  close: <path d="m5.5 5.5 13 13m0-13-13 13" strokeWidth="2.9" />,
  sun: (
    <>
      <circle className="f" cx="12" cy="12" r="4.7" strokeWidth="2.35" />
      <path d="M12 1.9v1.5M12 20.6v1.5M1.9 12h1.5M20.6 12h1.5M4.85 4.85l1.1 1.1m12.1 12.1 1.1 1.1M4.85 19.15l1.1-1.1m12.1-12.1 1.1-1.1" strokeWidth="2.35" />
    </>
  ),
  moon: (
    <>
      <path className="f" d="M10.6 2.8a9.3 9.3 0 1 0 10.6 10.6A7.8 7.8 0 0 1 10.6 2.8Z" />
      <path d="M17.8 1.9c.7 3.2 1.3 3.8 4.2 4.4-2.9.7-3.5 1.3-4.2 4.3-.7-3-1.3-3.6-4.2-4.3 2.9-.6 3.5-1.2 4.2-4.4Z" fill="currentColor" strokeWidth=".65" />
    </>
  ),
  paperclip: (
    <>
      <g transform="rotate(42 12 12)" strokeWidth="2.15">
        <path d="M18.2 6.5v10.4a6.2 6.2 0 0 1-12.4 0V5.6a4.15 4.15 0 0 1 8.3 0" />
        <path className="f" d="M14.1 5.6v11.2a2.07 2.07 0 0 1-4.14 0V6.4" />
      </g>
    </>
  ),
  mic: (
    <>
      <rect className="f" x="8.3" y="2.3" width="7.4" height="11.3" rx="3.7" strokeWidth="2.3" />
      <path d="M4.3 10.2a7.7 7.7 0 0 0 15.4 0M12 18v3.6" strokeWidth="2.35" />
    </>
  ),
  screenshot: (
    <>
      <path d="M3 8V6.5Q3 3 6.5 3H8m8 0h1.5Q21 3 21 6.5V8m0 8v1.5q0 3.5-3.5 3.5H16m-8 0H6.5Q3 21 3 17.5V16" />
      <rect className="f" x="7.4" y="8.3" width="9.2" height="7.4" rx="2.4" strokeWidth="2.15" />
    </>
  ),
  pointer: (
    <>
      <path className="f" d="M3.4 5.3c-.5-1.4.5-2.4 1.9-1.9l14.8 5.8c1.3.5 1.2 2.2-.1 2.6L13.8 14l-2.2 6.1c-.4 1.3-2.1 1.3-2.6.1Z" />
      <path d="m14 14 5.7 5.7" strokeWidth="2.8" />
    </>
  ),
  mention: (
    <>
      <circle className="f" cx="11.65" cy="12" r="3.9" strokeWidth="2.2" />
      <path d="M15.55 8v5a2.9 2.9 0 0 0 5.8 0v-1a9.4 9.4 0 1 0-4.5 8" strokeWidth="2.25" />
    </>
  ),
  drop: (
    <>
      <path d="M12 2.8v11.6M6.6 9.6l4.2 4.2q1.2 1.2 2.4 0l4.2-4.2" strokeWidth="2.75" />
      <path className="f" d="M3.3 16.4v.9q0 3.5 3.7 3.5h10q3.7 0 3.7-3.5v-.9" />
    </>
  ),
  remove: (
    <>
      <path className="f" d="m5.1 6.5.8 11c.2 2.6 1.5 3.8 4.1 3.8h4c2.6 0 3.9-1.2 4.1-3.8l.8-11Z" />
      <path d="M3 6.4h18M8.4 6.1c0-2.4 1.3-3.6 3.6-3.6s3.6 1.2 3.6 3.6" />
      <path d="m9.7 11.1.3 5.3m4.3-5.3-.3 5.3" strokeWidth="2.05" />
    </>
  ),
  rows: (
    <>
      <rect className="f" x="2.8" y="3.3" width="18.4" height="6.8" rx="2.9" strokeWidth="2.25" />
      <rect className="f" x="2.8" y="13.9" width="18.4" height="6.8" rx="2.9" strokeWidth="2.25" />
    </>
  ),
  columns: (
    <>
      <rect className="f" x="3.3" y="2.8" width="6.8" height="18.4" rx="2.9" strokeWidth="2.25" />
      <rect className="f" x="13.9" y="2.8" width="6.8" height="18.4" rx="2.9" strokeWidth="2.25" />
    </>
  ),
  image: (
    <>
      <rect className="f" x="2.7" y="3.8" width="18.6" height="16.4" rx="4.9" />
      <circle cx="8.1" cy="9.1" r="1.8" fill="currentColor" stroke="none" />
      <path d="M4.4 18.6 8 15a2 2 0 0 1 2.9 0l.7.7 3.6-4a2.1 2.1 0 0 1 3-.1l3 3.1" strokeWidth="2.05" />
    </>
  ),
  code: <path d="m8.9 6.5-5 4.4a1.45 1.45 0 0 0 0 2.2l5 4.4m6.2-11 5 4.4a1.45 1.45 0 0 1 0 2.2l-5 4.4" strokeWidth="2.8" />,
  swipe: (
    <>
      <path className="f" d="M12 5.6h4.7q4.8 0 4.8 4.8v3.2q0 4.8-4.8 4.8H12Z" strokeWidth="2.2" />
      <path d="M12 5.6H7.3q-4.8 0-4.8 4.8v3.2q0 4.8 4.8 4.8H12" strokeWidth="2.2" />
      <path d="M12 2.2v19.6" strokeWidth="2.6" />
    </>
  ),
  fade: (
    <>
      <circle className="f" cx="8.8" cy="12" r="6.45" strokeWidth="2.25" />
      <circle cx="15.2" cy="12" r="6.45" strokeWidth="2.25" />
    </>
  ),
  expand: <path d="M14.1 3.6h5q1.4 0 1.4 1.4v5M9.9 20.4h-5q-1.4 0-1.4-1.4v-5M20.1 3.9l-6.4 6.4m-3.4 3.4-6.4 6.4" strokeWidth="2.6" />,
  shrink: <path d="M20.6 10h-5.2Q14 10 14 8.6V3.4M3.4 14h5.2q1.4 0 1.4 1.4v5.2M14.4 9.6l6.3-6.3M9.6 14.4l-6.3 6.3" strokeWidth="2.6" />,
  folder: (
    <>
      <path className="f" d="M2.4 8.6c0-3.3 1.5-4.8 4.8-4.8H9c1.6 0 2.3.7 3.2 1.9l.8 1h3.8c3.3 0 4.8 1.6 4.8 4.8v3.9c0 3.3-1.6 4.9-4.9 4.9H7.3c-3.3 0-4.9-1.6-4.9-4.9Z" />
      <path d="M9 13.1q3 2.8 6 0" strokeWidth="2.05" />
    </>
  ),
  play: <path className="f" d="M6.4 6.8c0-2.2 1.9-3.1 3.8-2l9 5.2c1.7 1 1.7 3 0 4l-9 5.2c-1.9 1.1-3.8.2-3.8-2Z" strokeWidth="2.6" />,
  pause: (
    <>
      <rect className="f" x="5.2" y="4.7" width="4.6" height="14.6" rx="2.2" strokeWidth="2.2" />
      <rect className="f" x="14.2" y="4.7" width="4.6" height="14.6" rx="2.2" strokeWidth="2.2" />
    </>
  ),
  sound: (
    <>
      <path className="f" d="M2.7 10.6q0-2.3 2.2-2.3h1.9l3.7-3.5c.9-.8 2.1-.4 2.1.9v12.6c0 1.3-1.2 1.7-2.1.9l-3.7-3.5H4.9q-2.2 0-2.2-2.3Z" strokeWidth="2.3" />
      <path d="M16.2 9.3q2.3 2.7 0 5.4m3-8.3q4.6 5.6 0 11.2" strokeWidth="2.05" />
    </>
  ),
  thought: (
    <>
      <path className="f" d="M8.2 15.6c-2.9 0-4.9-1.8-4.9-4.3 0-2 1.3-3.5 3.2-4 .7-2.3 2.8-3.8 5.4-3.8 2.2 0 4.1 1.1 5 2.8 2.5.2 4.3 2 4.3 4.4 0 2.6-2.1 4.6-4.9 4.6-.9 1.1-2.4 1.8-4 1.8-1.7 0-3.2-.6-4.1-1.5Z" />
      <circle cx="6.3" cy="19.2" r="1.5" />
      <circle cx="3.6" cy="21.6" r=".9" />
    </>
  ),
  quote: (
    <>
      <path className="f" d="M10.2 5.2C5.6 6.3 2.8 9.4 2.8 14.1c0 3 1.6 4.9 4 4.9a3.7 3.7 0 0 0 3.8-3.8c0-2.1-1.4-3.6-3.4-3.7.3-1.7 1.4-2.9 3.4-3.7Z" />
      <path className="f" d="M20.8 5.2c-4.6 1.1-7.4 4.2-7.4 8.9 0 3 1.6 4.9 4 4.9a3.7 3.7 0 0 0 3.8-3.8c0-2.1-1.4-3.6-3.4-3.7.3-1.7 1.4-2.9 3.4-3.7Z" />
    </>
  ),
  comment: (
    <>
      <path className="f" d="M12.1 3.4c5.8 0 9.5 3.3 9.5 8.3 0 4.9-3.7 8.2-9.5 8.2-1.5 0-2.9-.2-4.1-.7l-4 1.6c-.6.2-1.1-.2-.9-.9l1.1-4a7.4 7.4 0 0 1-1.7-4.5c0-4.8 3.8-8 9.6-8Z" />
      <circle cx="8.1" cy="11.8" r="1.23" fill="currentColor" stroke="none" />
      <circle cx="12.1" cy="11.8" r="1.23" fill="currentColor" stroke="none" />
      <circle cx="16.1" cy="11.8" r="1.23" fill="currentColor" stroke="none" />
    </>
  ),
  side: (
    <>
      <path d="M19.2 9.7c1.4.9 2.3 2.4 2.3 4.2 0 1.4-.5 2.7-1.7 3.7l.5 3.1-3.6-1.6a11 11 0 0 1-6.2-1.1" strokeWidth="2.25" />
      <path className="f" d="M2.5 9.1c0-3.6 2.5-5.8 7.1-5.8 4.5 0 7 2.2 7 5.8 0 3.4-2.5 5.7-7 5.7l-1.8-.1-4 2 .6-3.6a5.2 5.2 0 0 1-1.9-4Z" strokeWidth="2.3" />
    </>
  ),
  more: <path d="M2 12a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0 -4.8 0ZM9.6 12a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0 -4.8 0ZM17.2 12a2.4 2.4 0 1 0 4.8 0a2.4 2.4 0 1 0 -4.8 0Z" fill="currentColor" stroke="none" />,
  unfold: <path d="m6.9 8.7 4-4.1q1.1-1.1 2.2 0l4 4.1M6.9 15.3l4 4.1q1.1 1.1 2.2 0l4-4.1" strokeWidth="2.7" />,
  fold: <path d="m6.9 4 4 4.1q1.1 1.1 2.2 0l4-4.1M6.9 20l4-4.1q1.1-1.1 2.2 0l4 4.1" strokeWidth="2.7" />,
  others: <path d="M3.6 5.8h16.8M9.2 12h11.2M9.2 18.2h11.2" strokeWidth="2.75" />,
  window: (
    <>
      <path className="f" d="M2.7 10.3V9c0-3.6 1.6-5.2 5.2-5.2h8.2c3.6 0 5.2 1.6 5.2 5.2v1.3Z" strokeWidth="2.3" />
      <path d="M2.7 10.3V15c0 3.6 1.6 5.2 5.2 5.2h8.2c3.6 0 5.2-1.6 5.2-5.2v-4.7" strokeWidth="2.3" />
      <circle cx="7.2" cy="7.1" r="1.05" fill="currentColor" stroke="none" />
    </>
  ),
  refresh: <path d="M20.5 10a8.6 8.6 0 1 0-1.2 6.7M20.7 4v6.4h-6.4" strokeWidth="2.65" />,
  link: (
    <>
      <g transform="rotate(45 12 12)" strokeWidth="2.35">
        <path className="f" d="M7.3 10.3A5 5 0 0 1 7 8.6V6.1a5 5 0 0 1 10 0v2.5a5 5 0 0 1-.3 1.7" />
        <path className="f" d="M7.3 13.7a5 5 0 0 0-.3 1.7v2.5a5 5 0 0 0 10 0v-2.5a5 5 0 0 0-.3-1.7" />
        <path d="M12 7.9v8.2" strokeWidth="2.55" />
      </g>
    </>
  ),
  external: (
    <>
      <rect className="f" x="3.4" y="5" width="15.6" height="15.6" rx="4.8" stroke="none" />
      <path d="M10 5H8.2C4.9 5 3.4 6.5 3.4 9.8v6c0 3.3 1.5 4.8 4.8 4.8h6c3.3 0 4.8-1.5 4.8-4.8V14" />
      <path d="M14.8 3.4h5.8v5.8m-.2-5.6-9.1 9.1" strokeWidth="2.55" />
    </>
  ),
  lock: (
    <>
      <path d="M7.2 10V7.4a4.8 4.8 0 1 1 9.6 0V10" strokeWidth="2.8" />
      <path d="M3.8 14.6q0-5 4.9-5h6.6q4.9 0 4.9 5v1.8q0 5-4.9 5H8.7q-4.9 0-4.9-5Z" strokeWidth="2.65" className="f" />
      <path d="M12 14.3v2.4" strokeWidth="2.9" />
    </>
  ),
  unlock: (
    <>
      <path d="M7.4 10V7.5c0-5.6 7-6.6 8.9-2.2" />
      <rect className="f" x="4.2" y="10" width="15.6" height="11.4" rx="3.8" />
      <path d="M12 14.5v2.4" strokeWidth="2.7" />
    </>
  ),
  ask: (
    <>
      <path d="M12 2.4c6 0 9.8 3.2 9.8 8.4s-3.8 8.6-9.8 8.6l-1.9-.1L5.5 21.6q-1.4.7-1.1-1l.7-3.9a7.8 7.8 0 0 1-2.9-5.9C2.2 5.6 6 2.4 12 2.4Z" strokeWidth="2.45" className="f" />
      <path d="M9.1 8.3c.4-1.2 1.5-1.9 3-1.9 1.8 0 3 .9 3 2.3 0 1.9-3.1 1.9-3.1 3.1" strokeWidth="2.25" />
      <path d="M10.65 15.55a1.35 1.35 0 1 0 2.7 0a1.35 1.35 0 1 0 -2.7 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  plan: (
    <>
      <path className="f" d="M8 5c-2.9 0-4.2 1.5-4.2 4.4V17c0 3 1.4 4.4 4.4 4.4h7.6c3 0 4.4-1.4 4.4-4.4V9.4C20.2 6.5 18.9 5 16 5Z" strokeWidth="2.3" />
      <rect className="f" x="8" y="2.5" width="8" height="4.8" rx="2" strokeWidth="2.15" />
      <path d="M8.5 12h7m-7 4.4h4.4" strokeWidth="2.05" />
    </>
  ),
  shield: <path className="f" d="M12 2.5c1.6 0 3.8 1.9 7 2.7 1 .2 1.5.9 1.5 1.9v3.5c0 5.3-3.4 8.9-7.4 10.7a2.7 2.7 0 0 1-2.2 0c-4-1.8-7.4-5.4-7.4-10.7V7.1c0-1 .5-1.7 1.5-1.9 3.2-.8 5.4-2.7 7-2.7Z" />,
  shieldCheck: (
    <>
      <path className="f" d="M12 2.5c1.6 0 3.8 1.9 7 2.7 1 .2 1.5.9 1.5 1.9v3.5c0 5.3-3.4 8.9-7.4 10.7a2.7 2.7 0 0 1-2.2 0c-4-1.8-7.4-5.4-7.4-10.7V7.1c0-1 .5-1.7 1.5-1.9 3.2-.8 5.4-2.7 7-2.7Z" />
      <path d="m8.2 11.8 2.6 2.7 5.2-5.4" strokeWidth="2.35" />
    </>
  ),
  sliders: (
    <>
      <path d="M2.8 7h18.4M2.8 17h18.4" />
      <circle className="f" cx="15.9" cy="7" r="3.4" strokeWidth="2.3" />
      <circle className="f" cx="8.1" cy="17" r="3.4" strokeWidth="2.3" />
    </>
  ),
  eye: (
    <>
      <path className="f" d="M2.3 12c0-1.1 3.6-6.8 9.7-6.8s9.7 5.7 9.7 6.8-3.6 6.8-9.7 6.8S2.3 13.1 2.3 12Z" />
      <circle cx="12" cy="12" r="3.15" fill="currentColor" stroke="none" />
    </>
  ),
  eyeOff: (
    <>
      <path className="f" d="M6.6 6.6C3.8 8.5 2.3 11.2 2.3 12c0 1.1 3.6 6.8 9.7 6.8 2.1 0 3.9-.7 5.3-1.5" strokeWidth="2.35" />
      <path className="f" d="M11.2 5.2h.8c6.1 0 9.7 5.7 9.7 6.8 0 .4-.5 1.4-1.5 2.6" strokeWidth="2.35" />
      <path d="M3.8 3.8 20.2 20.2" strokeWidth="2.6" />
    </>
  ),
  box: (
    <>
      <path className="f" d="M10.3 3.1a4 4 0 0 1 3.4 0l5.7 2.8c1.1.5 1.6 1.4 1.6 2.6v7c0 1.2-.5 2.1-1.6 2.6l-5.7 2.8a4 4 0 0 1-3.4 0l-5.7-2.8A2.7 2.7 0 0 1 3 15.5v-7c0-1.2.5-2.1 1.6-2.6Z" strokeWidth="2.3" />
      <path d="m3.7 7.1 8.3 4.1 8.3-4.1M12 11.2v9.9" strokeWidth="2.05" />
    </>
  ),
  pin: (
    <>
      <path className="f" d="M8.5 3.2h7v4.1c0 2.6 3.2 3.9 3.2 6 0 .8-.5 1.2-1.4 1.2H6.7c-.9 0-1.4-.4-1.4-1.2 0-2.1 3.2-3.4 3.2-6Z" strokeWidth="2.3" />
      <path d="M6.7 3.2h10.6M12 14.6v6.8" />
    </>
  ),
  unpin: (
    <>
      <path className="f" d="M8.6 3.2h6.9v4.1c0 2.4 2.9 3.7 3.2 5.7" strokeWidth="2.3" />
      <path d="M15 3.2h2.3" />
      <path className="f" d="M8 9c-.9 1.6-2.7 2.7-2.7 4.3 0 .8.5 1.2 1.4 1.2h7.8" strokeWidth="2.3" />
      <path d="M12 14.5v6.9M3.2 3.2l17.6 17.6" strokeWidth="2.5" />
    </>
  ),
  unread: (
    <>
      <circle className="f" cx="12" cy="12" r="8.9" strokeWidth="2.5" />
      <circle cx="12" cy="12" r="3.7" fill="currentColor" stroke="none" />
    </>
  ),
  archive: (
    <>
      <path className="f" d="M4.4 8.6v7.7q0 4.5 4.5 4.5h6.2q4.5 0 4.5-4.5V8.6Z" strokeWidth="2.3" />
      <rect className="f" x="2.5" y="3.4" width="19" height="5.3" rx="2.2" strokeWidth="2.3" />
      <path d="M9.8 13.6h4.4" strokeWidth="2.25" />
    </>
  ),
  unarchive: (
    <>
      <path className="f" d="M4.4 8.6v7.7q0 4.5 4.5 4.5h6.2q4.5 0 4.5-4.5V8.6Z" strokeWidth="2.3" />
      <rect className="f" x="2.5" y="3.4" width="19" height="5.3" rx="2.2" strokeWidth="2.3" />
      <path d="M8.9 15.8 12 12.7l3.1 3.1" strokeWidth="2.3" />
    </>
  ),
  // Two cards in a loose pile, at rest as drawn. Their groups fan and square up in the projects column (sections.css).
  stack: (
    <g className="stack-icon">
      <g className="card-back">
        <rect className="f" x="3.6" y="4.5" width="12.5" height="14.5" rx="3.3" transform="rotate(-9 9.85 11.75)" strokeWidth="2.35" />
      </g>
      <g className="card-front">
        <rect className="f" x="8.2" y="5" width="12.5" height="14.5" rx="3.3" transform="rotate(7 14.45 12.25)" strokeWidth="2.35" />
        <path d="M11.8 10.3h5.2M11.8 14.1h3.4" transform="rotate(7 14.45 12.25)" strokeWidth="2.1" />
      </g>
    </g>
  ),
  export: (
    <>
      <path className="f" d="M3.6 14.3v2.3q0 4.2 4.3 4.2h8.2q4.3 0 4.3-4.2v-2.3" />
      <path d="M12 14.3V3.2M6.6 8.1l4.2-4.2q1.2-1.2 2.4 0l4.2 4.2" strokeWidth="2.75" />
    </>
  ),
  // The picture viewer's legend (Codex's Action set): coral marks an area, blue marks motion.
  areaComment: (
    <>
      <path stroke="var(--area-color, #e0705a)" d="M2.4 6.1q0-3.3 3.3-3.3m4 0h2.1m4 0q3.3 0 3.3 3.3M2.4 10v1.2m0 3.9q0 3.3 3.3 3.3" />
      <path className="f" d="M14.8 8.3c4.4 0 7.1 2.3 7.1 5.9 0 1.6-.6 3-1.8 4.1l.7 3.5-4.1-1.8-1.9.1c-4.5 0-7.3-2.3-7.3-5.9s2.8-5.9 7.3-5.9Z" strokeWidth="2.3" />
      <path d="M11.4 14.2h.1m3.1 0h.1m3.1 0h.1" strokeWidth="2" />
    </>
  ),
  pinNumber: (
    <>
      <path className="f" d="M12 2.3a8.2 8.2 0 0 1 2.7 15.95l-2 3.1a.83.83 0 0 1-1.4 0l-2-3.1A8.2 8.2 0 0 1 12 2.3Z" />
      <path d="m10.1 8.5 2.3-1.7v7.1m-2.3 0h4.5" strokeWidth="2.25" />
    </>
  ),
  grab: (
    <>
      <path d="M4.6 2 1.8 4.5l2.8 2.6M19.4 2l2.8 2.5-2.8 2.6" stroke="var(--motion-color, #7aa7c7)" />
      <path className="f" d="M7 14.3V9.8a1.8 1.8 0 0 1 3.6 0V8.3a1.8 1.8 0 0 1 3.6 0v1.4a1.8 1.8 0 0 1 3.6 0v2.5a1.8 1.8 0 0 1 3.6 0v1.6c0 5.4-3.1 8-8 8-3.2 0-5.1-.8-7.2-3.2L3 15c-1.6-2 .9-4.1 2.6-2.4Z" strokeWidth="2.15" />
      <path d="M10.6 9.8v2.8m3.6-2.9v2.6m3.6-.1v1.4" strokeWidth="2.05" />
    </>
  ),
  zoomIn: (
    <>
      <path d="m15.7 15.7 5 5" strokeWidth="3.3" />
      <circle className="f" cx="10.4" cy="10.4" r="7.45" strokeWidth="2.6" />
      <path d="M7.3 10.4h6.2m-3.1-3.1v6.2" strokeWidth="2.25" />
    </>
  ),
  // The model picker and Team panel (Codex, 2026-12-19).
  star: <path d="M10.5 3.9q1.5-3.1 3 0l2.1 4.3 4.6.6c1.8.2 2.3 1.6 1 2.9l-3.4 3.2.9 4.6q.5 3.1-2.4 1.6L12 18.8l-4.3 2.3q-2.9 1.5-2.4-1.6l.9-4.6-3.4-3.2c-1.3-1.3-.8-2.7 1-2.9l4.6-.6Z" strokeWidth="2.45" className="f" />,
  gauge: (
    <>
      <path d="M2.4 14.4a9.6 9.6 0 0 1 19.2 0c0 3.5-1 4.6-3.5 4.6H5.9c-2.5 0-3.5-1.1-3.5-4.6Z" strokeWidth="2.6" className="f" />
      <path d="M11.8 14.3 16 10" strokeWidth="2.7" />
      <path d="M9.65 14.2a2.05 2.05 0 1 0 4.1 0a2.05 2.05 0 1 0 -4.1 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  bolt: <path d="M14 2.8C14.8 2 16 2.4 15.7 4l-1.4 6h4.5q2 0 .7 1.7L10 21.2c-.9.9-2 .4-1.7-1l1.4-6.3H5.1q-2 0-.6-1.7Z" strokeWidth="2.55" className="f" />,
  wand: (
    <>
      <path d="M3.3 16.8 11 9.1a2.75 2.75 0 0 1 3.9 3.9l-7.7 7.7a2.75 2.75 0 0 1-3.9-3.9Z" strokeWidth="2.45" className="f" />
      <path d="m8.9 11.4 3.7 3.7" strokeWidth="2.05" />
      <path d="M17.5 1.9q.5-1.7 1 0c.6 2.3 1.1 2.8 3.5 3.5q1.8.5 0 1c-2.4.7-2.9 1.2-3.5 3.5q-.5 1.8-1 0c-.6-2.3-1.1-2.8-3.5-3.5q-1.8-.5 0-1c2.4-.7 2.9-1.2 3.5-3.5Z" fill="currentColor" stroke="none" />
      <path d="M6 2.6v4M4 4.6h4" strokeWidth="2.05" />
    </>
  ),
  reset: <path d="M3.5 4.1v4.7Q3.5 10 4.7 10h4.7M3.9 9.8a8.6 8.6 0 1 1 1.3 7.4" strokeWidth="2.8" />,
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof SHAPES;

/** An icon's parts, for an svg drawn at its own size. */
export function iconShape(name: IconName): ReactNode {
  return SHAPES[name];
}

/**
 * Decorative sticker icon: an ink outline, and parts with className "f" filled with --icon-fill.
 * Give the button around it an `aria-label`.
 */
export function Icon({ name, small }: { name: IconName; small?: boolean }) {
  return (
    <svg className={small ? "i small" : "i"} viewBox="0 0 24 24" aria-hidden="true">
      {SHAPES[name]}
    </svg>
  );
}

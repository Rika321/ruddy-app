import type { ReactNode } from "react";
import "../caps.css";

/**
 * A small sticker icon for each capability in the Team panel's groups, and for the other kinds of
 * change a message's team note can carry (Codex's S set, 2026-12-19): an ink outline in the text
 * colour around it, parts with className "f" filled with --icon-fill.
 */
const SHAPES: Record<string, ReactNode> = {
  "writes code": <path d="M8.4 5.7 3.2 10.6q-1.5 1.4 0 2.8l5.2 4.9m7.2-12.6 5.2 4.9q1.5 1.4 0 2.8l-5.2 4.9" strokeWidth="3" />,
  "fixes bugs": (
    <>
      <path d="M8.6 5.6 6.5 2.9m8.9 2.7 2.1-2.7M2.8 8.2l2.8 2M2 14h3.2m-2.4 5.8 3.3-2.2M21.2 8.2l-2.8 2M22 14h-3.2m2.4 5.8-3.3-2.2" strokeWidth="2.4" />
      <path d="M5.8 12q0-7.4 6.2-7.4t6.2 7.4v1.8q0 7.4-6.2 7.4t-6.2-7.4Z" strokeWidth="2.5" className="f" />
      <path d="M6 10.2h12M12 10.2v5.6" strokeWidth="2.25" />
    </>
  ),
  "writes tests": <path d="M3.5 12.1 8 17q1 1.1 2 0L20.5 6.4" strokeWidth="3.15" />,
  "reviews code": (
    <>
      <path d="M2.1 12C2.1 10.4 6 5.2 12 5.2s9.9 5.2 9.9 6.8-3.9 6.8-9.9 6.8S2.1 13.6 2.1 12Z" strokeWidth="2.6" className="f" />
      <path d="M8.65 12a3.35 3.35 0 1 0 6.7 0a3.35 3.35 0 1 0 -6.7 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  refactors: <path d="M3 7.5h17.6m-4.3-4.3 4 3.6q.8.7 0 1.4l-4 3.6m4.7 4.7H3.4m4.3 4.3-4-3.6q-.8-.7 0-1.4l4-3.6" strokeWidth="2.75" />,
  "designs systems": (
    <>
      <path d="m3.3 6.2 7-3.4q1.7-.8 3.4 0l7 3.4q1.9.9 0 1.8l-7 3.4q-1.7.8-3.4 0L3.3 8q-1.9-.9 0-1.8Z" strokeWidth="2.5" className="f" />
      <path d="m2.7 12.1 7.6 3.7q1.7.8 3.4 0l7.6-3.7M2.7 17l7.6 3.7q1.7.8 3.4 0l7.6-3.7" strokeWidth="2.55" />
    </>
  ),
  "optimizes code": (
    <>
      <path d="M5 8 2.4 11q-.9 1 0 2L5 16m14-8 2.6 3q.9 1 0 2L19 16" strokeWidth="2.65" />
      <path d="M12.8 3q.9-1.5 1.9-.9.6.4.4 1.5l-1.2 5.6h2.2q2.1 0 1.1 1.9l-6 9.9q-.9 1.5-1.9.9-.6-.4-.4-1.5l1.2-5.6H7.9q-2.1 0-1.1-1.9Z" fill="currentColor" stroke="none" />
    </>
  ),
  "builds frontends": (
    <>
      <path d="M2.4 8.4q0-5 5-5h9.2q5 0 5 5v7.2q0 5-5 5H7.4q-5 0-5-5Z" strokeWidth="2.55" className="f" />
      <path d="M2.6 8.6h18.8" strokeWidth="2.3" />
      <path d="m9.4 12-2.6 2.6 2.6 2.6m5.2-5.2 2.6 2.6-2.6 2.6" strokeWidth="2.2" />
    </>
  ),
  "automates tasks": (
    <>
      <path d="M20.6 9.4A9.2 9.2 0 0 0 4 7.2m-.6 7.4A9.2 9.2 0 0 0 20 16.8" strokeWidth="2.6" />
      <path d="M3.6 2.8v4.6h4.6m12.2 13.8v-4.6h-4.6" strokeWidth="2.5" />
      <path d="M9.7 8.9q0-1.3 1.1-.6l4.3 2.8q1.2.9 0 1.8l-4.3 2.8q-1.1.7-1.1-.6Z" fill="currentColor" stroke="none" />
    </>
  ),
  "reviews video": (
    <>
      <path d="m2.8 10.1-.6-2.2q-.5-1.9 1.4-2.4l13.8-3.4q2.1-.5 2.6 1.5l.5 1.9Z" strokeWidth="2.3" className="f" />
      <path d="m7.9 4.5-1.3 4.6m8-6.3-1.3 4.6" strokeWidth="2.1" />
      <path d="M2.8 10.1h18.6V17q0 4.7-4.7 4.7H7.5q-4.7 0-4.7-4.7Z" strokeWidth="2.45" className="f" />
      <path d="m8.3 15.7 2.2 2.1q.6.6 1.2 0l4.3-4.2" strokeWidth="2.35" />
    </>
  ),
  "reviews visuals": (
    <>
      <path d="m15.8 15.8 5.5 5.5" strokeWidth="3.1" />
      <path d="M2.3 10.2a7.9 7.9 0 1 0 15.8 0a7.9 7.9 0 1 0 -15.8 0Z" strokeWidth="2.55" className="f" />
      <path d="m4.7 15.7 6.4-5q1.4-1.1 2.7.2l3.1 3.2" strokeWidth="2.2" />
      <path d="M6 7.8a1.6 1.6 0 1 0 3.2 0a1.6 1.6 0 1 0 -3.2 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  playtests: (
    <>
      <path d="m2.3 15.2 1.4-6.6Q4.8 4 9 4.8q3 .6 6 0 4.2-.8 5.3 3.8l1.4 6.6c.9 4.6-2.8 5.8-5.2 2.9l-1.8-2.2H9.3l-1.8 2.2c-2.4 2.9-6.1 1.7-5.2-2.9Z" strokeWidth="2.55" className="f" />
      <path d="M6.4 10.5h4M8.4 8.5v4" strokeWidth="2.25" />
      <path d="M12.55 11.9a1.45 1.45 0 1 0 2.9 0a1.45 1.45 0 1 0 -2.9 0ZM15.15 9.2a1.45 1.45 0 1 0 2.9 0a1.45 1.45 0 1 0 -2.9 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  "tests the app": (
    <>
      <path d="M2.4 9.8V8q0-5.1 5.1-5.1h7.2q5.1 0 5.1 5.1v1.8Z" strokeWidth="2.45" className="f" />
      <path d="M2.4 9.8V15q0 5 5 5" strokeWidth="2.5" />
      <path d="M5.45 6.4a1.25 1.25 0 1 0 2.5 0a1.25 1.25 0 1 0 -2.5 0Z" fill="currentColor" stroke="none" />
      <path d="m11.8 17.2 2.9 3q.7.7 1.4 0l5.6-6.4" strokeWidth="2.85" />
    </>
  ),
  "fact-checks": (
    <>
      <path d="M12 2.7v18.4M8 21.1h8M5.3 6.3h13.4" strokeWidth="2.5" />
      <path d="m2 14.1 3.3-7.8 3.3 7.8m6.8 0 3.3-7.8 3.3 7.8" strokeWidth="2.1" />
      <path d="M2 14.1h6.6q-.5 3.7-3.3 3.7T2 14.1Zm13.4 0H22q-.5 3.7-3.3 3.7t-3.3-3.7Z" strokeWidth="2.15" className="f" />
    </>
  ),
  "spots sabotage": (
    <>
      <path d="M8.9 5.9v2.3c-3.4.9-5.9 3.3-5.9 6.8 0 4.2 2.9 6.6 7.5 6.6h3c4.6 0 7.5-2.4 7.5-6.6 0-3.5-2.5-5.9-5.9-6.8V5.9Z" strokeWidth="2.5" className="f" />
      <path d="m8.5 5.9-.6-2.1q-.4-1.8 1.5-1.8h5.2q1.9 0 1.5 1.8l-.6 2.1Z" strokeWidth="2.2" className="f" />
      <path d="M7.2 5.9h9.6" strokeWidth="2.3" />
      <path d="m9.2 12 5.6 5.6m0-5.6-5.6 5.6" strokeWidth="2.6" />
    </>
  ),
  "trims bloat": (
    <>
      <path d="m8.6 8.4 12.7 11.3q-.4-2-2.7-3.8Zm0 7.2L21.3 4.3q-.4 2-2.7 3.8Z" strokeWidth="2.4" fill="currentColor" />
      <path d="M2.4 6a3.6 3.6 0 1 0 7.2 0a3.6 3.6 0 1 0 -7.2 0Zm0 12a3.6 3.6 0 1 0 7.2 0a3.6 3.6 0 1 0 -7.2 0Z" strokeWidth="2.6" className="f" />
    </>
  ),
  "audits security": (
    <>
      <path d="M6.6 10.4V7.8a5.4 5.4 0 0 1 10.8 0v2.6" strokeWidth="2.6" />
      <path d="M3.4 14.4q0-4.2 4.2-4.2h8.8q4.2 0 4.2 4.2v3q0 4.2-4.2 4.2H7.6q-4.2 0-4.2-4.2Z" strokeWidth="2.5" className="f" />
      <path d="m8.4 15.9 2.5 2.4 4.8-4.7" strokeWidth="2.4" />
    </>
  ),
  "reviews copy": (
    <>
      <path d="M2.4 8q0-5 5-5h9.2q5 0 5 5v4.6q0 5-5 5h-4.4l-4.6 3.9v-3.9q-5.2 0-5.2-5Z" strokeWidth="2.5" className="f" />
      <path d="m8 10.4 2.8 2.7 5.3-5.3" strokeWidth="2.5" />
    </>
  ),
  "makes pictures": (
    <>
      <path d="M2.4 9q0-5.6 5.6-5.6h8q5.6 0 5.6 5.6v6q0 5.6-5.6 5.6H8q-5.6 0-5.6-5.6Z" strokeWidth="2.55" className="f" />
      <path d="M6.1 9.1a1.9 1.9 0 1 0 3.8 0a1.9 1.9 0 1 0 -3.8 0Z" fill="currentColor" stroke="none" />
      <path d="m4.4 18.7 3.1-3.2q1.6-1.7 3.2 0l1 1 4.1-4.7q1.5-1.7 3-.1l2.6 2.9" strokeWidth="2.2" />
    </>
  ),
  "makes diagrams": (
    <>
      <path d="M12 9v3.6M5.5 16v-1.3q0-2.1 2.2-2.1h8.6q2.2 0 2.2 2.1V16" strokeWidth="2.45" />
      <path d="M7.5 5.7q0-3.2 3.2-3.2h2.6q3.2 0 3.2 3.2t-3.2 3.2h-2.6q-3.2 0-3.2-3.2Z" strokeWidth="2.35" className="f" />
      <path d="M2.4 18.5a3.1 3.1 0 1 0 6.2 0a3.1 3.1 0 1 0 -6.2 0ZM15.4 18.5a3.1 3.1 0 1 0 6.2 0a3.1 3.1 0 1 0 -6.2 0Z" strokeWidth="2.35" className="f" />
    </>
  ),
  "makes video": (
    <>
      <path d="M15 9.6 20 6.8q1.7-.9 1.7 1.1v8.2q0 2-1.7 1.1L15 14.4Z" strokeWidth="2.55" className="f" />
      <path d="M2.2 10q0-5 5-5h3q5 0 5 5v4q0 5-5 5h-3q-5 0-5-5Z" strokeWidth="2.6" className="f" />
    </>
  ),
  "makes 3D models": (
    <>
      <path d="M10.2 2.9q1.8-.9 3.6 0l5.8 2.9q1.7.9 1.7 2.9v6.6q0 2-1.7 2.9l-5.8 2.9q-1.8.9-3.6 0l-5.8-2.9q-1.7-.9-1.7-2.9V8.7q0-2 1.7-2.9Z" strokeWidth="2.55" className="f" />
      <path d="M3.6 7.3 12 11.5l8.4-4.2M12 11.5v9.7" strokeWidth="2.2" />
    </>
  ),
  "designs UI": (
    <>
      <path d="M2.4 8.4q0-5 5-5h9.2q5 0 5 5v7.2q0 5-5 5H7.4q-5 0-5-5Z" strokeWidth="2.55" className="f" />
      <path d="M9.2 3.6v16.8m.1-10h12" strokeWidth="2.3" />
    </>
  ),
  "makes sound": (
    <>
      <path d="M8.6 17.8V7.7q0-2.4 2.2-2.9l7.4-1.7q2-.5 2 1.7v10.5" strokeWidth="2.8" />
      <path d="M1.9 17.9a4 4 0 1 0 8 0a4 4 0 1 0 -8 0ZM13.6 15.5a4 4 0 1 0 8 0a4 4 0 1 0 -8 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  "makes SVGs": (
    <>
      <path d="M5.4 16.2C5.4 9.6 9 6 18.6 5.8" strokeWidth="2.5" />
      <path d="M2.4 17.4q0-1.4 1.4-1.4h3.2q1.4 0 1.4 1.4v2.8q0 1.4-1.4 1.4H3.8q-1.4 0-1.4-1.4ZM15.6 3.8q0-1.4 1.4-1.4h3.2q1.4 0 1.4 1.4v2.8q0 1.4-1.4 1.4H17q-1.4 0-1.4-1.4Z" strokeWidth="2.3" className="f" />
      <path d="M5.4 5.2h5.2m3.8 13.6h4.2" strokeWidth="2.1" />
      <path d="M2.2 5.2a2.1 2.1 0 1 0 4.2 0a2.1 2.1 0 1 0 -4.2 0ZM17.6 18.8a2.1 2.1 0 1 0 4.2 0a2.1 2.1 0 1 0 -4.2 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  "makes animations": (
    <>
      <path d="M2.2 8.2h3.6M2.2 13h2.4m-2.4 4.8h3.6" strokeWidth="2.4" />
      <path d="M7.8 13a6.9 6.9 0 1 0 13.8 0a6.9 6.9 0 1 0 -13.8 0Z" strokeWidth="2.55" className="f" />
      <path d="M12.8 10.7q0-1.2 1-.6l3.6 2.2q1.1.7 0 1.4l-3.6 2.2q-1 .6-1-.6Z" fill="currentColor" stroke="none" />
    </>
  ),
  "makes slides": (
    <>
      <path d="M3.4 3.4h17.2v8.8q0 4.2-4.2 4.2H7.6q-4.2 0-4.2-4.2Z" strokeWidth="2.5" className="f" />
      <path d="M2 3.4h20M12 16.4v2m-4 3.2 4-3.2 4 3.2" strokeWidth="2.5" />
      <path d="M7.6 8h8.8m-8.8 4h4.8" strokeWidth="2.1" />
    </>
  ),
  "makes charts": (
    <>
      <path d="M10.6 4.6a8.5 8.5 0 1 0 8.8 8.8h-8.8Z" strokeWidth="2.5" className="f" />
      <path d="M14.6 2.4a7.2 7.2 0 0 1 7 7h-7Z" strokeWidth="2.3" fill="currentColor" />
    </>
  ),
  "searches the web": (
    <>
      <path d="M2.4 12a9.6 9.6 0 1 0 19.2 0a9.6 9.6 0 1 0 -19.2 0Z" strokeWidth="2.55" className="f" />
      <path d="M2.6 12h18.8M12 2.5c-5.3 4-5.3 15 0 19 5.3-4 5.3-15 0-19Z" strokeWidth="2.1" />
    </>
  ),
  "reads long files": (
    <>
      <path d="M12 6.1q-3.5-2.2-8-1.9-1.8.2-1.8 2v10.6q0 2 2 2 4.4-.2 7.8 2 3.4-2.2 7.8-2 2 0 2-2V6.2q0-1.8-1.8-2-4.5-.3-8 1.9Z" strokeWidth="2.55" className="f" />
      <path d="M12 6.1v14.2" strokeWidth="2.5" />
    </>
  ),
  "analyses data": <path d="M4.5 19v-5m7.5 5V9m7.5 10V4" strokeWidth="4.3" />,
  "explores codebases": (
    <>
      <path d="M2.4 12a9.6 9.6 0 1 0 19.2 0a9.6 9.6 0 1 0 -19.2 0Z" strokeWidth="2.55" className="f" />
      <path d="M16.1 6.7q1.8-.6 1.2 1.2l-3 6.4-6.4 3q-1.8.6-1.2-1.2l3-6.4ZM10.6 12a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0Z" fillRule="evenodd" fill="currentColor" stroke="none" />
    </>
  ),
  "watches video": (
    <>
      <path d="M2.2 9.8q0-5.6 5.6-5.6h8.4q5.6 0 5.6 5.6v4.4q0 5.6-5.6 5.6H7.8q-5.6 0-5.6-5.6Z" strokeWidth="2.55" className="f" />
      <path d="M9.3 8.7q0-1.5 1.3-.8l5.4 3.2q1.5.9 0 1.8l-5.4 3.2q-1.3.7-1.3-.8Z" fill="currentColor" stroke="none" />
    </>
  ),
  "uses the computer": (
    <>
      <path d="M2.4 8.4q0-4.9 4.9-4.9h9.4q4.9 0 4.9 4.9v3.8q0 4.8-4.9 4.8H7.3q-4.9 0-4.9-4.8Z" strokeWidth="2.55" className="f" />
      <path d="M12 17v4.3m-4.4 0h8.8" strokeWidth="2.6" />
    </>
  ),
  "uses apps": <path d="M2.4 5.6q0-3.1 3.1-3.1h1.6q3.1 0 3.1 3.1v1.6q0 3.1-3.1 3.1H5.5q-3.1 0-3.1-3.1Zm0 11.3q0-3.1 3.1-3.1h1.6q3.1 0 3.1 3.1v1.6q0 3.1-3.1 3.1H5.5q-3.1 0-3.1-3.1Zm11.4 0q0-3.1 3.1-3.1h1.6q3.1 0 3.1 3.1v1.6q0 3.1-3.1 3.1h-1.6q-3.1 0-3.1-3.1ZM14 5q.7-3 3.7-2.4l1.6.3q3 .7 2.4 3.7l-.3 1.6q-.7 3-3.7 2.4l-1.6-.3q-3-.7-2.4-3.7Z" strokeWidth="2.25" className="f" />,
  "uses a browser": (
    <>
      <path d="M2.4 10.6V9q0-5.6 5.5-5.6h8.2q5.5 0 5.5 5.6v1.6Z" strokeWidth="2.5" className="f" />
      <path d="M2.4 10.6v4.6q0 5.4 5.5 5.4h8.2q5.5 0 5.5-5.4v-4.6" strokeWidth="2.5" />
      <path d="M6 7.1a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  "takes screenshots": (
    <>
      <path d="M2.6 8V6.5q0-3.9 3.9-3.9H8m8 0h1.5q3.9 0 3.9 3.9V8m0 8v1.5q0 3.9-3.9 3.9H16m-8 0H6.5q-3.9 0-3.9-3.9V16" strokeWidth="2.7" />
      <path d="M7.2 12q0-3.7 3.6-3.7h2.4q3.6 0 3.6 3.7t-3.6 3.7h-2.4q-3.6 0-3.6-3.7Z" strokeWidth="2.25" className="f" />
    </>
  ),
  "clicks and types": (
    <>
      <path d="M3 4.9Q2 2 4.9 3l15.4 5.9c1.5.6 1.5 2.3 0 2.8l-6.5 2.1-2.1 6.5c-.5 1.5-2.2 1.5-2.8 0Z" strokeWidth="2.65" className="f" />
      <path d="m14 14 6.3 6.3" strokeWidth="2.8" />
    </>
  ),
  "records screen": (
    <>
      <path d="M3.6 16.6V8.2q0-4.7 4.7-4.7h7.4q4.7 0 4.7 4.7v8.4Z" strokeWidth="2.5" className="f" />
      <path d="M2.1 16.6h19.8q-.6 3.9-4.5 3.9H6.6q-3.9 0-4.5-3.9Z" strokeWidth="2.3" className="f" />
      <path d="M8.7 10a3.3 3.3 0 1 0 6.6 0a3.3 3.3 0 1 0 -6.6 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  "writes articles": (
    <>
      <path d="M2.5 8.7q0-5.2 5.2-5.2h8.6q5.2 0 5.2 5.2v6.6q0 5.2-5.2 5.2H7.7q-5.2 0-5.2-5.2Z" strokeWidth="2.55" className="f" />
      <path d="M7 8.7h10M14.7 13h2.5m-2.5 3h2.5" strokeWidth="2.1" />
      <path d="M6.6 13q0-1.1 1.1-1.1h2.5q1.1 0 1.1 1.1v3q0 1.1-1.1 1.1H7.7q-1.1 0-1.1-1.1Z" fill="currentColor" stroke="none" />
    </>
  ),
  "writes docs": (
    <>
      <path d="M4 7.4q0-5 5-5h3.2q1.8 0 3.2 1.4L18.6 7Q20 8.4 20 10.2v6.4q0 5-5 5H9q-5 0-5-5Z" strokeWidth="2.55" className="f" />
      <path d="M12.8 2.7v3.6q0 3.2 3.2 3.2h3.6M8.9 15h5.8" strokeWidth="2.2" />
    </>
  ),
  "plans the work": (
    <>
      <path d="M8 4.9q-4.4 0-4.4 4.6v7.2q0 4.9 4.8 4.9h7.2q4.8 0 4.8-4.9V9.5q0-4.6-4.4-4.6Z" strokeWidth="2.5" className="f" />
      <path d="M7.9 4.9q0-2.6 2.6-2.6h3q2.6 0 2.6 2.6t-2.6 2.6h-3q-2.6 0-2.6-2.6Z" strokeWidth="2.2" className="f" />
      <path d="m8.4 14.3 2.4 2.2 4.9-4.7" strokeWidth="2.4" />
    </>
  ),
  translates: (
    <>
      <path d="M2.4 6.2H15M8.6 2.6v3.6m3.7 0c-.7 5.5-4.2 9.5-9.4 11M5.2 10c1 2.5 2.4 4.1 4.7 5.7" strokeWidth="2.45" />
      <path d="m12 21.2 4-10.3q.9-2.1 1.8 0l4 10.3m-8.2-3.5h6.6" strokeWidth="2.5" />
    </>
  ),
  "edits writing": (
    <>
      <path d="M2.6 4.9h11M2.6 11h6.5M2.6 17.1h1.9" strokeWidth="2.55" />
      <path d="m16.8 8.2-6.6 6.7q-.8.8-1 1.9l-.6 3q-.2 1.2 1 1l3.1-.6q1.1-.2 1.9-1l6.4-6.8a2.97 2.97 0 0 0-4.2-4.2Z" strokeWidth="2.45" className="f" />
      <path d="m15 10 4.2 4.2" strokeWidth="2.1" />
    </>
  ),
  brainstorms: (
    <>
      <path d="M8.6 17.1c0-3.3-3-3.9-3-8a6.4 6.4 0 1 1 12.8 0c0 4.1-3 4.7-3 8Z" strokeWidth="2.5" className="f" />
      <path d="M10 21.3h4" strokeWidth="2.65" />
      <path d="m1.9 6.3.8.4m18.6 0 .8-.4M2.2 14l1-.5m17.6 0 1 .5" strokeWidth="2.2" />
    </>
  ),
  "writes copy": (
    <>
      <path d="M16.6 4.2v13.2L9.2 14H6.6q-4.2 0-4.2-3.2t4.2-3.2h2.6Z" strokeWidth="2.5" className="f" />
      <path d="m6.8 14.2 1 5q.3 1.6 1.8 1.6t1.4-1.6l-.6-4.4" strokeWidth="2.4" />
      <path d="M19.8 8.2q2.6 2.6 0 5.2" strokeWidth="2.4" />
    </>
  ),
  "writes specs": (
    <>
      <path d="M3.6 7.4q0-5 5-5h6.8q5 0 5 5v9.2q0 5-5 5H8.6q-5 0-5-5Z" strokeWidth="2.5" className="f" />
      <path d="M12.2 7.6h4m-4 4.6h4m-4 4.6h4" strokeWidth="2.2" />
      <path d="M6.6 7.6a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0ZM6.6 12.2a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0ZM6.6 16.8a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  fast: <path d="M14 2.8C14.8 2 16 2.4 15.7 4l-1.4 6h4.5q2 0 .7 1.7L10 21.2c-.9.9-2 .4-1.7-1l1.4-6.3H5.1q-2 0-.6-1.7Z" strokeWidth="2.55" className="f" />,
  cheap: (
    <>
      <path d="M2.4 12a9.6 9.6 0 1 0 19.2 0a9.6 9.6 0 1 0 -19.2 0Z" strokeWidth="2.65" className="f" />
      <path d="M9.4 10 12 8q1-.7 1 .5v8" strokeWidth="2.65" />
    </>
  ),
  careful: (
    <>
      <path d="M12 2.5c2.1 0 4.3 2.1 7.5 2.8q1.4.3 1.4 2v3c0 5.5-3.5 9.2-7.8 11a2.9 2.9 0 0 1-2.2 0c-4.3-1.8-7.8-5.5-7.8-11v-3q0-1.7 1.4-2c3.2-.7 5.4-2.8 7.5-2.8Z" strokeWidth="2.5" className="f" />
      <path d="m8.3 11.8 2.6 2.6 4.9-5.1" strokeWidth="2.4" />
    </>
  ),
  creative: (
    <>
      <path d="M2.3 12.3c0-5.6 4.3-9.9 10-9.9 5.2 0 9.4 3.6 9.4 8.1 0 2.9-1.5 4.1-4.2 4.1H16q-3.2 0-1.8 2.9c1.1 2.6-.2 4.1-3.1 4.1-5 0-8.8-4.1-8.8-9.3Z" strokeWidth="2.55" className="f" />
      <path d="M5.4 10.6a1.7 1.7 0 1 0 3.4 0a1.7 1.7 0 1 0 -3.4 0ZM10 7a1.7 1.7 0 1 0 3.4 0a1.7 1.7 0 1 0 -3.4 0ZM15.1 9.4a1.7 1.7 0 1 0 3.4 0a1.7 1.7 0 1 0 -3.4 0ZM6.5 16a1.7 1.7 0 1 0 3.4 0a1.7 1.7 0 1 0 -3.4 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  yours: (
    <>
      <path d="M10 5.2q.7-2.4 1.4 0c1 4.5 2.5 6 7 7q2.4.7 0 1.4c-4.5 1-6 2.5-7 7q-.7 2.4-1.4 0c-1-4.5-2.5-6-7-7q-2.4-.7 0-1.4c4.5-1 6-2.5 7-7Z" strokeWidth="2.1" className="f" />
      <path d="M19.4 2.1v5m-2.5-2.5h5" strokeWidth="2.1" />
    </>
  ),
  model: (
    <>
      <path d="M2.4 14.4a9.6 9.6 0 0 1 19.2 0c0 3.5-1 4.6-3.5 4.6H5.9c-2.5 0-3.5-1.1-3.5-4.6Z" strokeWidth="2.6" className="f" />
      <path d="M11.8 14.3 16 10" strokeWidth="2.7" />
      <path d="M9.65 14.2a2.05 2.05 0 1 0 4.1 0a2.05 2.05 0 1 0 -4.1 0Z" fill="currentColor" stroke="none" />
    </>
  ),
  off: <path d="M11.6 4.1H21l-9.4 9.8H21m-18.5-.8h6.2l-6.2 6.8h6.2" strokeWidth="2.75" />,
  on: <path d="M12 2.3v9.5M6.4 5.9a8.7 8.7 0 1 0 11.2 0" strokeWidth="2.85" />,
  edited: (
    <>
      <path d="m14.9 3.6-10.6 10q-1 1-1.2 2.3l-.8 4.2q-.1 1.3 1.2 1l4.2-.9q1.3-.2 2.3-1.2L20.3 9a3.82 3.82 0 0 0-5.4-5.4Z" strokeWidth="2.5" className="f" />
      <path d="m12.8 5.6 5.3 5.3" strokeWidth="2.25" />
      <path d="M14.7 20.5h6.5" strokeWidth="2.6" />
    </>
  ),
};

/** Decorative: the words are always beside it or in its tile's label. */
export function CapIcon({ name, size = 12 }: { name: string; size?: number }) {
  return (
    <svg
      className="cap-icon"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {SHAPES[name] ?? SHAPES.yours}
    </svg>
  );
}

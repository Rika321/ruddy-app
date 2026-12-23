import { useEffect, useState } from "react";
import { api } from "./api";
import type { CodexComputerUseStatus, ComputerApp } from "./types";

/** The apps on the computer every thread may use without asking, kept current as they change. */
export function useAlwaysApps(): ComputerApp[] {
  const [apps, setApps] = useState<ComputerApp[]>([]);
  useEffect(() => {
    let live = true;
    void api.alwaysApps().then((list) => live && setApps(list));
    const stop = api.onAlwaysApps(setApps);
    return () => {
      live = false;
      stop();
    };
  }, []);
  return apps;
}

/** Whether Codex can use this Mac's apps itself. Null until the app has said, and if it cannot say. */
export function useCodexComputerUse(): CodexComputerUseStatus | null {
  const [status, setStatus] = useState<CodexComputerUseStatus | null>(null);
  useEffect(() => {
    let live = true;
    const check = () => void api.codexComputerUseStatus().then((now) => live && setStatus(now));
    check();
    // It is turned on in ChatGPT.app, so it is asked again when the user comes back from there.
    window.addEventListener("focus", check);
    return () => {
      live = false;
      window.removeEventListener("focus", check);
    };
  }, []);
  return status;
}

/** An app named one way or the other: by what the agent named it, or by its name. */
export function sameApp(a: ComputerApp, b: ComputerApp): boolean {
  return a.id.toLowerCase() === b.id.toLowerCase() || a.name.toLowerCase() === b.name.toLowerCase();
}

/** What a thread may use without asking: its own apps, then the ones always allowed, each once. */
export function appsOf(own: ComputerApp[], always: ComputerApp[]): { app: ComputerApp; always: boolean }[] {
  const mine = own.filter((app) => !always.some((one) => sameApp(one, app))).map((app) => ({ app, always: false }));
  return [...mine, ...always.map((app) => ({ app, always: true }))];
}

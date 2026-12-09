import { useEffect, useState } from "react";
import { api } from "./api";
import type { ComputerApp } from "./types";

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

/** An app named one way or the other: by what the agent named it, or by its name. */
export function sameApp(a: ComputerApp, b: ComputerApp): boolean {
  return a.id.toLowerCase() === b.id.toLowerCase() || a.name.toLowerCase() === b.name.toLowerCase();
}

/** What a thread may use without asking: its own apps, then the ones always allowed, each once. */
export function appsOf(own: ComputerApp[], always: ComputerApp[]): { app: ComputerApp; always: boolean }[] {
  const mine = own.filter((app) => !always.some((one) => sameApp(one, app))).map((app) => ({ app, always: false }));
  return [...mine, ...always.map((app) => ({ app, always: true }))];
}

import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { inApp } from "./api";

/** The code editor on this Mac that the team's texts open in (texts.rs). */
export interface Editor {
  /** "Visual Studio Code" */
  name: string;
  /** "VS Code" */
  short: string;
}

interface TextFile {
  path: string;
  text: string;
  modified: number;
}

/** In the browser preview there is no Mac: a file is kept in memory, and VS Code stands in. */
const fakeFiles = new Map<string, TextFile>();
let fakeTime = 1;
// The preview's files, for a test to save one as an editor would.
if (!inApp) (window as unknown as { ruddyTextFiles?: unknown }).ruddyTextFiles = { files: fakeFiles, save: (path: string, text: string) => fakeFiles.set(path, { path, text, modified: fakeTime++ }) };

const files = {
  editor: (): Promise<Editor | null> =>
    inApp ? invoke<Editor | null>("text_editor").catch(() => null) : Promise.resolve({ name: "Visual Studio Code", short: "VS Code" }),
  open: (name: string, text: string): Promise<TextFile> => {
    if (inApp) return invoke<TextFile>("text_open", { name, text });
    const file = { path: `texts/${name}.md`, text, modified: fakeTime++ };
    fakeFiles.set(file.path, file);
    return Promise.resolve({ ...file });
  },
  read: (path: string): Promise<TextFile> => {
    if (inApp) return invoke<TextFile>("text_read", { path });
    const file = fakeFiles.get(path);
    return file ? Promise.resolve({ ...file }) : Promise.reject(new Error("gone"));
  },
  write: (path: string, text: string): Promise<number> => {
    if (inApp) return invoke<number>("text_write", { path, text });
    const file = { path, text, modified: fakeTime++ };
    fakeFiles.set(path, file);
    return Promise.resolve(file.modified);
  },
};

let editorAsked: Promise<Editor | null> | null = null;

/** Which editor the texts open in: asked once. */
export function useEditor(): Editor | null {
  const [editor, setEditor] = useState<Editor | null>(null);
  useEffect(() => {
    editorAsked ??= files.editor();
    let gone = false;
    void editorAsked.then((found) => {
      if (!gone) setEditor(found);
    });
    return () => {
      gone = true;
    };
  }, []);
  return editor;
}

/** A text open in the editor: its file, and the text both sides last agreed on. */
interface Link {
  place: string;
  key: string;
  path: string;
  text: string;
  modified: number;
}

/** By place and key. Kept while Ruddy runs, so a save made while the picker was shut is taken on its next opening. */
const links = new Map<string, Link>();
const linkId = (place: string, key: string) => `${place}\n${key}`;

/** One of the texts the picker edits. */
export interface SyncedText {
  key: string;
  text: string;
  set(value: string): void;
}

/** How often a file open in the editor is read for a save. */
const LOOK_EVERY = 900;

/**
 * The texts of one place (a thread or a project's home) in step with their files: a save in the
 * editor changes the text here, and a change here is written into the file.
 */
export function useTextFiles(place: string, texts: SyncedText[]) {
  const [, setTick] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(texts);
  latest.current = texts;
  const mine = () => [...links.values()].filter((link) => link.place === place);
  const any = mine().length > 0;

  // A save in the editor: the text here follows it. One change a look, so a second one is
  // made on the team the first one left.
  useEffect(() => {
    if (!any) return;
    let gone = false;
    const look = async () => {
      for (const link of mine()) {
        let file: TextFile;
        try {
          file = await files.read(link.path);
        } catch {
          links.delete(linkId(link.place, link.key));
          if (!gone) setTick((n) => n + 1);
          continue;
        }
        if (gone || file.modified === link.modified) continue;
        link.modified = file.modified;
        if (file.text === link.text) continue;
        link.text = file.text;
        const text = latest.current.find((t) => t.key === link.key);
        if (text && text.text !== file.text) {
          text.set(file.text);
          return;
        }
      }
    };
    void look();
    const timer = window.setInterval(() => void look(), LOOK_EVERY);
    return () => {
      gone = true;
      window.clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [place, any]);

  // A change here, or Reset: the file is written again, a moment after the typing stops.
  const shown = texts.map((t) => `${t.key}\n${t.text}`).join("\n\u0000");
  useEffect(() => {
    const stale = mine().filter((link) => {
      const text = latest.current.find((t) => t.key === link.key);
      return text && text.text !== link.text;
    });
    if (!stale.length) return;
    const timer = window.setTimeout(() => {
      for (const link of stale) {
        const text = latest.current.find((t) => t.key === link.key);
        if (!text) continue;
        link.text = text.text;
        files.write(link.path, text.text).then(
          (modified) => {
            link.modified = modified;
          },
          () => {},
        );
      }
    }, 300);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [place, shown]);

  return {
    error,
    /** Whether the text is open in the editor. */
    linked: (key: string) => links.has(linkId(place, key)),
    /** Writes the text into its file and opens it in the editor. A file has one place at a time. */
    async open(key: string, name: string, text: string) {
      setError(null);
      try {
        const file = await files.open(name, text);
        for (const [id, link] of links) if (link.path === file.path) links.delete(id);
        links.set(linkId(place, key), { place, key, path: file.path, text: file.text, modified: file.modified });
        setTick((n) => n + 1);
      } catch (err) {
        setError(String(err));
      }
    },
  };
}

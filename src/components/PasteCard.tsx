import { useEffect, useState } from "react";
import type { KeyboardEvent } from "react";
import { isPaste, previewOf } from "../lib/attachments";
import { keptOf } from "../lib/kept";
import { clock } from "../lib/turns";
import type { AttachmentRef } from "../lib/types";
import { Icon } from "./Icon";
import { TextSheet } from "./TextSheet";
import "../paste.css";

interface CardProps {
  /** "Pasted text", or a text file's name. */
  name: string;
  /** "52 lines". */
  detail: string;
  /** Its first lines, or null while they are read. */
  preview: string | null;
  /** Made from a long paste rather than a file: tagged PASTED instead of named. */
  paste: boolean;
  /** Its kept copy is gone. */
  gone?: boolean;
  onOpen(): void;
  /** In the box only: takes it off the message. Delete and Backspace do the same. */
  onRemove?(): void;
}

/** A paste or text file on its card: its first lines, then what it is. A click opens the whole of it. */
export function PasteCard({ name, detail, preview, paste, gone, onOpen, onRemove }: CardProps) {
  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
    if (onRemove && (event.key === "Backspace" || event.key === "Delete")) {
      event.preventDefault();
      onRemove();
    }
  }

  return (
    <>
      <button
        type="button"
        className={gone ? "paste-open gone" : "paste-open"}
        aria-label={`Open ${paste ? "the pasted text" : name}, ${detail}`}
        title={onRemove ? "Open to read or change it" : "Open to read it"}
        onClick={onOpen}
        onKeyDown={onKeyDown}
      >
        {gone ? (
          <span className="paste-peek gone">This {paste ? "paste" : "file"} is no longer kept.</span>
        ) : (
          <span className="paste-peek" aria-hidden="true">
            {(preview ?? "").split("\n").map((line, index) => (
              <span key={index}>{line || " "}</span>
            ))}
          </span>
        )}
        <span className="paste-foot">
          {paste ? <span className="paste-tag">PASTED</span> : <span className="paste-name">{name}</span>}
          <span className="paste-size">{detail}</span>
        </span>
      </button>
      {onRemove && (
        <button type="button" className="unattach" aria-label={`Remove ${name}`} title="Remove" onClick={onRemove}>
          <Icon name="close" small />
        </button>
      )}
    </>
  );
}

interface SentProps {
  messageId: string;
  /** Where it is among what the message carried. */
  index: number;
  file: AttachmentRef;
  /** When the message was sent. */
  at: number;
}

/** A paste or text file on a sent message. Its whole text is read back when it is opened. */
export function SentText({ messageId, index, file, at }: SentProps) {
  const [open, setOpen] = useState(false);
  const [whole, setWhole] = useState<string | null>(null);
  const [gone, setGone] = useState(false);
  const paste = isPaste(file);

  function read() {
    return keptOf(messageId).then(
      (kept) => {
        const found = kept[index];
        if (found?.kind === "text") setWhole(found.data);
        else setGone(true);
      },
      () => setGone(true),
    );
  }

  // A message sent before cards kept first lines: read once, for the card.
  useEffect(() => {
    if (file.preview === undefined) void read();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messageId, index, file.preview]);

  function openIt() {
    setOpen(true);
    if (whole === null && !gone) void read();
  }

  const preview = file.preview ?? (whole === null ? null : previewOf(whole));
  return (
    <span className={gone ? "sent-paste gone" : "sent-paste"}>
      <PasteCard name={file.name} detail={file.detail} preview={preview} paste={paste} gone={gone} onOpen={openIt} />
      {open && (
        <TextSheet
          title={paste ? "Pasted text" : file.name}
          text={whole}
          error={gone ? `This ${paste ? "paste" : "file"} is no longer kept.` : null}
          note={`sent with your message at ${clock(at)}`}
          onClose={() => setOpen(false)}
        />
      )}
    </span>
  );
}

import { api } from "./api";
import type { Attachment } from "./types";

/** What sent messages carried, read back once each while the window is open. */
const asked = new Map<string, Promise<Attachment[]>>();

/** The whole of what a sent message carried. A read that failed is tried again next time. */
export function keptOf(messageId: string): Promise<Attachment[]> {
  let found = asked.get(messageId);
  if (!found) {
    found = api.messageAttachments(messageId);
    asked.set(messageId, found);
    found.catch(() => asked.delete(messageId));
  }
  return found;
}

/** A message as Copy gives it: its pastes and text files first, as the agent got them, then the words. */
export function copiedMessage(words: string, kept: Attachment[]): string {
  const texts = kept.filter((attachment) => attachment.kind === "text").map((attachment) => attachment.data);
  return [...texts, words].filter((part) => part.trim()).join("\n\n");
}

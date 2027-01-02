import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { prefs } from "./prefs";

/**
 * Side chats (candidate A of the side chat mocks): each thread keeps its own questions on
 * the side and their answers, in the backend (side.rs), so they stay when you go to another
 * thread and after Ruddy quits. The window keeps when it last showed each one, so an answer
 * that landed while you were elsewhere marks the thread.
 */

/** One question on the side. Neither an answer nor an error: still being answered. */
export interface SideExchange {
  id: string;
  question: string;
  answer?: string;
  error?: string;
  askedAt: number;
  answeredAt?: number;
}

export interface SideChat {
  threadId: string;
  exchanges: SideExchange[];
}

/** The agents that can answer on the side: Claude Code and Codex by their own means, the others in a copy Ruddy makes. */
const ANSWER_ASIDE = new Set(["claude", "codex", "agy", "grok", "dsh", "pi"]);

export function canAnswerAside(agent: string): boolean {
  return ANSWER_ASIDE.has(agent);
}

export function answering(exchange: SideExchange): boolean {
  return exchange.answer === undefined && exchange.error === undefined;
}

/** An answer, or a failure, came after the chat was last on screen. */
export function unseen(exchanges: SideExchange[] | undefined, seenAt: number | undefined): boolean {
  return Boolean(exchanges?.some((exchange) => (exchange.answeredAt ?? 0) > (seenAt ?? 0)));
}

/** Every thread's side chat, by thread id, as the backend has them. */
export function useSideChats(): [Record<string, SideExchange[]>, (chat: SideChat) => void] {
  const [chats, setChats] = useState<Record<string, SideExchange[]>>({});
  const put = useCallback((chat: SideChat) => {
    setChats((was) => {
      const next = { ...was };
      if (chat.exchanges.length) next[chat.threadId] = chat.exchanges;
      else delete next[chat.threadId];
      return next;
    });
  }, []);
  useEffect(() => {
    let live = true;
    const stop = api.onSide(put);
    api.sideChats().then(
      (all) => {
        if (!live) return;
        // What came as events while these were read is newer.
        setChats((was) => ({ ...Object.fromEntries(all.map((chat) => [chat.threadId, chat.exchanges])), ...was }));
      },
      () => {},
    );
    return () => {
      live = false;
      stop();
    };
  }, [put]);
  return [chats, put];
}

const SEEN = "ruddy:side-seen";

function rememberedSeen(): Record<string, number> {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(SEEN) ?? "{}");
    if (!saved || typeof saved !== "object") return {};
    return Object.fromEntries(Object.entries(saved).filter((entry): entry is [string, number] => typeof entry[1] === "number"));
  } catch {
    return {};
  }
}

/** When each thread's side chat was last on screen, remembered between runs. */
export function useSideSeen(): [Record<string, number>, (threadId: string) => void] {
  const [seen, setSeen] = useState(rememberedSeen);
  const markSeen = useCallback((threadId: string) => {
    setSeen((was) => {
      const next = { ...was, [threadId]: Date.now() };
      try {
        prefs.setItem(SEEN, JSON.stringify(next));
      } catch {
        // Not kept: the mark comes back after a restart, and goes again once the chat is seen.
      }
      return next;
    });
  }, []);
  return [seen, markSeen];
}

/** What a side chat becomes as the first message of a thread of its own. */
export function asMessage(exchanges: SideExchange[]): string {
  const said = exchanges
    .filter((exchange) => exchange.answer)
    .map((exchange) => `Q: ${exchange.question}\n\nA: ${exchange.answer}`);
  return `Continuing from a side question.\n\n${said.join("\n\n")}`;
}

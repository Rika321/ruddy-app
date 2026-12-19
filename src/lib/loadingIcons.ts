import drawn from "../assets/loading-icons.json";

/**
 * The little pictures beside the live line under a running turn ("Hammering upon the anvil for 6m"):
 * one for each craft's tool, paired with its phrases in musings.ts.
 */
export type LoadingIconName =
  | "anvil"
  | "ember"
  | "loom"
  | "pottery"
  | "gear"
  | "key"
  | "blueprint"
  | "keystone"
  | "die"
  | "pawn"
  | "crown"
  | "chest"
  | "clapper"
  | "reel"
  | "lantern"
  | "mask"
  | "quill"
  | "inkwell"
  | "book"
  | "seal"
  | "spyglass"
  | "compass"
  | "lamp"
  | "ledger"
  | "scales"
  | "loupe"
  | "plumb"
  | "bell";

export const LOADING_VIEWBOX: string = drawn.viewBox;
/** By name. Typed loosely: the drawn set is read as it is, and a missing one falls back (Turn.tsx). */
export const LOADING_ICONS: Partial<Record<LoadingIconName, string>> & Record<string, string> = drawn.icons;

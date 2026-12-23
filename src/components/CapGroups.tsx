import { CAPABILITIES, isListed, tagOf } from "../lib/team";
import { capIcon, capLook } from "../lib/teamNote";
import { CapIcon } from "./CapIcon";
import { Mark } from "./Mark";

/**
 * What the words in the search make of an agent's list: the tag they would add, whether ↩ adds
 * it as your own (it is neither listed nor taken), and the groups narrowed to the capabilities
 * that hold the words, with the agent's own words last.
 */
export function capSearch(tags: string[], query: string) {
  const word = tagOf(query);
  const own = tags.filter((tag) => !isListed(tag));
  const addable = Boolean(word) && !tags.includes(word) && !isListed(word);
  const groups = [...CAPABILITIES, { name: "Yours", caps: own }]
    .map((group) => ({ name: group.name, caps: group.caps.filter((cap) => cap.toLowerCase().includes(word.toLowerCase())) }))
    .filter((group) => group.caps.length > 0 || (group.name === "Yours" && addable));
  return { word, addable, groups };
}

interface Props {
  /** The agent's tags: these are pressed. */
  tags: string[];
  /** The words in the search. */
  query: string;
  /** A capability pressed: on if it was off, off if it was on. */
  onFlip(cap: string): void;
  /** The words in the search, added as they are. */
  onAdd(): void;
}

/** Every capability in its groups, then your own words: in the Team panel's "+" and in Settings. */
export function CapGroups({ tags, query, onFlip, onAdd }: Props) {
  const { word, addable, groups } = capSearch(tags, query);
  return (
    <div className="tp-groups">
      {groups.map((group) => (
        <div className="tp-group" key={group.name}>
          <h3>{group.name}</h3>
          <div className="tp-caps">
            {group.caps.map((cap) => {
              const on = tags.includes(cap);
              return (
                <button type="button" className="tp-cap" key={cap} aria-pressed={on} data-look={capLook(cap)} onClick={() => onFlip(cap)}>
                  <CapIcon name={capIcon(cap)} />
                  {cap}
                  {on && <Mark name="check" size={12} />}
                </button>
              );
            })}
            {/* The words being written, to add as they are. */}
            {group.name === "Yours" && addable && (
              <button type="button" className="tp-sugg" data-look="yours" title="Add  ↩" onClick={onAdd}>
                <Mark name="plus" size={11} />
                <CapIcon name="yours" />
                {word}
              </button>
            )}
          </div>
        </div>
      ))}
    </div>
  );
}

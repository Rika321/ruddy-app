import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { MUSINGS, MUSINGS_BY_KIND, musingFor, musingKindFor } from "../src/lib/musings.ts";

const KINDS = ["craft", "code", "game", "movie", "writing", "research", "review"];
const drawn = JSON.parse(readFileSync(new URL("../src/assets/loading-icons.json", import.meta.url), "utf8"));

const team = (members) => ({ members: Object.fromEntries(Object.entries(members).map(([id, tags]) => [id, { on: true, tags }])) });

test("every kind has its phrases, twelve to a kind and three to a picture", () => {
  assert.deepEqual(Object.keys(MUSINGS_BY_KIND).sort(), [...KINDS].sort());
  for (const kind of KINDS) {
    const musings = MUSINGS_BY_KIND[kind];
    assert.equal(musings.length, 12, kind);
    const icons = new Map();
    for (const m of musings) icons.set(m.icon, (icons.get(m.icon) ?? 0) + 1);
    assert.equal(icons.size, 4, kind);
    for (const [icon, n] of icons) assert.equal(n, 3, `${kind} ${icon}`);
  }
  assert.equal(MUSINGS.length, 84);
  assert.equal(new Set(MUSINGS.map((m) => m.icon)).size, 28);
});

test("no phrase twice, and only plain apostrophes", () => {
  const texts = MUSINGS.map((m) => m.text);
  assert.equal(new Set(texts).size, texts.length);
  for (const text of texts) assert.doesNotMatch(text, /[\u2018\u2019]/, text);
  assert.ok(texts.includes("Turning the potter's wheel"));
  assert.ok(texts.includes("Gilding the player's crown"));
  assert.ok(texts.includes("Cueing the curtain's rise"));
});

test("every phrase's picture is drawn in loading-icons.json", () => {
  const missing = [...new Set(MUSINGS.map((m) => m.icon))].filter((icon) => typeof drawn.icons[icon] !== "string");
  assert.deepEqual(missing, []);
});

test("a turn keeps its phrase, and a kind draws from its own", () => {
  for (const kind of KINDS) {
    const since = 1_000_000 + KINDS.indexOf(kind);
    const first = musingFor(since, kind);
    assert.ok(MUSINGS_BY_KIND[kind].includes(first), kind);
    for (let i = 0; i < 5; i++) assert.equal(musingFor(since, kind), first);
  }
  // With no kind, the old crafts.
  assert.ok(MUSINGS_BY_KIND.craft.includes(musingFor(2_000_000)));
});

test("the next turn never has the same phrase or picture", () => {
  for (const kind of KINDS) {
    let last = musingFor(3_000_000, kind);
    for (let since = 3_000_001; since < 3_000_200; since++) {
      const next = musingFor(since, kind);
      assert.notEqual(next.text, last.text);
      assert.notEqual(next.icon, last.icon);
      last = next;
    }
  }
});

test("ready-made kinds, by id or name", () => {
  assert.equal(musingKindFor("Code"), "code");
  assert.equal(musingKindFor("game"), "game");
  assert.equal(musingKindFor("Game maker"), "game");
  assert.equal(musingKindFor("movie"), "movie");
  assert.equal(musingKindFor("MOVIE MAKER"), "movie");
  assert.equal(musingKindFor("Writing"), "writing");
  assert.equal(musingKindFor("research"), "research");
  assert.equal(musingKindFor("Review"), "review");
});

test("a kind you wrote, by its words", () => {
  assert.equal(musingKindFor("Short film"), "movie");
  assert.equal(musingKindFor("Board games"), "game");
  assert.equal(musingKindFor("Blog articles"), "writing");
  assert.equal(musingKindFor("API docs"), "writing");
  assert.equal(musingKindFor("Market data"), "research");
  assert.equal(musingKindFor("Security audit"), "review");
  assert.equal(musingKindFor("Code review"), "review");
  assert.equal(musingKindFor("Bug fixing"), "code");
  // A word inside another is not it: "update" is not data, "display" not play.
  assert.equal(musingKindFor("Update display"), "craft");
});

test("a team of no kind, by what its workers are asked for", () => {
  assert.equal(musingKindFor(null, team({ claude: ["makes video"], codex: ["writes code"] })), "movie");
  assert.equal(musingKindFor(null, team({ claude: ["writes code"], codex: ["makes pictures", "makes sound"] })), "game");
  assert.equal(musingKindFor(null, team({ claude: ["reviews code", "careful"], codex: ["reviews code"] })), "review");
  // Reviews code, but writes it more: code.
  assert.equal(musingKindFor(null, team({ claude: ["writes code", "reviews code"], codex: ["writes code"] })), "code");
  assert.equal(musingKindFor(null, team({ agy: ["writes articles", "searches the web"], claude: ["writes docs"] })), "writing");
  assert.equal(musingKindFor(null, team({ claude: ["searches the web", "reads long files"], agy: ["writes articles"] })), "research");
  assert.equal(musingKindFor(null, team({ codex: ["fixes bugs"], dsh: ["writes tests"] })), "code");
  // A worker not asked does not count.
  assert.equal(musingKindFor(null, { members: { claude: { on: false, tags: ["makes video"] } } }), "craft");
  // A name that says nothing falls to the team.
  assert.equal(musingKindFor("Saturday", team({ claude: ["makes video"] })), "movie");
});

test("nothing to go by: the old crafts", () => {
  assert.equal(musingKindFor(null), "craft");
  assert.equal(musingKindFor(undefined, null), "craft");
  assert.equal(musingKindFor("", { members: {} }), "craft");
  assert.equal(musingKindFor("Odds and ends"), "craft");
});

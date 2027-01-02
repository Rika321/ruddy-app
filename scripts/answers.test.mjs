import assert from "node:assert/strict";
import { test } from "node:test";
import { asksUser } from "../src/lib/answers.ts";

// The same cases as in `src-tauri/src/answers.rs`, whose `asks` this has to agree with.

test("a last line that asks is a question", () => {
  assert.equal(asksUser("Done.\n\n**Want me to commit it?**\n\n"), true);
  assert.equal(asksUser("要我提交吗？"), true);
  assert.equal(asksUser("Which one should I build (A or B)?)"), true);
  assert.equal(asksUser("Is this right? I checked it.\n\nIt is built and installed."), false);
  assert.equal(asksUser(""), false);
});

const CHINESE =
  "两个问题都查清楚了，代码还没有改。\n\n你想先做哪一个？\n\n- [1] 先修 Antigravity 的提问卡片\n- [2] 先修列表结尾的提问识别\n- [3] 两个一起做，然后跑测试";

const OPTIONS = [
  "- [1] Fix it\n- [2] Leave it",
  "- A Fix it\n- B Leave it",
  "- **A (my pick):** fix it\n- **B:** leave it",
  "* Fix it\n* Leave it",
  "+ Fix it\n+ Leave it",
  "• Fix it\n• Leave it",
  "1. Fix it\n2. Leave it",
  "9. Fix it\n10. Leave it",
  "1) Fix it\n2) Leave it",
  "[1] Fix it\n[2] Leave it",
  "(1) Fix it\n(2) Leave it",
  "(a) Fix it\n(b) Leave it",
  "A. Fix it\nB. Leave it",
  "A) Fix it\nB) Leave it",
  "**A.** Fix it\n**B)** Leave it",
  "**[1]** Fix it\n**[2]** Leave it",
  "1、修好它\n2、先不动",
  "（1）修好它\n（2）先不动",
  "【A】修好它\n【B】先不动",
  "- Fix it\n\n- Leave it\n\n",
  "- Fix it\n  now, in this thread\n- Leave it\n  for later",
  "1. Fix it\n   - here\n   - and there\n2. Leave it",
  "- Fix it",
];

test("a question right above the options a reply ends on is one", () => {
  assert.equal(asksUser(CHINESE), true);
  for (const options of OPTIONS) {
    for (const question of ["Which one?", "**Which one?**", "Which one (A or B?)", "要哪一个？"]) {
      assert.equal(asksUser(`Done.\n\n${question}\n${options}`), true, `${question} ${options}`);
      assert.equal(asksUser(`${question}\r\n\r\n${options.replaceAll("\n", "\r\n")}`), true, `${question} ${options}`);
      // The same list under words that ask nothing.
      assert.equal(asksUser(`${question}\n\nI did both:\n${options}`), false, `${question} ${options}`);
    }
    assert.equal(asksUser(options), false, options);
  }
});

const TOLD = [
  "Done.\n- Fixed A\n- Fixed B",
  "**Done**\n\n1. Fixed A\n2. Fixed B",
  "Is this right? I checked it.\n\nIt is built.",
  "Is this right? I checked it.\n- It is built.",
  "Is this right?\n\nI checked it:\n- It is built.",
  "Is this right?\n- Yes\n- No\n\nI went with yes.",
  "Is this right?\nYes, it is.",
  "Is this right?\n  I checked it.\n- It is built.",
  "Is this right?\n  I checked it.",
  "Q: Is this right?\nA: It is.",
  "Is this right?\n---",
  "Is this right?\n- - -",
  "Is this right?\n1.5 is the number.",
  "Is this right?\n2026. That was the year.",
  "Is this right?\n[docs](https://example.com) say so.",
  "Is this right?\ne.g. this one",
];

test("a list that answers or sums up is no question", () => {
  for (const told of TOLD) assert.equal(asksUser(told), false, told);
});

const CODE = [
  "```\nwhat?\n```",
  "```\nwhat?\n- A\n- B\n```",
  "~~~\nwhat?\n~~~",
  "````md\n```\nwhat?\n```\n- A\n````",
  "```\nwhat?\n```\n- Fixed A\n- Fixed B",
  "Which one?\n```\n- A\n- B\n```",
  "Which one?\n```\n- A\n```\n- B",
  // Never closed: the rest of it is code.
  "```\nwhat?",
];

const ASKED_BY_CODE = [
  "```\n- A\n```\nWhich one?",
  "```\n- A\n```\nWhich one?\n- A\n- B",
  "1. ```sh\n   npm test\n   ```\n\nShall I run it?",
  "- ```\n  npm test\n  ```\n\nShall I run it?\n- Yes\n- No",
  "```npm test``` passes.\n\nShall I commit?\n- Yes\n- No",
  "Shall I run `npm test`?\n- `yes`\n- `no`",
];

test("nothing in fenced code asks or is an option", () => {
  for (const code of CODE) assert.equal(asksUser(code), false, code);
  for (const asked of ASKED_BY_CODE) assert.equal(asksUser(asked), true, asked);
});

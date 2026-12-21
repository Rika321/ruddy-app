// The left bar (projects) and the right bar (Review, Page, Side chat), made to match.
// Each variant is CSS laid over the running app on its sample data (vite, demo api).

// The macOS window buttons, which the browser has not got: 14px, centres 23px apart, middle at y 33.
export const LIGHTS = `
:root[data-lights="on"] body::after{content:"";position:fixed;left:20px;top:26px;width:14px;height:14px;border-radius:50%;
  background:#ff5f57;box-shadow:23px 0 0 #febc2e,46px 0 0 #28c840;z-index:99;pointer-events:none}`;

// What every candidate shares: one button style for both bars' buttons, heads and feet of one
// height, the same pill for New thread, the browsers line and the files count.
const SAME = `
.pane-btn{width:32px;height:32px;border:0;background:transparent}
.pane-btn:hover{background:color-mix(in srgb,var(--text) 10%,transparent)}
.pane-btn[aria-pressed="true"]{background:transparent;border-color:transparent}
.rv-head{min-height:52px;padding-top:0;padding-bottom:0}
.rv-head > .pane-btn{align-self:center}
.review:not(.wide) > .rv-head:has(.pane-tabs){padding-bottom:0}
.rv-sub{border-top:0}
.side-top{min-height:52px}
.rv-foot{min-height:52px}
.side-foot{min-height:52px;padding:0 6px;border-top:2px solid var(--line-soft)}
.new-thread,.hb-line,.gl-total{background:var(--surface);border:2px solid var(--line-soft);border-radius:12px;box-shadow:none}
.gl-total{height:34px;padding:0 11px;font-weight:600}
.hb-line{min-height:38px;margin:6px 8px}
`;

// A card for a bar, as the conversation and the right pane already are (seam.css).
const SIDE_CARD = (bg, rim) => `
.body{padding-left:8px}
.sidebar{margin-right:10px;background:${bg};border:${rim};border-radius:22px;overflow:hidden}
.sidebar > .resize{display:none}
.side-body[data-more]{-webkit-mask-image:none;mask-image:none}
`;

export const V = {
  today: "",

  // A · Three cards: the projects get the card the chat and the right pane have. The window
  // buttons sit inside it, as in macOS 26's inset sidebars. Projects inside are plain groups
  // with a rule between them, not cards inside a card.
  a: SAME + SIDE_CARD("var(--surface)", "2px solid var(--line-soft)") + `
.side-sec{margin-top:4px;padding:2px 0 6px;background:none;border:0;border-radius:0}
.side-sec + .side-sec{padding-top:8px;border-top:2px solid var(--line-soft)}
`,

  // B · Both on the page: the right pane leaves its card and sits on the page as the projects do;
  // the chat is the one card. Inside both bars, groups are white cards (projects; Review's shelves).
  b: SAME + `
.card.with-review:not(.review-wide) > .review{background:none;border:0;border-radius:0;clip-path:none}
.side-foot,.rv-foot{border-top:0}
.gl-shelf{padding:2px 12px 12px;background:var(--surface);border:1.5px solid var(--line-soft);border-radius:14px}
.gl-shelf > .gl-shead{margin:0 -12px 6px;padding:6px 12px;background:var(--surface);border-radius:14px 14px 0 0}
.rv-files,.gl-scroll{background:none}
`,

  // C · Two trays: both bars are soft tinted trays with no rim, the chat the white card between
  // them; inside the trays, groups are white cards.
  c: SAME + SIDE_CARD("var(--band3)", "0") + `
.card.with-review:not(.review-wide) > .review{background:var(--band3);border:0}
.side-foot,.rv-foot{border-top:0}
.gl-shelf{padding:2px 12px 12px;background:var(--surface);border:1.5px solid var(--line-soft);border-radius:14px}
.gl-shelf > .gl-shead{margin:0 -12px 6px;padding:6px 12px;background:var(--surface);border-radius:14px 14px 0 0}
.rv-files,.gl-scroll{background:none}
`,
};

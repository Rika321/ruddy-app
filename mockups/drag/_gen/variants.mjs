// Dragging the left bar (projects) and the right bar (Review, Page, Side chat), and the gaps
// beside the chat. CSS laid over the running app on its sample data (vite, demo api).
// Today the left handle is a full-height mustard line over the chat card's rim, the right one a
// 4×44 grip in the gap; the gap left of the chat is 18px (8 padding + the list's 10px scrollbar
// strip), the one right of it 10px.

// The macOS window buttons, which the browser has not got.
export const LIGHTS = `
:root[data-lights="on"] body::after{content:"";position:fixed;left:20px;top:26px;width:14px;height:14px;border-radius:50%;
  background:#ff5f57;box-shadow:23px 0 0 #febc2e,46px 0 0 #28c840;z-index:99;pointer-events:none}`;

// Every candidate: both gaps 10px, everything in the left bar ending on one line. The projects
// list keeps scrolling (trackpad, wheel, keys; the fade at its foot says more lies below) but
// no longer keeps a scrollbar strip, which was the extra 10px.
const GAPS = `
.sidebar{padding-right:2px}
.side-body::-webkit-scrollbar{width:0;height:0}
.sidebar > .resize{right:-1px;width:12px}
`;

const L = ".sidebar > .resize";
const R = ".card.with-review:not(.review-wide) > .review > .resize";
const both = (s) => `${L}${s}, ${R}${s}`;

// A · Grip, both sides: today's right handle on the left too.
const A = GAPS + `
${both("::after")}{top:calc(50% - 22px)!important;bottom:auto!important;left:4px!important;width:4px;height:44px!important;
  background:var(--line)!important;border-radius:4px}
${both(":hover::after")}{opacity:.55}
${both(".dragging::after")}{background:var(--primary)!important;opacity:1}
`;

// B · Line, both sides: a mustard line down the gap, where the cards' sides are straight.
const B = GAPS + `
${both("::after")}{top:22px!important;bottom:22px!important;height:auto!important;left:4px!important;width:4px;
  background:var(--primary)!important;border-radius:2px}
${both(":hover::after")}{opacity:.6}
${both(".dragging::after")}{opacity:1}
`;

// C · Grip always there: a short quiet grip in each gap; longer under the pointer, mustard held.
const C = GAPS + `
${both("::after")}{top:calc(50% - 14px)!important;bottom:auto!important;left:4px!important;width:4px;height:28px!important;
  background:var(--line)!important;border-radius:4px;opacity:.5!important;transition:height .15s,top .15s,opacity .15s,background .15s}
${both(":hover::after")}{top:calc(50% - 22px)!important;height:44px!important;opacity:1!important}
${both(".dragging::after")}{top:calc(50% - 22px)!important;height:44px!important;background:var(--primary)!important;opacity:1!important}
`;

export const V = { today: "", a: A, b: B, c: C };

// Where each gap's middle lies, per variant, at 1600 wide with the sample's widths.
export const GAP_X = { today: { left: 255, right: 1167 }, a: { left: 259, right: 1167 }, b: { left: 259, right: 1167 }, c: { left: 259, right: 1167 } };

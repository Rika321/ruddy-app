// Edge treatments where a list scrolls under a bar: the sidebar under New thread, the chat
// under its title, Review under its files row and above the commit bar. Injected as CSS on
// the sample data (vite on PORT); shoot.mjs scrolls each list so something lies past its edge.

const FADE_TOP = (px) => `linear-gradient(to bottom, transparent 0, #000 ${px}px)`;
const FADE_BOTH = (top, bottom) =>
  `linear-gradient(to bottom, transparent 0, #000 ${top}px, #000 calc(100% - ${bottom}px), transparent)`;
const mask = (m) => `-webkit-mask-image:${m}!important;mask-image:${m}!important;`;

export const EDGES = {
  today: ``,

  // A · Fade: the list fades into the background, as the sidebar's foot does today.
  a: `
.side-body{${mask(FADE_BOTH(30, 36))}}
.conversation .scroll{${mask(FADE_TOP(30))}}
.rv-scroll{${mask(FADE_BOTH(18, 40))}}
.review .rv-foot{border-top-color:transparent}
`,

  // B · Lift: the bar casts a soft shadow on the list passing under it.
  b: `
:root{--e-sh:rgba(96,70,24,.13)}
@media (prefers-color-scheme: dark){:root{--e-sh:rgba(0,0,0,.42)}}
.side-new{position:relative;z-index:3}
.side-new::after{content:"";position:absolute;left:0;right:0;top:calc(100% + 2px);height:14px;background:linear-gradient(var(--e-sh),transparent);pointer-events:none}
.side-body{${mask(`linear-gradient(to bottom, #000 calc(100% - 36px), transparent)`)}}
.card-head::after{content:"";position:absolute;left:0;right:0;top:100%;height:14px;background:linear-gradient(var(--e-sh),transparent);pointer-events:none}
.rv-sub.code{position:relative;z-index:4}
.rv-sub.code::after{content:"";position:absolute;left:-10px;right:-10px;top:100%;height:14px;background:linear-gradient(var(--e-sh),transparent);pointer-events:none}
.review .rv-foot{position:relative;border-top-color:transparent}
.review .rv-foot::before{content:"";position:absolute;left:0;right:0;bottom:100%;height:14px;background:linear-gradient(transparent,var(--e-sh));pointer-events:none}
`,

  // C · Frost: content blurs and fades under the bar (macOS 26's scroll edge effect).
  c: `
:root{--e-side:rgba(255,248,232,.78);--e-surf:rgba(255,253,247,.8)}
@media (prefers-color-scheme: dark){:root{--e-side:rgba(33,28,20,.8);--e-surf:rgba(45,38,27,.82)}}
.side-new{position:relative;z-index:3}
.side-new::after{content:"";position:absolute;left:0;right:0;top:100%;height:34px;-webkit-backdrop-filter:blur(5px);backdrop-filter:blur(5px);background:linear-gradient(var(--e-side),transparent);${mask("linear-gradient(#000 40%, transparent)")}pointer-events:none}
.side-body{${mask(`linear-gradient(to bottom, #000 calc(100% - 36px), transparent)`)}}
.card-head::after{content:"";position:absolute;left:0;right:0;top:100%;height:34px;-webkit-backdrop-filter:blur(5px);backdrop-filter:blur(5px);background:linear-gradient(var(--e-surf),transparent);${mask("linear-gradient(#000 40%, transparent)")}pointer-events:none}
.rv-sub.code{position:relative;z-index:4}
.rv-sub.code::after{content:"";position:absolute;left:-10px;right:-10px;top:100%;height:26px;-webkit-backdrop-filter:blur(4px);backdrop-filter:blur(4px);background:linear-gradient(var(--e-surf),transparent);${mask("linear-gradient(#000 35%, transparent)")}pointer-events:none}
.review .rv-foot{position:relative;border-top-color:transparent}
.review .rv-foot::before{content:"";position:absolute;left:0;right:0;bottom:100%;height:40px;-webkit-backdrop-filter:blur(5px);backdrop-filter:blur(5px);background:linear-gradient(transparent,var(--e-surf));${mask("linear-gradient(transparent, #000 60%)")}pointer-events:none}
`,
};

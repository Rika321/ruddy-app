export const V = {
today: ``,
a: `
.card.with-review{background:transparent;border:0;border-radius:0;overflow:visible;column-gap:10px}
.card.with-review::before{content:"";grid-row:1/-1;grid-column:1;background:var(--surface);border:2px solid var(--line-soft);border-radius:22px}
.card.with-review>.card-head{margin:2px 2px 0 2px;background:transparent}
.card.with-review>.main{margin:0 2px 2px 2px;background:transparent;border-radius:0 0 20px 20px;overflow:hidden}
.card.with-review>.review{border:2px solid var(--line-soft);border-radius:22px;background:var(--surface);overflow:visible}
.card.with-review>.review>.resize{left:-12px;width:12px;overflow:visible}
.card.with-review>.review>.resize::after{top:calc(50% - 22px);bottom:auto;height:44px;left:4px;width:4px;border-radius:4px;background:var(--line);opacity:0}
.card.with-review>.review>.resize:hover::after,.card.with-review>.review>.resize.hov::after{opacity:.55}
.card.with-review>.review>.resize.dragging::after{opacity:1;background:var(--primary)}
`,
b: `
.card.with-review>.review{border-left:1px solid var(--b-hair);background:var(--b-tint)}
:root{--b-tint:#fbf3e0;--b-hair:rgba(154,130,95,.30)}
@media (prefers-color-scheme: dark){:root{--b-tint:#272017;--b-hair:rgba(251,243,221,.09)}}
.card.with-review>.review>.resize{left:-5px;width:9px}
.card.with-review>.review>.resize::after{left:3px;width:2px;border-radius:1px;background:var(--primary)}
.card.with-review>.review>.resize.hov::after{opacity:1}
`,
c: `
.card.with-review>.review{border-left:0;background:var(--page);margin:8px 8px 8px 0;border:1.5px solid var(--c-rim);border-radius:16px;overflow:visible;box-shadow:0 1px 2px var(--c-sh1),0 6px 18px var(--c-sh2)}
:root{--c-rim:#ecdcb4;--c-sh1:rgba(80,58,20,.06);--c-sh2:rgba(80,58,20,.07)}
@media (prefers-color-scheme: dark){:root{--c-rim:#3d3220;--c-sh1:rgba(0,0,0,.3);--c-sh2:rgba(0,0,0,.25)}}
.card.with-review>.review>.resize{left:-9px;width:9px}
.card.with-review>.review>.resize::after{top:calc(50% - 20px);bottom:auto;height:40px;left:3px;width:3px;border-radius:3px;background:var(--line)}
.card.with-review>.review>.resize.hov::after{opacity:.6}
`,
};

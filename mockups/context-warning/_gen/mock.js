(v) => {
  document.querySelectorAll('.mk').forEach(e => e.remove());
  document.body.dataset.mk = v;
  let st = document.getElementById('mk-style');
  if (!st) { st = document.createElement('style'); st.id = 'mk-style'; document.head.appendChild(st); }
  st.textContent = `
  body:not([data-mk="today"]) .ctx-note{display:none}
  .mk-ring{display:block;flex:none}
  .mk-ring .t{fill:none;stroke:var(--line-soft);stroke-width:2.6}
  .mk-ring .a{fill:none;stroke:currentColor;stroke-width:2.6;stroke-linecap:round}
  /* A: a strip like Goal */
  .run-strip.mk-a{background:color-mix(in srgb,var(--bad-text) 9%,var(--band3));border-color:color-mix(in srgb,var(--bad-text) 28%,var(--line-soft))}
  .run-strip.mk-a strong{color:var(--bad-text)}
  .run-strip.mk-a .mk-ring{color:var(--bad-text)}
  /* B: a tray on top of the box */
  .mk-tray{display:flex;align-items:center;gap:10px;margin:0 14px -2px;padding:6px 6px 8px 14px;background:color-mix(in srgb,var(--bad-text) 9%,var(--band3));border:1.5px solid color-mix(in srgb,var(--bad-text) 26%,var(--box-rim));border-bottom:0;border-radius:16px 16px 0 0;font-size:12.5px;color:var(--text-1)}
  .mk-tray strong{color:var(--bad-text);font-weight:700;font-variant-numeric:tabular-nums}
  .mk-bar{position:relative;flex:1;height:7px;border-radius:99px;background:color-mix(in srgb,var(--text) 9%,transparent);overflow:visible}
  .mk-bar i{position:absolute;inset:0 auto 0 0;border-radius:99px;background:var(--bad-text)}
  .mk-bar b{position:absolute;top:-3px;bottom:-3px;width:2px;border-radius:2px;background:var(--text-1)}
  /* C: the ring becomes the warning */
  body[data-mk="c"] .composer .ctx-ring .ctx-ring-button{display:none}
  .mk-pill{display:inline-flex;align-items:center;height:32px;border-radius:999px;background:color-mix(in srgb,var(--bad-text) 12%,transparent);color:var(--bad-text);font-size:12.5px;font-weight:700;font-variant-numeric:tabular-nums;white-space:nowrap}
  .mk-pill > span{display:inline-flex;align-items:center;gap:6px;height:100%;padding:0 9px 0 8px}
  .mk-pill > button{height:24px;margin-right:4px;padding:0 10px;border:0;border-radius:999px;background:var(--surface);color:var(--text);font:inherit;font-weight:700;box-shadow:0 0 0 1.5px color-mix(in srgb,var(--bad-text) 30%,transparent)}
  `;
  const R = 2 * Math.PI * 7.5;
  const ring = (s) => `<svg class="mk-ring" viewBox="0 0 20 20" width="${s}" height="${s}"><circle class="t" cx="10" cy="10" r="7.5"/><circle class="a" cx="10" cy="10" r="7.5" stroke-dasharray="${(R*.94).toFixed(2)} ${R.toFixed(2)}" transform="rotate(-90 10 10)"/></svg>`;
  const comp = document.querySelector('.composer');
  if (v === 'a') {
    let strips = document.querySelector('.run-strips');
    const d = document.createElement('div');
    d.className = 'run-strip mk mk-a';
    d.innerHTML = `${ring(16)}<strong>Context 94%</strong><span class="run-text">nearly full</span><span class="run-meta">compacts at 244.8k</span><button class="run-act tap">Compact</button>`;
    strips.appendChild(d);
  }
  if (v === 'b') {
    const d = document.createElement('div');
    d.className = 'mk mk-tray';
    d.innerHTML = `<strong>94%</strong><span class="mk-bar"><i style="width:94%"></i><b style="left:94.7%"></b></span><span>Context</span><button class="run-act tap">Compact</button>`;
    comp.parentElement.insertBefore(d, comp);
  }
  if (v === 'c') {
    const host = document.querySelector('.composer .ctx-ring');
    const d = document.createElement('span');
    d.className = 'mk mk-pill';
    d.innerHTML = `<span>${ring(18)}94%</span><button>Compact</button>`;
    host.appendChild(d);
  }
  return v;
}

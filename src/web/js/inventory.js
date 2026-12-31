'use strict';
/* ═══════════════ Inventory ═══════════════ */
async function renderInventory(root) {
  const p = state.params;
  const page = Math.max(1, Number(p.page || 1));
  const q = p.q || '';
  const pageSize = 20;
  root.innerHTML = `<div class="tiles">${skCard(96)}${skCard(96)}${skCard(96)}${skCard(96)}</div><div class="card sk" style="height:420px"></div>`;
  let data, stats, alerts;
  try {
    const qs = new URLSearchParams({ page, page_size: pageSize, kind: 'sku' });
    if (q) qs.set('q', q);
    [data, stats, alerts] = await Promise.all([api('/api/items?' + qs), api('/api/stats'), api('/api/alerts')]);
  } catch (e) { root.innerHTML = errorState(e.message); return; }
  state.stats = stats;
  const lowCount = (alerts.low_stock || []).length;
  const items = data.items || [];

  const rows = items.map(it => {
    const stocks = it.stocks || [];
    const total = it.total_stock || 0;
    const low = it.low_stock > 0 && total <= it.low_stock;
    const dist = stocks.length ? stocks.map(s => `${esc(s.location || '未知位置')} ${s.qty}`).join(' · ') : '暂无库存';
    return `<tr>
      <td><div class="name" data-act="open-detail" data-id="${it.id}">${esc(it.name)}</div><div class="sub">${esc(it.sku_code || ('SKU #' + it.id))}${it.category ? ' · ' + esc(it.category) : ''}</div></td>
      <td>
        <div style="display:flex;align-items:baseline;gap:8px;flex-wrap:wrap"><span class="num" style="font-size:16px;font-weight:600">${num(total)}</span><span class="sub">${esc(it.unit || '件')}</span>${low ? `<span class="pill" style="--c:210,69,42">低库存</span>` : ''}</div>
        <div class="sub" style="margin-top:3px">${dist}</div>
      </td>
      <td><div class="num">${money(it.cost)}</div><div class="sub">售价 ${money(it.price)}</div></td>
      <td><span class="sub num" style="font-size:11.5px">${dstr(it.updated_ts, false)}</span></td>
      <td><div class="actions">
        <button class="btn btn-ghost btn-sm" data-act="stock-open" data-id="${it.id}">库存操作</button>
        <button class="btn-text" data-act="edit-item" data-id="${it.id}">编辑</button>
        <button class="btn-text btn-danger" data-act="delete-item" data-id="${it.id}">删除</button>
      </div></td>
    </tr>`;
  }).join('');

  const tableHtml = items.length ? `
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>商品</th><th>库存分布</th><th>成本 / 售价</th><th>最近更新</th><th style="text-align:right">操作</th></tr></thead>
      <tbody>${rows}</tbody>
    </table></div>
    ${pagerHtml(page, pageSize, data.total || 0)}`
    : emptyState('还没有商品 SKU', q ? '换个关键词试试' : '创建商品后即可进行入库、出库、盘点与移仓', `<button class="btn btn-ink btn-sm" data-act="quick-sku">＋ 新增商品 SKU</button>`);

  root.innerHTML = `
  <div class="tiles reveal">
    <div class="tile"><div class="tile-label">SKU 总数</div><div class="tile-val">${num(stats.sku_count || 0)}<small style="margin-left:3px">个</small></div><div class="tile-sub">在售商品条目</div></div>
    <div class="tile"><div class="tile-label">库存占用成本</div><div class="tile-val"><small>¥</small>${nf.format(Math.round(stats.stock_cost_value || 0))}</div><div class="tile-sub">当前库存的采购成本</div></div>
    <div class="tile"><div class="tile-label">零售估值</div><div class="tile-val"><small>¥</small>${nf.format(Math.round(stats.stock_retail_value || 0))}</div><div class="tile-sub">按售价计算的回款预期</div></div>
    <div class="tile"><div class="tile-label">低库存预警</div><div class="tile-val" style="color:${lowCount ? 'var(--red)' : 'inherit'}">${lowCount}<small style="margin-left:3px">个</small></div><div class="tile-sub">${lowCount ? '建议尽快补货' : '库存水位健康'}</div></div>
  </div>
  <div class="filterbar reveal" style="animation-delay:.05s">
    <form class="search" data-form="inv-filter" autocomplete="off">
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/></svg>
      <input name="q" value="${esc(q)}" placeholder="搜索商品名称 / 编码…">
    </form>
    <div class="filter-meta">共 ${data.total || 0} 个 SKU</div>
  </div>
  <div class="card tbl-card reveal" style="animation-delay:.09s">${tableHtml}</div>`;
}

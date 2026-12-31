'use strict';
/* ═══════════════ Overview ═══════════════ */
async function renderOverview(root) {
  root.innerHTML = `<div class="card sk" style="height:250px;margin-bottom:20px"></div><div class="grid g-ov">${skCard(320)}${skCard(320)}${skCard(220)}${skCard(220)}</div>`;
  const idleDays = Number(state.params.idle_days || 30);
  let stats, alerts, led;
  try {
    [stats, alerts, led] = await Promise.all([
      api('/api/stats'),
      api('/api/alerts?idle_days=' + idleDays),
      api('/api/ledger?page=1&page_size=7'),
    ]);
  } catch (e) { root.innerHTML = errorState(e.message); return; }
  state.stats = stats;

  const sd = stats.status_dist || {};
  const assetCount = stats.asset_count || 0;
  const util = Math.round((stats.utilization || 0) * 100);
  const low = alerts.low_stock || [];
  const idle = alerts.idle_assets || [];
  const lowStockCnt = low.length;
  const today = new Date().toLocaleDateString('zh-CN', { year: 'numeric', month: 'long', day: 'numeric' });
  const C = 2 * Math.PI * 46;
  const off = C * (1 - Math.max(0, Math.min(1, util / 100)));

  // 状态分布（按数量 / 按价值可切换）
  const sdMode = state.ovSdMode === 'value' ? 'value' : 'count';
  const sdv = stats.status_value_dist || {};
  const sdVal = s => (sdMode === 'value' ? (Number(sdv[s]) || 0) : (sd[s] || 0));
  const sdTotal = STATUS.reduce((a, s) => a + sdVal(s), 0);
  const segHtml = STATUS.map(s => {
    const c = sdVal(s);
    const pct = sdTotal ? (c / sdTotal * 100) : 0;
    return c > 0 ? `<i style="width:${pct}%;background:rgb(${STRGB[s]})" title="${s} ${sdMode === 'value' ? money(c) : c + ' 件'}"></i>` : '';
  }).join('');
  const legendHtml = STATUS.map(s => {
    const c = sdVal(s);
    const pct = sdTotal ? Math.round(c / sdTotal * 100) : 0;
    const vTxt = sdMode === 'value' ? money(c) : `${c} 件`;
    return `<div class="legend-row"><span class="swatch" style="background:rgb(${STRGB[s]})"></span><span class="legend-name">${s}</span><span class="legend-val">${vTxt}</span><span class="legend-pct">${pct}%</span></div>`;
  }).join('');
  const sdToggle = `<div class="filters"><button class="chip ${sdMode === 'count' ? 'on' : ''}" data-act="sd-mode" data-mode="count">按数量</button><button class="chip ${sdMode === 'value' ? 'on' : ''}" data-act="sd-mode" data-mode="value">按价值</button></div>`;

  // 构成条形图（分组 / 分类共用）
  const distBars = (arr, key, emptyTitle, emptyHint) => {
    const list = (arr || []).slice().sort((a, b) => (b.value - a.value) || (b.count - a.count)).slice(0, 7);
    const maxVal = Math.max(1, ...list.map(c => c.value || 0));
    return list.length ? list.map(c => {
      const w = c.value > 0 ? Math.max(3, c.value / maxVal * 100) : Math.max(3, c.count / Math.max(1, Math.max(...list.map(x => x.count))) * 100);
      const valTxt = c.value > 0 ? `${c.count} 件 · ${money(c.value)}` : `${c.count} 件`;
      return `<div class="barrow"><span class="b-row-label">${esc(c[key])}</span><span class="b-row-val">${valTxt}</span><div class="bar-track"><div class="bar-fill" style="width:${w.toFixed(1)}%"></div></div></div>`;
    }).join('') : emptyState(emptyTitle, emptyHint);
  };
  // 分组构成（一个分组可包含不同分类）
  const groupHtml = distBars(stats.group_dist, 'group', '暂无分组数据', '创建资产或商品并为它们设置分组');
  // 分类构成
  const catHtml = distBars(stats.category_dist, 'category', '暂无分类数据', '创建资产或商品并为它们设置分类');

  // 闲置资产
  const daysChips = [7, 30, 90].map(d => `<button class="chip ${idleDays === d ? 'on' : ''}" data-act="idle-days" data-days="${d}">${d} 天+</button>`).join('');
  const idleHtml = idle.length ? idle.map(a => `
    <div class="alert-row" data-act="open-detail" data-id="${a.id}">
      <div style="min-width:0"><div class="alert-name">${esc(a.name)}</div><div class="alert-sub">${esc([a.group, a.category || '未分类'].filter(Boolean).join(' · '))}</div></div>
      <span class="alert-num idle">闲置 ${a.idle_days} 天</span>
    </div>`).join('')
    : emptyState('没有长期闲置的资产', '所有闲置资产都在阈值内，资源周转良好');

  // 低库存
  const lowHtml = low.length ? low.map(a => `
    <div class="alert-row" data-act="open-detail" data-id="${a.id}">
      <div style="min-width:0"><div class="alert-name">${esc(a.name)}</div><div class="alert-sub">${esc(a.sku_code || ('SKU #' + a.id))}</div></div>
      <span class="alert-num warn">${a.total_stock} / ${a.low_stock}</span>
    </div>`).join('')
    : emptyState('库存水位健康', '没有触发低库存阈值的商品');

  // 位置分布（资产 + 商品库存）
  const locs = (stats.locations || []).slice().sort((a, b) => b.total_qty - a.total_qty);
  const maxQty = Math.max(1, ...locs.map(l => l.total_qty));
  const locAssetSum = locs.reduce((a, l) => a + (l.asset_count || 0), 0);
  const locSkuSum = locs.reduce((a, l) => a + (l.sku_qty || 0), 0);
  const locHtml = locs.length ? locs.map(l => `<div class="barrow" title="资产 ${l.asset_count || 0} 件 · 商品库存 ${l.sku_qty || 0} 件"><span class="b-row-label">${esc(l.name)}</span><span class="b-row-val">${num(l.total_qty)} 件</span><div class="bar-track"><div class="bar-fill red" style="width:${Math.max(3, l.total_qty / maxQty * 100).toFixed(1)}%"></div></div></div>`).join('')
    : emptyState('暂无位置', '前往「地点」页面创建仓库或存放位置');

  // 最近动态
  const locMap = {};
  locs.forEach(l => { locMap[l.id] = l.name; });
  const events = led.events || [];
  const recentHtml = events.length ? `<div class="tl">${events.map(ev => ledgerRow(ev, locMap)).join('')}</div>` : emptyState('还没有操作记录', '任何创建、流转、出入库都会记录在流水里');

  root.innerHTML = `
  <section class="hero reveal">
    <div class="hero-top">
      <div>
        <div class="kicker-light">ASSET LEDGER · 资产全景 · ${esc(today)}</div>
        <h2 class="hero-title">让闲置的资源，<br>重新<em>流动</em>起来。</h2>
        <div class="hero-sub">资产 ${assetCount} 件${(stats.composite_count || stats.sub_count) ? `（含组合 ${stats.composite_count || 0} 组 · 附属子物品 ${stats.sub_count || 0} 件）` : ''} · 商品 ${stats.sku_count || 0} 个 · 覆盖 ${locs.length} 个存放位置，数据全部保存在本机。</div>
      </div>
      <div class="ring" title="在用率 = 在用资产 / 全部资产">
        <svg width="106" height="106" viewBox="0 0 106 106">
          <circle class="ring-track" cx="53" cy="53" r="46"></circle>
          <circle class="ring-fill" cx="53" cy="53" r="46" stroke-dasharray="${C.toFixed(2)}" stroke-dashoffset="${off.toFixed(2)}"></circle>
        </svg>
        <div class="ring-label">${util}%<span>在用率</span></div>
      </div>
    </div>
    <div class="hero-stats">
      <div class="hstat"><div class="hstat-label">资产总值</div><div class="hstat-val"><small>¥</small>${nf.format(Math.round(stats.asset_value || 0))}</div><div class="hstat-sub">共 ${assetCount} 件资产 · 在用 ${sd['在用'] || 0} 件</div></div>
      <div class="hstat"><div class="hstat-label">库存占用成本</div><div class="hstat-val"><small>¥</small>${nf.format(Math.round(stats.stock_cost_value || 0))}</div><div class="hstat-sub">零售估值 ${money(stats.stock_retail_value || 0)} · ${stats.sku_count || 0} 个 SKU</div></div>
      <div class="hstat"><div class="hstat-label">商品与仓库</div><div class="hstat-val">${num(stats.sku_count || 0)}<small style="margin-left:4px">个 SKU</small></div><div class="hstat-sub">分布在 ${locs.length} 个位置 · 资产 ${locAssetSum} 件 + 商品 ${locSkuSum} 件</div></div>
      <div class="hstat"><div class="hstat-label">待处理预警</div><div class="hstat-val">${lowStockCnt + idle.length}<small style="margin-left:4px">项</small></div><div class="hstat-sub">低库存 ${lowStockCnt} 个 · 闲置超 ${idleDays} 天 ${idle.length} 件</div></div>
    </div>
  </section>
  <div class="grid g-ov">
    <div class="card reveal" style="animation-delay:.05s">
      <div class="card-head"><div><div class="card-kicker">Status · 状态</div><div class="card-title">资产状态分布</div></div><div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap"><span class="card-meta">${sdMode === 'value' ? '共 ' + money(sdTotal) : '共 ' + assetCount + ' 件'}</span>${sdToggle}</div></div>
      <div class="seg">${segHtml || '<i style="width:100%;background:rgba(23,25,27,.08)"></i>'}</div>
      <div class="legend">${legendHtml}</div>
    </div>
    <div class="card reveal" style="animation-delay:.09s">
      <div class="card-head"><div><div class="card-kicker">Group · 分组</div><div class="card-title">分组构成</div></div><div class="card-meta">可跨分类归组 · 按价值</div></div>
      <div>${groupHtml}</div>
    </div>
    <div class="card reveal" style="animation-delay:.13s">
      <div class="card-head"><div><div class="card-kicker">Category · 分类</div><div class="card-title">分类构成</div></div><div class="card-meta">按价值排序</div></div>
      <div>${catHtml}</div>
    </div>
    <div class="card reveal" style="animation-delay:.17s">
      <div class="card-head"><div><div class="card-kicker">Idle · 闲置</div><div class="card-title">闲置资产 · 可再利用</div></div><div class="filters">${daysChips}</div></div>
      <div>${idleHtml}</div>
    </div>
    <div class="card reveal" style="animation-delay:.21s">
      <div class="card-head"><div><div class="card-kicker">Low Stock · 补货</div><div class="card-title">低库存预警</div></div><button class="link-more" data-act="nav" data-page="inventory">库存管理 →</button></div>
      <div>${lowHtml}</div>
    </div>
    <div class="card reveal" style="animation-delay:.25s">
      <div class="card-head"><div><div class="card-kicker">Warehouses · 位置</div><div class="card-title">位置分布 · 资产与库存</div></div><button class="link-more" data-act="nav" data-page="locations">管理地点 →</button></div>
      <div>${locHtml}</div>
    </div>
    <div class="card span2 reveal" style="animation-delay:.29s">
      <div class="card-head"><div><div class="card-kicker">Activity · 动态</div><div class="card-title">最近操作</div></div><button class="link-more" data-act="nav" data-page="ledger">查看全部流水 →</button></div>
      ${recentHtml}
    </div>
  </div>`;
}

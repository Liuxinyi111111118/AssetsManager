'use strict';
/* ═══════════════ Detail drawer ═══════════════ */
async function openDetail(id) {
  state.detailId = id;
  const root = $('#drawer-root');
  root.classList.add('open');
  root.innerHTML = `<div class="drawer-mask" data-act="close-drawer"></div><div class="drawer"><div class="sk sk-line" style="width:40%"></div><div class="sk" style="height:56px;margin:14px 0"></div><div class="sk" style="height:240px"></div></div>`;
  try {
    const [it, led, ls] = await Promise.all([
      api('/api/items/' + id),
      api('/api/ledger?item_id=' + id + '&page_size=40'),
      api('/api/locations'),
    ]);
    state._locs = ls.locations || [];
    if (state.detailId !== id) return;
    root.innerHTML = `<div class="drawer-mask" data-act="close-drawer"></div><div class="drawer">${detailHtml(it, led.events || [], state._locs)}</div>`;
  } catch (e) {
    if (state.detailId !== id) return;
    root.innerHTML = `<div class="drawer-mask" data-act="close-drawer"></div><div class="drawer">${errorState(e.message)}</div>`;
  }
}
function childRowHtml(c, parentId, rel) {
  return `<div class="child-row" data-act="open-detail" data-id="${c.id}">
    <div style="min-width:0"><div class="cname">${esc(c.name)}${rel === 'part' ? ' <span class="rel-badge part">零件</span>' : ''}</div><div class="csub">#${c.id}${c.category ? ' · ' + esc(c.category) : ''} · ${esc(c.status || '在用')}</div></div>
    <span class="cval">${money(c.cost)}</span>
    <button class="btn-text ${rel === 'part' ? 'btn-danger' : ''}" data-act="unlink-item" data-id="${parentId}" data-child="${c.id}" data-part="${rel === 'part' ? '1' : '0'}">${rel === 'part' ? '拆解' : '解除'}</button>
  </div>`;
}
function detailHtml(it, events, locs) {
  const locMap = {};
  locs.forEach(l => { locMap[l.id] = l.name; });
  const isSku = it.kind === 'sku';
  const stocks = it.stocks || [];
  const isPart = it.rel === 'part';
  const kids = it.children || [];
  const subKids = kids.filter(c => c.rel === 'sub');
  const partKids = kids.filter(c => c.rel === 'part');
  const partSum = partKids.reduce((a, c) => a + (Number(c.cost) || 0), 0);
  return `
  <div class="drawer-head">
    <div><div class="card-kicker">${isSku ? 'SKU' : 'ASSET'} · #${it.id}</div><div class="drawer-name">${esc(it.name)}</div></div>
    <button class="x-btn" data-act="close-drawer">×</button>
  </div>
  <div style="margin-top:12px;display:flex;gap:6px;flex-wrap:wrap;align-items:center">
    ${isSku ? '' : pill(it.status)}
    ${it.group ? `<span class="tagmini" title="分组">${esc(it.group)}</span>` : ''}
    ${it.category ? `<span class="tagmini" title="分类">${esc(it.category)}</span>` : ''}
    ${(!isSku && it.parent_id) ? `<span class="rel-badge${isPart ? ' part' : ''}">${isPart ? '组成零件' : '附属子物品'}</span>` : ''}
  </div>
  ${(!isSku && it.parent_id) ? `<div class="rel-banner${isPart ? ' part' : ''}">
    <span>${isPart ? '已并入组合物品' : '附属于'} <b>「${esc(it.parent_name || ('#' + it.parent_id))}」</b></span>
    <button class="btn-text" data-act="open-detail" data-id="${it.parent_id}">打开父物品 →</button>
    <button class="btn-text btn-danger" data-act="unlink-item" data-id="${it.parent_id}" data-child="${it.id}" data-part="${isPart ? '1' : '0'}">${isPart ? '拆解' : '解除附属'}</button>
  </div>` : ''}
  <div class="meta-grid">
    ${isSku
      ? `<div><div class="meta-k">成本价</div><div class="meta-v num">${money(it.cost)}</div></div>
         <div><div class="meta-k">售价</div><div class="meta-v num">${money(it.price)}</div></div>
         <div><div class="meta-k">总库存</div><div class="meta-v num">${num(it.total_stock || 0)} ${esc(it.unit || '件')}</div></div>
         <div><div class="meta-k">低库存阈值</div><div class="meta-v num">${num(it.low_stock || 0)}</div></div>
         <div><div class="meta-k">SKU 编码</div><div class="meta-v">${esc(it.sku_code || '—')}</div></div>`
      : `<div><div class="meta-k">价值</div><div class="meta-v num">${money(it.cost)}</div></div>
         <div><div class="meta-k">存放位置</div><div class="meta-v">${esc(it.location || '未指定')}</div></div>
         <div><div class="meta-k">购入日期</div><div class="meta-v">${esc(it.acquired_at || '—')}</div></div>
         <div><div class="meta-k">分组</div><div class="meta-v">${esc(it.group || '未分组')}</div></div>
         <div><div class="meta-k">分类</div><div class="meta-v">${esc(it.category || '未分类')}</div></div>`}
    <div><div class="meta-k">创建时间</div><div class="meta-v num" style="font-size:12px">${dstr(it.created_ts)}</div></div>
    <div><div class="meta-k">最近更新</div><div class="meta-v num" style="font-size:12px">${dstr(it.updated_ts)}</div></div>
  </div>
  ${isSku ? `<div class="detail-block">
    <div class="detail-label">库存分布 · STOCK BY LOCATION</div>
    ${stocks.length
      ? `<div class="tl">${stocks.map(s => `<div class="alert-row" style="cursor:default"><div><div class="alert-name">${esc(s.location || '未知位置')}</div><div class="alert-sub">位置 #${s.location_id}</div></div><span class="alert-num">${num(s.qty)} ${esc(it.unit || '件')}</span></div>`).join('')}</div>`
      : '<div class="detail-note">暂无库存，点击下方「库存操作」进行入库</div>'}
  </div>` : ''}
  ${isSku ? '' : `
  <div class="detail-block">
    <div class="detail-label-row">
      <span class="detail-label">附属子物品 · SUB-ITEMS (${subKids.length})</span>
      <span><button class="btn-text" data-act="sub-new" data-id="${it.id}">＋ 新增</button><button class="btn-text" data-act="link-open" data-id="${it.id}" data-rel="sub">关联已有</button></span>
    </div>
    ${subKids.length
      ? `<div class="child-list">${subKids.map(c => childRowHtml(c, it.id, 'sub')).join('')}</div>`
      : '<div class="child-empty">暂未关联附属子物品。例如加装在设备里的内存、硬盘、扩展坞等：可单独建档并挂在此物品下，仍独立计入台账与统计。</div>'}
  </div>
  <div class="detail-block">
    <div class="detail-label-row">
      <span class="detail-label">组成零件 · COMPONENTS (${partKids.length})${partKids.length ? ` · 合计 ${money(partSum)}` : ''}</span>
      <span><button class="btn-text" data-act="link-open" data-id="${it.id}" data-rel="part">＋ 选择零件组装</button></span>
    </div>
    ${partKids.length
      ? `<div class="child-list">${partKids.map(c => childRowHtml(c, it.id, 'part')).join('')}</div>`
      : '<div class="child-empty">把零件组装成当前物品：选择已有资产作为组成零件并入后，零件从台账与统计中吸收（不重复计价），可随时拆解恢复。</div>'}
  </div>`}
  ${it.note ? `<div class="detail-block"><div class="detail-label">备注 · NOTE</div><div class="detail-note">${esc(it.note)}</div></div>` : ''}
  ${isSku ? '' : `<div class="detail-block"><div class="detail-label">状态流转 · STATUS</div><div class="chips">${STATUS.map(s => `<button class="chip ${s === it.status ? 'on' : ''}" data-act="status-set" data-id="${it.id}" data-status="${s}" ${s === it.status ? 'disabled' : ''}>${s}</button>`).join('')}</div>${isPart ? '<div class="sub" style="margin-top:8px">提示：组成零件已并入组合物品，状态作为单独标记，不影响组合的价值统计。</div>' : ''}</div>`}
  <div class="detail-actions">
    ${isSku ? `<button class="btn btn-ink btn-sm" data-act="stock-open" data-id="${it.id}">库存操作</button>` : ''}
    <button class="btn btn-ghost btn-sm" data-act="edit-item" data-id="${it.id}">编辑</button>
    <button class="btn btn-ghost btn-sm btn-danger" data-act="delete-item" data-id="${it.id}" style="border-color:rgba(210,69,42,.35)">删除</button>
  </div>
  <div class="detail-block" style="margin-top:22px">
    <div class="detail-label">操作流水 · HISTORY (${events.length})</div>
    ${events.length ? `<div class="tl">${events.map(ev => ledgerRow(ev, locMap)).join('')}</div>` : '<div class="detail-note">暂无操作记录</div>'}
  </div>`;
}

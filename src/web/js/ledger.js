'use strict';
/* ═══════════════ Ledger ═══════════════ */
function ledgerBadge(type) {
  const m = {
    create: ['新建', ''], update: ['更新', ''], delete: ['删除', 'del'], status: ['状态', 'sts'],
    in: ['入库', 'in'], out: ['出库', 'out'], adjust: ['盘点', 'adj'], transfer: ['移仓', 'trf'],
    loc_create: ['位置', ''], loc_update: ['位置', ''], loc_delete: ['位置', 'del'], link: ['关联', 'sts'], unlink: ['解除', 'adj'],
  };
  const [label, cls] = m[type] || [type || '事件', ''];
  return `<span class="tbadge ${cls}">${label}</span>`;
}
function ledgerDesc(ev, locMap) {
  const t = ev.type || '';
  const locName = id => (locMap && locMap[id]) || (id ? '位置 #' + id : '—');
  const name = ev.item_name || (ev.data && ev.data.name) || ev.name || '—';
  switch (t) {
    case 'create': return `<b>${esc(name)}</b> · 新建${ev.data && ev.data.kind === 'sku' ? '商品' : '资产'}`;
    case 'update': return `<b>${esc(name)}</b> · 更新资料`;
    case 'delete': return `<b>${esc(name)}</b> · 删除条目`;
    case 'status': return `<b>${esc(name)}</b> · 状态流转 → ${pill(ev.to_status)}`;
    case 'in': return `<b>${esc(name)}</b> · 入库 <span class="num">+${ev.delta || 0}</span> 至 ${esc(locName(ev.loc))}`;
    case 'out': return `<b>${esc(name)}</b> · 出库 <span class="num">−${ev.delta || 0}</span> 自 ${esc(locName(ev.loc))}`;
    case 'adjust': return `<b>${esc(name)}</b> · 盘点为 <span class="num">${ev.delta || 0}</span> 件（${esc(locName(ev.loc))}）`;
    case 'transfer': return `<b>${esc(name)}</b> · 移仓 <span class="num">${ev.delta || 0}</span> 件：${esc(locName(ev.loc))} → ${esc(locName(ev.to_loc))}`;
    case 'loc_create': return `新增存放位置 <b>${esc(ev.name || '—')}</b>`;
    case 'loc_update': return `位置改名 <b>${esc(ev.old_name || '—')}</b> → <b>${esc(ev.name || '—')}</b>`;
    case 'loc_delete': return `删除存放位置 <b>${esc(ev.name || '—')}</b>`;
    case 'link': {
      const child = ev.child_name || ('#' + (ev.child_id || ''));
      return ev.rel === 'part'
        ? `<b>${esc(name)}</b> · 组装并入零件 <b>${esc(child)}</b>`
        : `<b>${esc(name)}</b> · 关联附属子物品 <b>${esc(child)}</b>`;
    }
    case 'unlink': {
      const child = ev.child_name || ('#' + (ev.child_id || ''));
      return `<b>${esc(name)}</b> · 解除与 <b>${esc(child)}</b> 的关联`;
    }
    default: return `<b>${esc(name)}</b> · ${esc(t)}`;
  }
}
function ledgerRow(ev, locMap) {
  const parts = [];
  if (ev.operator) parts.push('操作人 ' + esc(ev.operator));
  if (ev.note) parts.push(esc(ev.note));
  return `<div class="tl-row"><div class="tl-time">${dstr(ev.ts)}</div><div>${ledgerBadge(ev.type)}</div><div class="tl-desc">${ledgerDesc(ev, locMap)}${parts.length ? `<div class="tl-note">${parts.join(' · ')}</div>` : ''}</div></div>`;
}

async function renderLedger(root) {
  const p = state.params;
  const page = Math.max(1, Number(p.page || 1));
  const typ = p.type || '';
  const pageSize = 30;
  root.innerHTML = `<div class="card sk" style="height:56px;margin-bottom:18px"></div><div class="card sk" style="height:460px"></div>`;
  let data, locs;
  try {
    const qs = new URLSearchParams({ page, page_size: pageSize });
    if (typ) qs.set('type', typ);
    [data, locs] = await Promise.all([api('/api/ledger?' + qs), api('/api/locations')]);
  } catch (e) { root.innerHTML = errorState(e.message); return; }
  const locMap = {};
  (locs.locations || []).forEach(l => { locMap[l.id] = l.name; });
  const events = data.events || [];
  const types = [['', '全部事件'], ['create', '新建'], ['update', '更新'], ['status', '状态流转'], ['link', '关联 / 组装'], ['unlink', '解除 / 拆解'], ['in', '入库'], ['out', '出库'], ['adjust', '盘点'], ['transfer', '移仓'], ['delete', '删除'], ['loc_create', '位置新增'], ['loc_update', '位置改名'], ['loc_delete', '位置删除']];
  const typeOpts = types.map(([v, l]) => `<option value="${v}" ${typ === v ? 'selected' : ''}>${l}</option>`).join('');
  const body = events.length
    ? `<div class="tl">${events.map(ev => ledgerRow(ev, locMap)).join('')}</div>${pagerHtml(page, pageSize, data.total || 0)}`
    : emptyState('暂无流水记录', '创建资产、状态流转、出入库等操作都会记录在这里');

  root.innerHTML = `
  <div class="filterbar reveal">
    <select class="mini-select" data-act="ledger-type">${typeOpts}</select>
    <div class="filter-meta">共 ${data.total || 0} 条记录 · 最新在前</div>
  </div>
  <div class="card reveal" style="animation-delay:.05s">${body}</div>`;
}

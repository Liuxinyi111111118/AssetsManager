'use strict';
/* ═══════════════ Locations ═══════════════ */
async function renderLocations(root) {
  root.innerHTML = `<div class="card sk" style="height:190px;margin-bottom:18px"></div><div class="loc-grid">${skCard(150)}${skCard(150)}${skCard(150)}</div>`;
  let locs, stats;
  try {
    [locs, stats] = await Promise.all([api('/api/locations'), api('/api/stats')]);
  } catch (e) { root.innerHTML = errorState(e.message); return; }
  const locStats = new Map((stats.locations || []).map(l => [l.id, l]));
  const list = locs.locations || [];
  const maxQty = Math.max(1, ...list.map(l => (locStats.get(l.id) || {}).total_qty || 0));
  const cards = list.map((l, i) => {
    const s = locStats.get(l.id) || {};
    const qty = s.total_qty || 0, ac = s.asset_count || 0, sq = s.sku_qty || 0;
    return `<div class="loc-card reveal" style="animation-delay:${(i * 0.04 + 0.05).toFixed(2)}s">
      <div class="loc-top">
        <div class="loc-no">LOC · ${p2(i + 1)}</div>
        <div class="loc-acts">
          <button class="btn-text" data-act="loc-rename" data-id="${l.id}" data-name="${esc(l.name)}" title="重命名该位置">重命名</button>
          <button class="btn-text btn-danger" data-act="loc-delete" data-id="${l.id}" data-name="${esc(l.name)}" data-used="${qty}" title="${qty > 0 ? '该位置下仍有资产或库存，请先转移' : '删除该位置'}">删除</button>
        </div>
      </div>
      <div class="loc-name">${esc(l.name)}</div>
      <div class="loc-qty">${num(qty)}<small>件在此处</small></div>
      <div class="loc-sub">资产 ${num(ac)} 件 · 商品库存 ${num(sq)} 件</div>
      <div class="bar-track"><div class="bar-fill red" style="width:${Math.max(3, qty / maxQty * 100).toFixed(1)}%"></div></div>
    </div>`;
  }).join('');

  root.innerHTML = `
  <div class="card reveal" style="margin-bottom:18px">
    <div class="card-head"><div><div class="card-kicker">New Location · 新增</div><div class="card-title">创建存放地点</div></div><div class="card-meta">资产在编辑时选择存放位置 · 商品通过出入库 / 移仓分配 · 统计实时更新</div></div>
    <form data-form="location" autocomplete="off" style="display:flex;gap:10px;flex-wrap:wrap;align-items:center">
      <input name="name" maxlength="100" placeholder="例如：一号仓 / 书房 / 门店货架 A" style="flex:1;min-width:220px;border:1px solid var(--line);background:rgba(255,255,255,.72);border-radius:10px;padding:10px 14px;font:inherit;font-size:13.5px">
      <button type="submit" class="btn btn-ink">＋ 添加位置</button>
      <div class="form-err" style="flex-basis:100%;margin-top:0"></div>
    </form>
  </div>
  <div class="loc-grid">${cards || `<div class="card span2">${emptyState('暂无地点', '添加仓库或存放位置，方便追踪资产与库存分布')}</div>`}</div>`;
}
function openLocRenameModal(id, name) {
  openModal(`
  <div class="modal-head">
    <div>
      <div class="card-kicker">RENAME · 重命名位置</div>
      <div class="modal-title">修改存放地点名称</div>
      <div class="modal-sub">改名后，原有资产、库存与流水中的位置显示都会同步更新</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <form data-form="loc-rename" data-id="${id}" novalidate autocomplete="off">
    <div class="form-grid">
      <div class="field span2"><label>位置名称</label><input name="name" maxlength="100" value="${esc(name)}" placeholder="例如：一号仓 / 书房 / 门店货架 A" autocomplete="off"></div>
    </div>
    <div class="form-err"></div>
    <div class="modal-foot">
      <button type="button" class="btn btn-ghost" data-act="close-modal">取消</button>
      <button type="submit" class="btn btn-ink">保存</button>
    </div>
  </form>`);
  const inp = $('#modal-root input[name=name]');
  if (inp) { inp.focus(); inp.select(); }
}

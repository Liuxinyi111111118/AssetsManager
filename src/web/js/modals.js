'use strict';
/* ═══════════════ Modals: item / stock ═══════════════ */
function grpDatalistHtml() {
  const gs = ((state.stats || {}).group_dist || []).map(g => g.group).filter(g => g && g !== '未分组');
  const cs = ((state.stats || {}).category_dist || []).map(c => c.category).filter(c => c && c !== '未分类');
  return `<datalist id="grp-options">${gs.map(g => `<option value="${esc(g)}"></option>`).join('')}</datalist><datalist id="cat-options">${cs.map(c => `<option value="${esc(c)}"></option>`).join('')}</datalist>`;
}
function itemModalHtml(kind, item, locs, parent) {
  const isSku = kind === 'sku';
  const v = item || {};
  const defLoc = v.location_id != null ? Number(v.location_id) : (parent ? Number(parent.location_id || 0) : 0);
  const locOpts = locs.map(l => `<option value="${l.id}" ${defLoc === l.id ? 'selected' : ''}>${esc(l.name)}</option>`).join('')
    + ((v.id && !v.location_id) ? '<option value="0" selected>未指定</option>' : '');
  return `
  <div class="modal-head">
    <div>
      <div class="card-kicker">${item ? 'EDIT' : (parent ? 'SUB-ITEM' : 'CREATE')} · ${isSku ? 'SKU' : 'ASSET'}</div>
      <div class="modal-title">${isSku ? (item ? '编辑商品 SKU' : '新增商品 SKU') : (item ? '编辑资产' : (parent ? '新增附属子物品' : '新增资产'))}</div>
      <div class="modal-sub">${parent ? `将作为「${esc(parent.name)}」的附属子物品创建 · 仍独立计入台账与统计` : (isSku ? '零售库存商品 · 支持入库、出库、盘点与移仓' : '个人 / 企业实物资产 · 支持状态流转与价值统计')}</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <form data-form="item" data-kind="${kind}" novalidate autocomplete="off">
    <input type="hidden" name="id" value="${v.id || ''}">
    ${parent ? `<input type="hidden" name="parent_id" value="${parent.id}"><input type="hidden" name="rel" value="sub">` : ''}
    <div class="form-grid">
      <div class="field span2"><label>名称</label><input name="name" maxlength="200" value="${esc(v.name || '')}" placeholder="${isSku ? '例如：可乐 330ml × 24 罐' : '例如：MacBook Pro 14'}" autocomplete="off"></div>
      ${isSku ? `<div class="field"><label>SKU 编码</label><input name="sku_code" value="${esc(v.sku_code || '')}" placeholder="例如：SKU-0001" autocomplete="off"></div>` : ''}
      <div class="field"><label>分组（可跨分类归组）</label><input name="group" list="grp-options" value="${esc(v.group || '')}" placeholder="${isSku ? '门店 / 线上 / 团购' : '工作设备 / 家庭 / 收藏'}" autocomplete="off"></div>
      <div class="field"><label>分类</label><input name="category" list="cat-options" value="${esc(v.category || '')}" placeholder="${isSku ? '饮品 / 日化 / 零食' : '电脑 / 手机 / 配件'}" autocomplete="off"></div>${grpDatalistHtml()}
      ${isSku ? `<div class="field"><label>单位</label><input name="unit" value="${esc(v.unit || '件')}" placeholder="件 / 箱 / 瓶" autocomplete="off"></div>` : ''}
      <div class="field"><label>${isSku ? '成本价' : '价值（元）'}</label><input name="cost" type="number" min="0" step="0.01" value="${v.cost != null ? v.cost : ''}" placeholder="0"></div>
      ${isSku
        ? `<div class="field"><label>售价</label><input name="price" type="number" min="0" step="0.01" value="${v.price != null ? v.price : ''}" placeholder="0"></div>
           <div class="field"><label>低库存阈值</label><input name="low_stock" type="number" min="0" step="1" value="${v.low_stock != null ? v.low_stock : 0}"><small>总库存 ≤ 阈值时触发预警</small></div>`
        : `<div class="field"><label>购入日期</label><input name="acquired_at" type="date" value="${esc(v.acquired_at || '')}"></div>
           <div class="field"><label>存放位置</label><select name="location_id">${locOpts}</select></div>`}
      <div class="field span2"><label>备注</label><textarea name="note" placeholder="购买渠道、使用场景、保养周期…">${esc(v.note || '')}</textarea></div>
    </div>
    <div class="form-err"></div>
    <div class="modal-foot">
      <button type="button" class="btn btn-ghost" data-act="close-modal">取消</button>
      <button type="submit" class="btn btn-ink">${item ? '保存修改' : '创建'}</button>
    </div>
  </form>`;
}
async function openItemModal(kind, item, opts) {
  let locs = [];
  if (kind === 'asset') {
    try { locs = (await api('/api/locations')).locations || []; } catch (e) { /* ignore */ }
  }
  const parent = (opts && opts.parent) || null;
  openModal(itemModalHtml(kind, item, locs, parent));
  const inp = $('#modal-root input[name=name]');
  if (inp) inp.focus();
}

/* ═══════════════ Relations: picker & assembly modals ═══════════════ */
function updatePickMeta() {
  const boxes = $$('#pick-list input[name=child]:checked');
  const map = state._pickMap || {};
  const sum = boxes.reduce((a, b) => a + (Number(map[b.value] && map[b.value].cost) || 0), 0);
  const c = $('#pick-count'), t = $('#pick-total');
  if (c) c.textContent = boxes.length;
  if (t) t.textContent = money(sum);
}
async function openPickerModal(parent, rel) {
  const isPart = rel === 'part';
  const res = await api('/api/items?kind=asset&page_size=200');
  const cands = (res.items || []).filter(x => x.parent_id === 0 && x.id !== parent.id && x.rel !== 'part');
  state._pickMap = {};
  cands.forEach(c => { state._pickMap[c.id] = c; });
  const rows = cands.length ? cands.map(c => `<label class="pick-row" data-search="${esc((c.name + ' ' + c.category + ' ' + (c.tags || []).join(' ')).toLowerCase())}">
      <input type="checkbox" name="child" value="${c.id}" data-act="pick-toggle">
      <span style="min-width:0"><span class="pname">${esc(c.name)}</span><span class="psub"> #${c.id}${c.category ? ' · ' + esc(c.category) : ''}</span></span>
      <span class="pval">${money(c.cost)}</span>
    </label>`).join('') : '<div class="child-empty" style="border:0">没有可关联的独立资产，请先创建资产</div>';
  openModal(`
  <div class="modal-head">
    <div>
      <div class="card-kicker">${isPart ? 'ASSEMBLE · 选择零件' : 'SUB-ITEMS · 关联子物品'}</div>
      <div class="modal-title">${isPart ? '选择组成零件' : '关联附属子物品'}</div>
      <div class="modal-sub">${isPart
        ? `选中的资产将作为零件并入「${esc(parent.name)}」，从台账与统计中吸收，可随时拆解`
        : `选中的资产将作为附属子物品挂到「${esc(parent.name)}」下，仍独立计入台账与统计`}</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <input class="pick-search" id="pick-search" data-act="pick-search" placeholder="筛选名称 / 分组…" autocomplete="off">
  <div class="pick-list" id="pick-list">${rows}</div>
  <div class="pick-meta"><span>已选 <b id="pick-count">0</b> 项 · 合计 <b id="pick-total">¥0</b></span><span>仅可关联无归属的独立资产</span></div>
  <div class="form-err"></div>
  <div class="modal-foot">
    <button type="button" class="btn btn-ghost" data-act="close-modal">取消</button>
    <button type="button" class="btn btn-ink" data-act="pick-confirm" data-id="${parent.id}" data-rel="${rel}">${isPart ? '确认组装' : '确认关联'}</button>
  </div>`);
  const inp = $('#pick-search');
  if (inp) inp.focus();
}

function updateAsmMeta() {
  const boxes = $$('#asm-part-list input[name=part]:checked');
  const map = state._pickMap || {};
  const sum = boxes.reduce((a, b) => a + (Number(map[b.value] && map[b.value].cost) || 0), 0);
  const c = $('#asm-count'), t = $('#asm-parts-total');
  if (c) c.textContent = boxes.length;
  if (t) t.textContent = money(sum);
  const costInput = $('#modal-root input[name=cost]');
  if (costInput && state.asmAuto) costInput.value = sum ? String(Math.round(sum * 100) / 100) : '';
}
async function openAssembleModal() {
  let res, ls;
  try {
    [res, ls] = await Promise.all([api('/api/items?kind=asset&page_size=200'), api('/api/locations')]);
  } catch (e) { toast(e.message, true); return; }
  const locs = ls.locations || [];
  const cands = (res.items || []).filter(x => x.parent_id === 0 && x.rel !== 'part');
  state._pickMap = {};
  cands.forEach(c => { state._pickMap[c.id] = c; });
  state.asmAuto = true;
  const locOpts = locs.map(l => `<option value="${l.id}">${esc(l.name)}</option>`).join('');
  const partRows = cands.length ? cands.map(c => `<label class="pick-row" data-search="${esc((c.name + ' ' + c.category + ' ' + (c.tags || []).join(' ')).toLowerCase())}">
      <input type="checkbox" name="part" value="${c.id}" data-act="asm-part">
      <span style="min-width:0"><span class="pname">${esc(c.name)}</span><span class="psub"> #${c.id}${c.category ? ' · ' + esc(c.category) : ''}</span></span>
      <span class="pval">${money(c.cost)}</span>
    </label>`).join('') : '<div class="child-empty" style="border:0">暂无可选零件，请先创建零件资产</div>';
  openModal(`
  <div class="modal-head">
    <div>
      <div class="card-kicker">ASSEMBLY · 组装组合物品</div>
      <div class="modal-title">用零件组装组合物品</div>
      <div class="modal-sub">使用零件 A、B 组装出物品 C · 零件并入后从台账与统计中吸收，可随时拆解</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <form data-form="assemble" novalidate autocomplete="off">
    <div class="field" style="margin-bottom:12px">
      <label>选择组成零件（可多选）</label>
      <input class="pick-search" data-act="asm-search" placeholder="筛选零件名称 / 分组…" autocomplete="off" style="margin-bottom:8px">
      <div class="pick-list" id="asm-part-list">${partRows}</div>
      <div class="pick-meta"><span>已选 <b id="asm-count">0</b> 件零件 · 合计 <b id="asm-parts-total">¥0</b></span><span>仅可选用无归属的独立资产</span></div>
    </div>
    <div class="form-grid">
      <div class="field span2"><label>组合物品名称</label><input name="name" maxlength="200" placeholder="例如：自组台式主机" autocomplete="off"></div>
      <div class="field"><label>分组（可跨分类归组）</label><input name="group" list="grp-options" placeholder="工作设备 / 家庭" autocomplete="off"></div>
      <div class="field"><label>分类</label><input name="category" list="cat-options" placeholder="电脑 / 手机 / 配件" autocomplete="off"></div>${grpDatalistHtml()}
      <div class="field"><label>价值（元）· 默认按零件合计</label><input name="cost" data-act="asm-cost" type="number" min="0" step="0.01" value="" placeholder="0"></div>
      <div class="field"><label>存放位置</label><select name="location_id">${locOpts}</select></div>
      <div class="field span2"><label>备注</label><textarea name="note" placeholder="组装时间、用途…"></textarea></div>
    </div>
    <div class="form-err"></div>
    <div class="modal-foot">
      <button type="button" class="btn btn-ghost" data-act="close-modal">取消</button>
      <button type="submit" class="btn btn-ink">组装并创建</button>
    </div>
  </form>`);
  const inp = $('#modal-root input[name=name]');
  if (inp) inp.focus();
}

function openStockModal(item, locations) {
  state.stockOp = 'in';
  const stocks = item.stocks || [];
  const qtyAt = id => (stocks.find(s => s.location_id === id) || {}).qty || 0;
  const best = locations.reduce((a, l) => (qtyAt(l.id) > (a ? qtyAt(a.id) : -1) ? l : a), null);
  const defLoc = best && qtyAt(best.id) > 0 ? best.id : (locations[0] ? locations[0].id : 1);
  const defTo = (locations.find(l => l.id !== defLoc) || locations[0] || {}).id;
  const locOpts = locations.map(l => `<option value="${l.id}" ${l.id === defLoc ? 'selected' : ''}>${esc(l.name)}（现有 ${qtyAt(l.id)}）</option>`).join('');
  const toOpts = locations.map(l => `<option value="${l.id}" ${l.id === defTo ? 'selected' : ''}>${esc(l.name)}</option>`).join('');
  const dist = stocks.length ? stocks.map(s => `${esc(s.location)} ${s.qty}`).join(' · ') : '暂无库存';
  openModal(`
  <div class="modal-head">
    <div>
      <div class="card-kicker">STOCK OPERATION · SKU #${item.id}</div>
      <div class="modal-title">${esc(item.name)}</div>
      <div class="modal-sub">当前总库存 ${num(item.total_stock || 0)} ${esc(item.unit || '件')} · ${dist}</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <form data-form="stock" data-op="in" novalidate autocomplete="off">
    <input type="hidden" name="item_id" value="${item.id}">
    <div class="op-tabs">
      <button type="button" class="op-tab on" data-act="stock-op" data-op="in">入库</button>
      <button type="button" class="op-tab" data-act="stock-op" data-op="out">出库</button>
      <button type="button" class="op-tab" data-act="stock-op" data-op="adjust">盘点</button>
      <button type="button" class="op-tab" data-act="stock-op" data-op="transfer">移仓</button>
    </div>
    <div class="form-grid">
      <div class="field"><label>操作位置</label><select name="loc">${locOpts}</select></div>
      <div class="field"><label id="stock-qty-label">入库数量</label><input name="qty" type="number" min="0" step="1" value="" placeholder="0"></div>
      <div class="field" id="to-loc-field" style="display:none"><label>目标位置</label><select name="to_loc">${toOpts}</select></div>
      <div class="field span2"><label>备注 / 单据号</label><input name="note" placeholder="例如：采购入库 PO-2026-001" autocomplete="off"></div>
    </div>
    <div class="form-err"></div>
    <div class="modal-foot">
      <button type="button" class="btn btn-ghost" data-act="close-modal">取消</button>
      <button type="submit" class="btn btn-ink">确认操作</button>
    </div>
  </form>`);
  const inp = $('#modal-root input[name=qty]');
  if (inp) inp.focus();
}
function setStockOp(op) {
  state.stockOp = op;
  $$('#modal-root .op-tab').forEach(b => b.classList.toggle('on', b.dataset.op === op));
  const form = $('#modal-root form[data-form="stock"]');
  if (!form) return;
  form.dataset.op = op;
  const labels = { in: '入库数量', out: '出库数量', adjust: '盘点后实际数量', transfer: '移仓数量' };
  const lbl = $('#stock-qty-label');
  if (lbl) lbl.textContent = labels[op] || '数量';
  const toField = $('#to-loc-field');
  if (toField) toField.style.display = op === 'transfer' ? '' : 'none';
}

'use strict';
/* ═══════════════ Form submits ═══════════════ */
const numVal = v => {
  const s = String(v == null ? '' : v).trim();
  if (s === '') return 0;
  const n = Number(s);
  return Number.isFinite(n) ? n : NaN;
};
async function submitItem(form) {
  const errBox = form.querySelector('.form-err');
  errBox.classList.remove('show');
  const kind = form.dataset.kind;
  const fd = new FormData(form);
  const id = String(fd.get('id') || '');
  const name = String(fd.get('name') || '').trim();
  if (!name) return showErr(errBox, '请填写名称');
  const cost = numVal(fd.get('cost'));
  if (Number.isNaN(cost) || cost < 0) return showErr(errBox, '价值 / 成本必须是非负数');
  const note = String(fd.get('note') || '');
  const category = String(fd.get('category') || '').trim();
  const group = String(fd.get('group') || '').trim();
  let body;
  if (kind === 'sku') {
    const price = numVal(fd.get('price'));
    const low = numVal(fd.get('low_stock'));
    if (Number.isNaN(price) || price < 0) return showErr(errBox, '售价必须是非负数');
    if (!Number.isInteger(low) || low < 0) return showErr(errBox, '低库存阈值必须是非负整数');
    body = { name, sku_code: String(fd.get('sku_code') || '').trim(), group, category, tags: [], unit: String(fd.get('unit') || '').trim() || '件', cost, price, low_stock: low, note, operator: state.operator };
    if (!id) body.kind = 'sku';
  } else {
    body = { name, group, category, tags: [], cost, acquired_at: String(fd.get('acquired_at') || ''), location_id: Number(fd.get('location_id') || 0), note, operator: state.operator };
    if (!id) {
      body.kind = 'asset';
      const pid = Number(fd.get('parent_id') || 0);
      if (pid > 0) { body.parent_id = pid; body.rel = String(fd.get('rel') || 'sub'); }
    }
  }
  const wasSub = !id && kind === 'asset' && Number(fd.get('parent_id') || 0) > 0;
  try {
    if (id) await api('/api/items/' + id, { method: 'PUT', body });
    else await api('/api/items', { method: 'POST', body });
    closeModal();
    toast(id ? '已保存修改' : (wasSub ? '附属子物品已添加' : (kind === 'sku' ? '商品已创建' : '资产已加入台账')));
    refresh();
    if (state.detailId) openDetail(state.detailId);
  } catch (e) { showErr(errBox, e.message); }
}
async function submitStock(form) {
  const errBox = form.querySelector('.form-err');
  errBox.classList.remove('show');
  const op = form.dataset.op || 'in';
  const fd = new FormData(form);
  const qtyRaw = String(fd.get('qty') == null ? '' : fd.get('qty')).trim();
  const qty = Number(qtyRaw);
  if (qtyRaw === '' || !Number.isFinite(qty) || !Number.isInteger(qty)) return showErr(errBox, '请输入整数数量');
  if (op === 'adjust' ? qty < 0 : qty <= 0) return showErr(errBox, op === 'adjust' ? '盘点数量不能为负' : '数量必须大于 0');
  const body = { item_id: Number(fd.get('item_id')), loc: Number(fd.get('loc')), qty, operator: state.operator, note: String(fd.get('note') || '') };
  if (op === 'transfer') {
    body.to_loc = Number(fd.get('to_loc'));
    if (body.to_loc === body.loc) return showErr(errBox, '目标位置不能与操作位置相同');
  }
  try {
    await api('/api/stock/' + op, { method: 'POST', body });
    closeModal();
    toast(op === 'in' ? '入库完成' : op === 'out' ? '出库完成' : op === 'adjust' ? '盘点完成' : '移仓完成');
    refresh();
    if (state.detailId) openDetail(state.detailId);
  } catch (e) { showErr(errBox, e.message); }
}

async function submitAssemble(form) {
  const errBox = form.querySelector('.form-err');
  errBox.classList.remove('show');
  const fd = new FormData(form);
  const name = String(fd.get('name') || '').trim();
  if (!name) return showErr(errBox, '请填写组合物品名称');
  const partIds = $$('#asm-part-list input[name=part]:checked').map(b => Number(b.value));
  if (!partIds.length) return showErr(errBox, '请至少选择一个零件');
  const cost = numVal(fd.get('cost'));
  if (Number.isNaN(cost) || cost < 0) return showErr(errBox, '价值必须是非负数');
  try {
    const res = await api('/api/items', { method: 'POST', body: {
      kind: 'asset', name, group: String(fd.get('group') || '').trim(), category: String(fd.get('category') || '').trim(), tags: [], cost,
      acquired_at: '', location_id: Number(fd.get('location_id') || 0), note: String(fd.get('note') || ''),
      operator: state.operator,
    } });
    const newId = res.id;
    let linked = 0;
    for (const cid of partIds) {
      try {
        await api(`/api/items/${newId}/links`, { method: 'POST', body: { child_id: cid, rel: 'part', operator: state.operator } });
        linked++;
      } catch (e) { /* 继续尝试其余零件 */ }
    }
    closeModal();
    toast(`已组装「${name}」，并入 ${linked} 个零件`);
    refresh();
    openDetail(newId);
  } catch (e) { showErr(errBox, e.message); }
}

'use strict';
/* ═══════════════ Quick sub-item & context menu ═══════════════ */
function hideCtxMenu() { const m = $('#ctx-menu'); if (m) m.classList.remove('open'); }
function placeMenu(m, x, y) {
  const r = m.getBoundingClientRect();
  m.style.left = Math.max(8, Math.min(x, window.innerWidth - r.width - 10)) + 'px';
  m.style.top = Math.max(8, Math.min(y, window.innerHeight - r.height - 10)) + 'px';
}
function openCtxMenu(id, x, y) {
  const m = $('#ctx-menu');
  if (!m) return;
  const n = (state._nodeMap || {})[id] || {};
  const statusChips = STATUS.map(s => `<button class="chip ${s === n.status ? 'on' : ''}" data-act="status-set" data-id="${id}" data-status="${esc(s)}">${s}</button>`).join('');
  const relItems = n.parent_id ? `
    <div class="ctx-sep"></div>
    <button class="quick-item" data-act="switch-rel" data-id="${n.parent_id}" data-child="${id}" data-rel="${n.rel === 'part' ? 'sub' : 'part'}">${n.rel === 'part' ? '改为附属子物品' : '改为组成零件'} <i>REL</i></button>
    <button class="quick-item danger" data-act="unlink-item" data-id="${n.parent_id}" data-child="${id}" data-part="${n.rel === 'part' ? '1' : '0'}">${n.rel === 'part' ? '拆解组合' : '解除附属关系'} <i>OUT</i></button>` : '';
  m.innerHTML = `
    <button class="quick-item" data-act="quick-sub" data-id="${id}">添加附属子物品 <i>＋</i></button>
    <button class="quick-item" data-act="link-open" data-id="${id}" data-rel="sub">关联已有子物品 <i>LINK</i></button>
    <button class="quick-item" data-act="link-open" data-id="${id}" data-rel="part">选择零件组装 <i>PART</i></button>
    <div class="ctx-sep"></div>
    <div class="ctx-title">状态流转 · STATUS</div>
    <div class="ctx-status">${statusChips}</div>
    ${relItems}
    <div class="ctx-sep"></div>
    <button class="quick-item" data-act="open-detail" data-id="${id}">查看详情 <i>OPEN</i></button>
    <button class="quick-item" data-act="edit-item" data-id="${id}">编辑 <i>EDIT</i></button>
    <button class="quick-item danger" data-act="delete-item" data-id="${id}">删除 <i>DEL</i></button>`;
  m.classList.add('open');
  placeMenu(m, x, y);
}
function openStatusMenu(id, rect) {
  const m = $('#ctx-menu');
  if (!m) return;
  const n = (state._nodeMap || {})[id] || {};
  m.innerHTML = `<div class="ctx-title">状态流转 · STATUS</div>` + STATUS.map(s =>
    `<button class="quick-item" data-act="status-set" data-id="${id}" data-status="${esc(s)}" style="padding:6px 10px">${pill(s)}${s === n.status ? '<i style="margin-left:auto;color:var(--muted)">当前</i>' : ''}</button>`
  ).join('');
  m.classList.add('open');
  placeMenu(m, rect.left, rect.bottom + 6);
}

/* ── 长按拖动：修改归属关系（拖到另一行 = 成为其附属子物品；拖到底部 = 解除归属） ── */
const dragSt = { phase: 'idle', id: null, node: null, sx: 0, sy: 0, x: 0, y: 0, timer: null, ghost: null, target: null, topRow: null, invalid: new Set(), justDragged: false };

function dragStart() {
  if (dragSt.phase !== 'pending' || !dragSt.node) return;
  dragSt.phase = 'dragging';
  const node = dragSt.node;
  hideCtxMenu();
  document.body.classList.add('is-dragging');
  const src = document.querySelector(`.tree-tbl tbody tr[data-item-id="${node.id}"]`);
  if (src) src.classList.add('drag-source');
  dragSt.invalid = new Set([node.id]);
  const collect = ns => ns.forEach(c => { dragSt.invalid.add(c.id); collect(c.children || []); });
  collect(node.children || []);
  const g = document.createElement('div');
  g.className = 'drag-ghost';
  const relTxt = node.rel === 'part' ? '组成零件' : (node.rel === 'sub' ? '附属子物品' : '资产');
  g.innerHTML = `<b>${esc(node.name)}</b><span class="ghost-rel">${relTxt}</span><span class="ghost-hint">长按拖动 · 拖到目标行或底部区域</span>`;
  document.body.appendChild(g);
  dragSt.ghost = g;
  dragMoveGhost();
  if (node.parent_id) {
    const tb = document.querySelector('.tree-tbl tbody');
    if (tb) {
      const tr = document.createElement('tr');
      tr.className = 'drop-top-row';
      tr.innerHTML = `<td colspan="8"><div class="drop-top-inner">↓ 拖到此处：解除归属，移出「${esc(node.parent_name || ('#' + node.parent_id))}」成为独立资产</div></td>`;
      tb.appendChild(tr);
      dragSt.topRow = tr;
    }
  }
  if (navigator.vibrate) { try { navigator.vibrate(12); } catch (e) { /* ignore */ } }
}
function dragMoveGhost() {
  if (!dragSt.ghost) return;
  const w = dragSt.ghost.offsetWidth || 240;
  let lx = dragSt.x + 14, ly = dragSt.y + 14;
  if (lx + w > window.innerWidth - 8) lx = window.innerWidth - w - 8;
  if (ly + 46 > window.innerHeight - 8) ly = dragSt.y - 44;
  dragSt.ghost.style.left = Math.max(6, lx) + 'px';
  dragSt.ghost.style.top = Math.max(6, ly) + 'px';
}
function clearDropMarks() {
  $$('.tree-tbl tbody tr.drop-ok,.tree-tbl tbody tr.drop-no').forEach(tr => tr.classList.remove('drop-ok', 'drop-no'));
  if (dragSt.topRow) dragSt.topRow.classList.remove('drop-top-ok');
}
function dragHitTest() {
  clearDropMarks();
  dragSt.target = null;
  if (dragSt.phase !== 'dragging') return;
  const hintEl = dragSt.ghost ? dragSt.ghost.querySelector('.ghost-hint') : null;
  const setHint = txt => { if (hintEl) hintEl.textContent = txt; };
  const el = document.elementFromPoint(dragSt.x, dragSt.y);
  if (!el) { setHint('拖到目标行或底部区域'); return; }
  if (dragSt.topRow && el.closest('.drop-top-row')) {
    dragSt.topRow.classList.add('drop-top-ok');
    dragSt.target = { type: 'top' };
    setHint('松开 → 解除归属，移出父物品');
    return;
  }
  const tr = el.closest('.tree-tbl tbody tr[data-item-id]');
  if (!tr) { setHint('拖到目标行或底部区域'); return; }
  const tid = Number(tr.dataset.itemId);
  if (tid === dragSt.id) { setHint('拖到目标行或底部区域'); return; }
  if (dragSt.invalid.has(tid)) {
    tr.classList.add('drop-no');
    dragSt.target = { type: 'invalid' };
    setHint('不能拖入自己的子级');
    return;
  }
  tr.classList.add('drop-ok');
  dragSt.target = { type: 'row', id: tid };
  const tn = (state._nodeMap || {})[tid];
  const tname = tn ? tn.name : ('#' + tid);
  setHint(dragSt.node && dragSt.node.rel === 'part' ? `松开 → 并入「${tname}」作为组成零件` : `松开 → 设为「${tname}」的附属子物品`);
}
function dragEnd(commit) {
  if (dragSt.timer) { clearTimeout(dragSt.timer); dragSt.timer = null; }
  if (dragSt.phase !== 'dragging') { dragSt.phase = 'idle'; dragSt.node = null; return; }
  const node = dragSt.node;
  const tgt = commit ? dragSt.target : null;
  clearDropMarks();
  if (dragSt.ghost) { dragSt.ghost.remove(); dragSt.ghost = null; }
  if (dragSt.topRow) { dragSt.topRow.remove(); dragSt.topRow = null; }
  document.body.classList.remove('is-dragging');
  const src = document.querySelector('.tree-tbl tbody tr.drag-source');
  if (src) src.classList.remove('drag-source');
  dragSt.phase = 'idle'; dragSt.node = null; dragSt.target = null;
  dragSt.justDragged = true;
  setTimeout(() => { dragSt.justDragged = false; }, 180);
  if (!tgt || tgt.type === 'invalid') return;
  if (tgt.type === 'row') dropReparent(node, tgt.id);
  else if (tgt.type === 'top') dropToTop(node);
}
async function dropReparent(node, targetId) {
  const target = (state._nodeMap || {})[targetId];
  const targetName = target ? target.name : ('#' + targetId);
  if (node.parent_id === targetId) { toast('已经在该物品下'); return; }
  const rel = node.rel === 'part' ? 'part' : 'sub';
  try {
    if (node.parent_id) {
      await api(`/api/items/${node.parent_id}/links/${node.id}?operator=${encodeURIComponent(state.operator)}`, { method: 'DELETE' });
    }
    await api(`/api/items/${targetId}/links`, { method: 'POST', body: { child_id: node.id, rel, operator: state.operator } });
    treeCollapsedSet().delete(targetId);
    saveTreeCollapsed();
    toast(rel === 'part' ? `已并入「${targetName}」作为组成零件` : `已设为「${targetName}」的附属子物品`);
    refreshAssetsSilent();
    if (state.detailId) openDetail(state.detailId);
  } catch (e) {
    refreshAssetsSilent();
    if (state.detailId) openDetail(state.detailId);
    toast((e && e.message) || '移动失败', true);
  }
}
async function dropToTop(node) {
  if (!node.parent_id) return;
  const wasPart = node.rel === 'part';
  try {
    await api(`/api/items/${node.parent_id}/links/${node.id}?operator=${encodeURIComponent(state.operator)}`, { method: 'DELETE' });
    toast(wasPart ? '已拆解，恢复为独立资产' : '已解除归属，恢复为独立资产');
    refreshAssetsSilent();
    if (state.detailId) openDetail(state.detailId);
  } catch (e) {
    toast((e && e.message) || '操作失败', true);
  }
}
document.addEventListener('pointerdown', e => {
  if (e.button !== undefined && e.button !== 0) return;
  if (dragSt.phase === 'dragging') return;
  if (e.target.closest('button, a, input, select, textarea, label, .tree-toggle')) return;
  const row = e.target.closest('.tree-tbl tbody tr[data-item-id]');
  if (!row) return;
  const node = (state._nodeMap || {})[row.dataset.itemId];
  if (!node) return;
  dragSt.phase = 'pending';
  dragSt.id = node.id; dragSt.node = node;
  dragSt.sx = dragSt.x = e.clientX; dragSt.sy = dragSt.y = e.clientY;
  if (dragSt.timer) clearTimeout(dragSt.timer);
  dragSt.timer = setTimeout(dragStart, 300);
});
document.addEventListener('pointermove', e => {
  if (dragSt.phase === 'pending') {
    if (Math.abs(e.clientX - dragSt.sx) > 8 || Math.abs(e.clientY - dragSt.sy) > 8) {
      if (dragSt.timer) { clearTimeout(dragSt.timer); dragSt.timer = null; }
      dragSt.phase = 'idle'; dragSt.node = null;
    }
    return;
  }
  if (dragSt.phase !== 'dragging') return;
  dragSt.x = e.clientX; dragSt.y = e.clientY;
  dragMoveGhost();
  dragHitTest();
});
document.addEventListener('pointerup', e => {
  if (dragSt.phase === 'dragging') { dragSt.x = e.clientX; dragSt.y = e.clientY; dragHitTest(); }
  dragEnd(true);
});
document.addEventListener('pointercancel', () => { dragEnd(false); });
document.addEventListener('touchmove', e => { if (dragSt.phase === 'dragging') e.preventDefault(); }, { passive: false });
async function openQuickSub(parentId) {
  let parent;
  try { parent = await api('/api/items/' + parentId); } catch (e) { toast(e.message, true); return; }
  state._qaddParent = parent;
  state._qaddCount = 0;
  state._qaddNames = [];
  openModal(`
  <div class="modal-head">
    <div>
      <div class="card-kicker">QUICK ADD · 附属子物品</div>
      <div class="modal-title">快速添加子物品</div>
      <div class="modal-sub">归属父物品 <b style="font-family:var(--serif);color:var(--ink)">「${esc(parent.name)}」</b> · Enter 即可保存，可连续添加多个</div>
    </div>
    <button class="x-btn" data-act="close-modal">×</button>
  </div>
  <form data-form="qsub" data-parent="${parent.id}" novalidate autocomplete="off">
    <div class="form-grid">
      <div class="field span2"><label>名称</label><input name="name" maxlength="200" placeholder="例如：内存条 16GB DDR5" autocomplete="off"></div>
      <div class="field"><label>分组（可跨分类归组）</label><input name="group" list="grp-options" placeholder="工作设备 / 家庭" autocomplete="off"></div>
      <div class="field"><label>分类</label><input name="category" list="cat-options" placeholder="电脑配件 / 外设" autocomplete="off"></div>${grpDatalistHtml()}
      <div class="field"><label>价值（元）</label><input name="cost" type="number" min="0" step="0.01" placeholder="0"></div>
      <div class="field span2"><label>备注（可选）</label><input name="note" placeholder="规格、加装日期…" autocomplete="off"></div>
    </div>
    <div class="qadd-added" id="qadd-added"></div>
    <div class="form-err"></div>
    <div class="modal-foot">
      <button type="button" class="btn btn-ghost" data-act="close-modal">完成</button>
      <button type="submit" class="btn btn-ink">添加子物品</button>
    </div>
  </form>`);
  const inp = $('#modal-root input[name=name]');
  if (inp) inp.focus();
}
async function submitQuickSub(form) {
  const errBox = form.querySelector('.form-err');
  errBox.classList.remove('show');
  const fd = new FormData(form);
  const inputName = form.querySelector('input[name=name]');
  const inputCost = form.querySelector('input[name=cost]');
  const inputNote = form.querySelector('input[name=note]');
  const name = String(fd.get('name') || '').trim();
  if (!name) return showErr(errBox, '请填写子物品名称');
  const cost = numVal(fd.get('cost'));
  if (Number.isNaN(cost) || cost < 0) return showErr(errBox, '价值必须是非负数');
  const parent = state._qaddParent || {};
  const parentId = Number(form.dataset.parent);
  try {
    await api('/api/items', { method: 'POST', body: {
      kind: 'asset', name, group: String(fd.get('group') || '').trim(), category: String(fd.get('category') || '').trim(), tags: [], cost,
      acquired_at: '', location_id: Number(parent.location_id || 0), note: String(fd.get('note') || ''),
      operator: state.operator, parent_id: parentId, rel: 'sub',
    } });
    state._qaddCount = (state._qaddCount || 0) + 1;
    state._qaddNames = (state._qaddNames || []).concat(name);
    if (inputName) { inputName.value = ''; inputName.focus(); }
    if (inputCost) inputCost.value = '';
    if (inputNote) inputNote.value = '';
    const box = $('#qadd-added');
    if (box) {
      box.style.display = 'block';
      box.innerHTML = `已添加 <b>${state._qaddCount}</b> 项：${state._qaddNames.map(t => esc(t)).join('、')}`;
    }
    toast(`已添加子物品「${name}」`);
    treeCollapsedSet().delete(parentId);
    saveTreeCollapsed();
    refreshAssetsSilent();
    if (state.detailId) openDetail(state.detailId);
  } catch (e) { showErr(errBox, e.message); }
}

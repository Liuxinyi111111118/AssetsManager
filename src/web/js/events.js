'use strict';
/* ═══════════════ Event delegation ═══════════════ */
document.addEventListener('click', async e => {
  if (dragSt.justDragged) { e.preventDefault(); e.stopPropagation(); return; }
  const el = e.target.closest('[data-act]');
  if (!el) {
    hideCtxMenu();
    const menu = $('#quick-menu');
    if (menu && !e.target.closest('.quick-wrap')) menu.classList.remove('open');
    return;
  }
  const act = el.dataset.act;
  hideCtxMenu();
  const closeQuick = () => { const m = $('#quick-menu'); if (m) m.classList.remove('open'); };
  try {
    switch (act) {
      case 'nav': closeQuick(); go(el.dataset.page, {}, { top: true }); break;
      case 'refresh': refresh(); break;
      case 'quick-toggle': { const m = $('#quick-menu'); if (m) m.classList.toggle('open'); break; }
      case 'quick-asset': closeQuick(); openItemModal('asset', null); break;
      case 'quick-asm': closeQuick(); await openAssembleModal(); break;
      case 'quick-sku': closeQuick(); openItemModal('sku', null); break;
      case 'quick-loc': closeQuick(); go('locations'); setTimeout(() => { const i = $('form[data-form="location"] input[name=name]'); if (i) i.focus(); }, 60); break;
      case 'loc-rename': openLocRenameModal(Number(el.dataset.id), el.dataset.name || ''); break;
      case 'loc-delete': {
        const id = Number(el.dataset.id), lname = el.dataset.name || '';
        if (Number(el.dataset.used || 0) > 0) { toast('该位置下仍有资产或库存，请先转移后再删除', true); break; }
        const ok = await confirmDialog('删除存放位置', `确定删除「${lname}」吗？删除后不可恢复。`, '确认删除');
        if (!ok) break;
        await api(`/api/locations/${id}?operator=${encodeURIComponent(state.operator)}`, { method: 'DELETE' });
        toast('位置已删除');
        refresh();
        break;
      }
      case 'open-detail': openDetail(Number(el.dataset.id)); break;
      case 'close-modal': closeModal(); break;
      case 'close-drawer': closeDrawer(); break;
      case 'confirm-yes': {
        const r = state._confirm;
        state._confirm = null;
        const root = $('#modal-root'); root.classList.remove('open'); root.innerHTML = '';
        if (r) r(true);
        break;
      }
      case 'edit-item': {
        const it = await api('/api/items/' + el.dataset.id);
        await openItemModal(it.kind || 'asset', it);
        break;
      }
      case 'delete-item': {
        const id = Number(el.dataset.id);
        const ok = await confirmDialog('删除条目', '删除后将从列表中移除，历史流水仍会保留。确定继续吗？', '确认删除');
        if (ok) {
          try {
            await api('/api/items/' + id + '?operator=' + encodeURIComponent(state.operator), { method: 'DELETE' });
            toast('已删除');
            if (state.detailId === id) closeDrawer();
            refresh();
          } catch (err) { toast(err.message, true); }
        }
        break;
      }
      case 'status-set': {
        const id = Number(el.dataset.id), to = el.dataset.status;
        await api('/api/items/' + id + '/status', { method: 'POST', body: { to_status: to, operator: state.operator } });
        toast('状态已更新为「' + to + '」');
        refreshAssetsSilent();
        if (state.detailId) openDetail(state.detailId);
        break;
      }
      case 'status-menu': {
        const id = Number(el.dataset.id);
        const r = el.getBoundingClientRect();
        openStatusMenu(id, r);
        break;
      }
      case 'switch-rel': {
        const parentId = Number(el.dataset.id), childId = Number(el.dataset.child), rel = el.dataset.rel;
        try {
          await api(`/api/items/${parentId}/links/${childId}?operator=${encodeURIComponent(state.operator)}`, { method: 'DELETE' });
          await api(`/api/items/${parentId}/links`, { method: 'POST', body: { child_id: childId, rel, operator: state.operator } });
          toast(rel === 'part' ? '已改为组成零件（并入组合）' : '已改为附属子物品');
        } finally {
          refreshAssetsSilent();
          if (state.detailId) openDetail(state.detailId);
        }
        break;
      }
      case 'stock-open': {
        const [it, ls] = await Promise.all([api('/api/items/' + el.dataset.id), api('/api/locations')]);
        openStockModal(it, ls.locations || []);
        break;
      }
      case 'stock-op': setStockOp(el.dataset.op); break;
      case 'quick-sub': closeQuick(); await openQuickSub(Number(el.dataset.id)); break;
      case 'sub-new': await openQuickSub(Number(el.dataset.id)); break;
      case 'tree-toggle': {
        const id = Number(el.dataset.id);
        const cs = treeCollapsedSet();
        if (cs.has(id)) cs.delete(id); else cs.add(id);
        saveTreeCollapsed();
        refreshAssetsSilent();
        break;
      }
      case 'tree-expand-all': {
        treeCollapsedSet().clear();
        saveTreeCollapsed();
        refreshAssetsSilent();
        break;
      }
      case 'tree-collapse-all': {
        const cs = treeCollapsedSet();
        const walk = ns => ns.forEach(n => { if ((n.children || []).length) { cs.add(n.id); walk(n.children); } });
        walk(state._treeRoots || []);
        saveTreeCollapsed();
        refreshAssetsSilent();
        break;
      }
      case 'link-open': {
        const parent = await api('/api/items/' + el.dataset.id);
        await openPickerModal(parent, el.dataset.rel || 'sub');
        break;
      }
      case 'pick-confirm': {
        const parentId = Number(el.dataset.id), rel = el.dataset.rel || 'sub';
        const ids = $$('#pick-list input[name=child]:checked').map(b => Number(b.value));
        const errBox = $('#modal-root .form-err');
        if (!ids.length) { showErr(errBox, '请至少选择一项'); break; }
        let done = 0;
        try {
          for (const cid of ids) {
            await api(`/api/items/${parentId}/links`, { method: 'POST', body: { child_id: cid, rel, operator: state.operator } });
            done++;
          }
          closeModal();
          toast(rel === 'part' ? `已并入 ${done} 个组成零件` : `已关联 ${done} 个附属子物品`);
          treeCollapsedSet().delete(parentId);
          saveTreeCollapsed();
          refreshAssetsSilent();
          if (state.detailId) openDetail(state.detailId);
        } catch (err) {
          if (done) { refreshAssetsSilent(); if (state.detailId) openDetail(state.detailId); }
          showErr(errBox, err.message || '关联失败');
        }
        break;
      }
      case 'unlink-item': {
        const parentId = Number(el.dataset.id), childId = Number(el.dataset.child);
        const isPart = el.dataset.part === '1';
        const ok = await confirmDialog(
          isPart ? '拆解组成零件' : '解除附属关联',
          isPart ? '拆解后该零件将恢复为独立资产，并重新计入台账与统计。确定继续吗？' : '解除后该资产仍是独立资产，仅不再挂在此物品下。确定继续吗？',
          isPart ? '确认拆解' : '确认解除'
        );
        if (!ok) break;
        await api(`/api/items/${parentId}/links/${childId}?operator=${encodeURIComponent(state.operator)}`, { method: 'DELETE' });
        toast(isPart ? '已拆解，零件恢复独立' : '已解除附属关系');
        refreshAssetsSilent();
        if (state.detailId) openDetail(state.detailId);
        break;
      }
      case 'asset-status': go('assets', { q: state.params.q, grp: state.params.grp, cat: state.params.cat, status: el.dataset.status }); break;
      case 'idle-days': go('overview', { idle_days: el.dataset.days }); break;
      case 'sd-mode': {
        state.ovSdMode = el.dataset.mode === 'value' ? 'value' : 'count';
        localStorage.setItem('am_sd_mode', state.ovSdMode);
        refresh();
        break;
      }
      case 'page-go': {
        const pg = Number(el.dataset.page);
        if (pg >= 1) go(state.page, Object.assign({}, state.params, { page: pg }), { top: true });
        break;
      }
      case 'import-dry': await runImport(true); break;
      case 'import-run': await runImport(false); break;
      default: break;
    }
  } catch (err) { toast((err && err.message) || '操作失败', true); }
});

document.addEventListener('submit', async e => {
  const form = e.target.closest('form[data-form]');
  if (!form) return;
  e.preventDefault();
  const kind = form.dataset.form;
  try {
    if (kind === 'gsearch') {
      const q = form.querySelector('input[name=q]').value.trim();
      go('assets', q ? { q } : {});
      return;
    }
    if (kind === 'asset-filter') {
      const fd = new FormData(form);
      const params = {};
      if (String(fd.get('q') || '').trim()) params.q = String(fd.get('q')).trim();
      if (fd.get('status')) params.status = fd.get('status');
      if (fd.get('grp')) params.grp = fd.get('grp');
      if (fd.get('cat')) params.cat = fd.get('cat');
      go('assets', params);
      return;
    }
    if (kind === 'inv-filter') {
      const q = form.querySelector('input[name=q]').value.trim();
      go('inventory', q ? { q } : {});
      return;
    }
    if (kind === 'item') { await submitItem(form); return; }
    if (kind === 'stock') { await submitStock(form); return; }
    if (kind === 'assemble') { await submitAssemble(form); return; }
    if (kind === 'qsub') { await submitQuickSub(form); return; }
    if (kind === 'location') {
      const errBox = form.querySelector('.form-err');
      errBox.classList.remove('show');
      const name = String(new FormData(form).get('name') || '').trim();
      if (!name) return showErr(errBox, '请输入位置名称');
      try {
        await api('/api/locations', { method: 'POST', body: { name, operator: state.operator } });
        toast('位置已创建');
        refresh();
      } catch (err) { showErr(errBox, err.message); }
      return;
    }
    if (kind === 'loc-rename') {
      const errBox = form.querySelector('.form-err');
      errBox.classList.remove('show');
      const name = String(new FormData(form).get('name') || '').trim();
      if (!name) return showErr(errBox, '请输入位置名称');
      try {
        await api('/api/locations/' + form.dataset.id, { method: 'PUT', body: { name, operator: state.operator } });
        closeModal();
        toast('位置已重命名');
        refresh();
      } catch (err) { showErr(errBox, err.message); }
      return;
    }
  } catch (err) { toast((err && err.message) || '操作失败', true); }
});

document.addEventListener('change', async e => {
  const el = e.target.closest('[data-act]');
  if (!el) return;
  const act = el.dataset.act;
  try {
    if (act === 'operator') {
      state.operator = el.value.trim() || '管理员';
      el.value = state.operator;
      localStorage.setItem('am_operator', state.operator);
      toast('操作人已设为 ' + state.operator);
    } else if (act === 'asset-grp' || act === 'asset-cat') {
      const params = {};
      if (state.params.q) params.q = state.params.q;
      if (state.params.status) params.status = state.params.status;
      const grp = act === 'asset-grp' ? el.value : (state.params.grp || '');
      const cat = act === 'asset-cat' ? el.value : (state.params.cat || '');
      if (grp) params.grp = grp;
      if (cat) params.cat = cat;
      go('assets', params);
    } else if (act === 'ledger-type') {
      go('ledger', el.value ? { type: el.value } : {});
    } else if (act === 'pick-toggle') {
      updatePickMeta();
    } else if (act === 'asm-part') {
      updateAsmMeta();
    } else if (act === 'import-file') {
      const f = el.files && el.files[0];
      if (!f) return;
      const text = await f.text();
      const ta = $('#import-text');
      if (ta) ta.value = text;
      toast('已载入 ' + f.name);
    }
  } catch (err) { toast((err && err.message) || '操作失败', true); }
});

document.addEventListener('input', e => {
  const el = e.target.closest('[data-act]');
  if (!el) return;
  const act = el.dataset.act;
  if (act === 'pick-search') {
    const q = el.value.trim().toLowerCase();
    $$('#pick-list .pick-row').forEach(r => { r.style.display = (!q || (r.dataset.search || '').includes(q)) ? '' : 'none'; });
  } else if (act === 'asm-search') {
    const q = el.value.trim().toLowerCase();
    $$('#asm-part-list .pick-row').forEach(r => { r.style.display = (!q || (r.dataset.search || '').includes(q)) ? '' : 'none'; });
  } else if (act === 'asm-cost') {
    state.asmAuto = false;
  }
});

document.addEventListener('contextmenu', e => {
  const row = e.target.closest('tr[data-item-id]');
  if (!row) { hideCtxMenu(); return; }
  e.preventDefault();
  openCtxMenu(row.dataset.itemId, e.clientX, e.clientY);
});

window.addEventListener('scroll', hideCtxMenu, true);

document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    hideCtxMenu();
    const mr = $('#modal-root');
    if (mr && mr.classList.contains('open')) { closeModal(); return; }
    if (state.detailId) closeDrawer();
    const m = $('#quick-menu'); if (m) m.classList.remove('open');
    return;
  }
  if (e.key === '/' && !/INPUT|TEXTAREA|SELECT/.test((document.activeElement && document.activeElement.tagName) || '')) {
    e.preventDefault();
    const s = $('#modal-root.open') ? null : $('form[data-form="gsearch"] input[name=q]');
    if (s) { s.focus(); s.select(); }
  }
});

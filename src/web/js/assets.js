'use strict';
/* ═══════════════ Assets ═══════════════ */
/* ═══════════════ Assets (git-branch tree) ═══════════════ */
const TREE_COLORS = ['#17191B', '#D2452A', '#1E6B57', '#3F6384', '#7A4566', '#B47B18'];
const TREE_H = 58, TREE_MID = 29;
const treeColor = lv => TREE_COLORS[((lv % TREE_COLORS.length) + TREE_COLORS.length) % TREE_COLORS.length];
const treeX = lv => 15 + lv * 20;

function treeCollapsedSet() {
  if (!state.treeCollapsed) {
    try { state.treeCollapsed = new Set(JSON.parse(localStorage.getItem('am_tree_collapsed') || '[]')); }
    catch (e) { state.treeCollapsed = new Set(); }
  }
  return state.treeCollapsed;
}
function saveTreeCollapsed() {
  try { localStorage.setItem('am_tree_collapsed', JSON.stringify([...treeCollapsedSet()])); } catch (e) { /* ignore */ }
}

function graphSvg(row) {
  const { depth, lanesFull, hasNext, open, rel } = row;
  const w = treeX(depth) + 15;
  const mid = TREE_MID, h = TREE_H;
  const parts = [];
  const line = (lv, y1, y2) => parts.push(`<line x1="${treeX(lv)}" y1="${y1}" x2="${treeX(lv)}" y2="${y2}" stroke="${treeColor(lv)}" stroke-width="1.6" stroke-linecap="round" opacity=".9"/>`);
  // 祖先分支的贯穿竖线
  lanesFull.forEach((cont, lv) => { if (cont) line(lv, 0, h); });
  if (depth > 0) {
    const xp = treeX(depth - 1), xc = treeX(depth);
    // 从父分支弯入当前节点（git 分支弯线）
    parts.push(`<path d="M ${xp} 0 L ${xp} ${mid - 7} C ${xp} ${mid - 1} ${xp + 2} ${mid} ${xp + 8} ${mid} L ${xc} ${mid}" fill="none" stroke="${treeColor(depth - 1)}" stroke-width="1.6" stroke-linecap="round" opacity=".9"/>`);
    if (hasNext) line(depth - 1, mid, h);
  } else if (open) {
    line(0, mid, h);
  }
  if (depth > 0 && open) line(depth, mid, h);
  // 节点标记：资产实心圆 / 附属空心圆 / 零件菱形
  const cx = treeX(depth), c = treeColor(depth);
  if (rel === 'part') {
    parts.push(`<rect x="${cx - 4}" y="${mid - 4}" width="8" height="8" transform="rotate(45 ${cx} ${mid})" fill="${c}" stroke="var(--card)" stroke-width="1.6"/>`);
  } else if (rel === 'sub') {
    parts.push(`<circle cx="${cx}" cy="${mid}" r="4.5" fill="var(--card)" stroke="${c}" stroke-width="2.2"/>`);
  } else {
    parts.push(`<circle cx="${cx}" cy="${mid}" r="4.5" fill="${c}" stroke="var(--card)" stroke-width="2"/>`);
  }
  return `<svg class="graph" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true">${parts.join('')}</svg>`;
}

function filterTreeNodes(nodes, pred, forced, counter) {
  const res = [];
  for (const n of nodes || []) {
    const kids = n.children || [];
    const fk = filterTreeNodes(kids, pred, forced, counter);
    const m = pred(n);
    if (m) counter.matched++;
    if (m || fk.length) {
      if (fk.length) forced.add(n.id);
      res.push({ n, kids: fk });
    }
  }
  return res;
}
function wrapTree(nodes) {
  return (nodes || []).map(n => ({ n, kids: wrapTree(n.children || []) }));
}
function collectRows(out, wnodes, depth, lanesFull, collapsed, forced) {
  wnodes.forEach((w, i) => {
    const hasNext = i < wnodes.length - 1;
    const hasKids = w.kids.length > 0;
    const open = hasKids && (forced.has(w.n.id) || !collapsed.has(w.n.id));
    out.push({ n: w.n, depth, lanesFull, hasNext, hasKids, open });
    if (open) {
      collectRows(out, w.kids, depth + 1, depth === 0 ? [] : lanesFull.concat([hasNext]), collapsed, forced);
    }
  });
}
function refreshAssetsSilent() {
  // 统一走同页离屏刷新：保持滚动位置、不闪骨架屏，并带渲染序号防过期覆盖
  render();
}

async function renderAssets(root, opts) {
  const p = state.params;
  const q = (p.q || '').trim(), status = p.status || '', grp = p.grp || '', cat = p.cat || '';
  if (!(opts && opts.silent)) root.innerHTML = `<div class="card sk" style="height:56px;margin-bottom:18px"></div><div class="card sk" style="height:420px"></div>`;
  let tree, stats;
  try {
    [tree, stats] = await Promise.all([api('/api/tree'), api('/api/stats')]);
  } catch (e) { root.innerHTML = errorState(e.message); return; }
  state.stats = stats;
  const roots = tree.roots || [];
  state._treeRoots = roots;
  const nodeMap = {};
  const indexNodes = ns => ns.forEach(n => { nodeMap[n.id] = n; indexNodes(n.children || []); });
  indexNodes(roots);
  state._nodeMap = nodeMap;

  const groups = (stats.group_dist || []).map(g => g.group).filter(g => g && g !== '未分组');
  const cats = (stats.category_dist || []).map(c => c.category).filter(c => c && c !== '未分类');
  const statusChips = ['', ...STATUS].map(s => `<button class="chip ${status === s ? 'on' : ''}" data-act="asset-status" data-status="${esc(s)}">${s || '全部'}</button>`).join('');
  const grpOpts = `<option value="">全部分组</option>` + groups.map(g => `<option value="${esc(g)}" ${grp === g ? 'selected' : ''}>${esc(g)}</option>`).join('');
  const catOpts = `<option value="">全部分类</option>` + cats.map(c => `<option value="${esc(c)}" ${cat === c ? 'selected' : ''}>${esc(c)}</option>`).join('');

  const filtering = !!(q || status || grp || cat);
  const qLow = q.toLowerCase();
  const pred = n => {
    if (status && n.status !== status) return false;
    if (grp && (n.group || '') !== grp) return false;
    if (cat && (n.category || '') !== cat) return false;
    if (qLow) {
      const hay = [n.name, n.group, n.category, n.note].filter(Boolean).join(' ').toLowerCase();
      if (!hay.includes(qLow)) return false;
    }
    return true;
  };
  const forced = new Set();
  const counter = { matched: 0 };
  const wroots = filtering ? filterTreeNodes(roots, pred, forced, counter) : wrapTree(roots);
  const collapsed = treeCollapsedSet();
  const rows = [];
  collectRows(rows, wroots, 0, [], collapsed, forced);

  const rowsHtml = rows.map(r => {
    const it = r.n;
    const kids = it.children || [];
    const subN = kids.filter(c => c.rel === 'sub').length;
    const partN = kids.filter(c => c.rel === 'part').length;
    const badges = (subN ? `<span class="rel-badge">附属 ${subN}</span>` : '') + (partN ? `<span class="rel-badge part">组合 ${partN}</span>` : '');
    const relLabel = it.rel === 'sub' ? ' · 附属子物品' : (it.rel === 'part' ? ' · 组成零件' : '');
    const toggle = r.hasKids
      ? `<button class="tree-toggle${r.open ? ' open' : ''}" data-act="tree-toggle" data-id="${it.id}" aria-label="${r.open ? '收起' : '展开'}" title="${r.open ? '收起' : '展开'}"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5 L7 5 L3 8.5"/></svg></button>`
      : '<span class="tree-toggle-spacer"></span>';
    return `
    <tr data-item-id="${it.id}">
      <td class="tree-td"><div class="tree-cell">
        ${graphSvg(r)}
        ${toggle}
        <div class="tree-main">
          <div class="name-wrap"><div class="name" data-act="open-detail" data-id="${it.id}">${esc(it.name)}</div>${badges}<button class="row-add" data-act="quick-sub" data-id="${it.id}" title="添加附属子物品（右键行也可）" aria-label="添加附属子物品">＋</button></div>
          <div class="sub">#${it.id}${relLabel}${it.acquired_at ? ' · 购入 ' + esc(it.acquired_at) : ''}</div>
        </div>
      </div></td>
      <td>${it.group ? `<span class="tagmini">${esc(it.group)}</span>` : '<span class="sub">未分组</span>'}</td>
      <td>${it.category ? esc(it.category) : '<span class="sub">未分类</span>'}</td>
      <td class="num">${money(it.cost)}</td>
      <td>${it.location ? esc(it.location) : '<span class="sub">未指定</span>'}</td>
      <td><button class="pill pill-btn" data-act="status-menu" data-id="${it.id}" data-status="${esc(it.status)}" style="--c:${STRGB[it.status] || '125,122,114'}" title="点击修改状态">${esc(it.status)}<span class="caret">▾</span></button></td>
      <td><span class="sub num" style="font-size:11.5px">${dstr(it.updated_ts, false)}</span></td>
      <td><div class="actions"><button class="btn-text" data-act="edit-item" data-id="${it.id}">编辑</button><button class="btn-text btn-danger" data-act="delete-item" data-id="${it.id}">删除</button></div></td>
    </tr>`;
  }).join('');

  const meta = filtering
    ? `命中 ${counter.matched} 件 · 全部 ${stats.asset_count || 0} 件`
    : `共 ${stats.asset_count || 0} 件 · ${money(stats.asset_value || 0)}`;
  const tableHtml = rows.length ? `
    <div class="tbl-wrap"><table class="tbl tree-tbl">
      <thead><tr><th>资产 · 分支视图</th><th>分组</th><th>分类</th><th>价值</th><th>存放位置</th><th>状态</th><th>最近更新</th><th style="text-align:right">操作</th></tr></thead>
      <tbody>${rowsHtml}</tbody>
    </table></div>
    <div class="tree-foot">
      <div class="tree-legend"><i><span class="tl-dot" style="background:var(--ink)"></span>资产</i><i><span class="tl-ring"></span>附属子物品</i><i><span class="tl-dia"></span>组成零件</i><i style="opacity:.85">点击箭头展开 / 收起 · 右键行快速添加子物品</i></div>
      <span class="sub num">共 ${rows.length} 行</span>
    </div>`
    : emptyState('没有符合条件的资产', filtering ? '换个关键词或清空筛选试试' : '点击右上角「新建」添加第一件资产', `<button class="btn btn-ink btn-sm" data-act="quick-asset">＋ 新增资产</button>`);

  root.innerHTML = `
  <div class="filterbar reveal">
    <form class="search" data-form="asset-filter" autocomplete="off">
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/></svg>
      <input name="q" value="${esc(q)}" placeholder="搜索名称 / 分组 / 分类 / 备注…">
      <input type="hidden" name="status" value="${esc(status)}">
      <input type="hidden" name="grp" value="${esc(grp)}">
      <input type="hidden" name="cat" value="${esc(cat)}">
    </form>
    <div class="filters">${statusChips}</div>
    <select class="mini-select" data-act="asset-grp">${grpOpts}</select>
    <select class="mini-select" data-act="asset-cat">${catOpts}</select>
    <div class="tree-tools">
      <span class="filter-meta">${meta}</span>
      <button class="btn btn-ghost btn-sm" data-act="tree-expand-all">展开全部</button>
      <button class="btn btn-ghost btn-sm" data-act="tree-collapse-all">收起全部</button>
    </div>
  </div>
  <div class="card tbl-card reveal" style="animation-delay:.05s">${tableHtml}</div>`;
}

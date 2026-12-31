'use strict';
/* ═══════════════ Data ═══════════════ */
async function renderData(root) {
  root.innerHTML = `
  <div class="card reveal" style="margin-bottom:18px">
    <div class="card-head"><div><div class="card-kicker">Export · 导出</div><div class="card-title">导出 CSV 备份</div></div><div class="card-meta">UTF-8 BOM · Excel 可直接打开</div></div>
    <div class="exp-grid">
      <a class="exp-card" href="/api/export.csv" download><b>全部条目</b><span>资产 + 商品 SKU 及库存数量</span><i>DOWNLOAD · CSV →</i></a>
      <a class="exp-card" href="/api/export.csv?kind=asset" download><b>仅资产</b><span>名称、分组、分类、价值、状态、位置</span><i>DOWNLOAD · CSV →</i></a>
      <a class="exp-card" href="/api/export.csv?kind=sku" download><b>仅商品 SKU</b><span>编码、成本、售价、低库存阈值、总库存</span><i>DOWNLOAD · CSV →</i></a>
    </div>
  </div>
  <div class="card reveal" style="animation-delay:.06s">
    <div class="card-head"><div><div class="card-kicker">Import · 导入</div><div class="card-title">批量导入条目</div></div><div class="card-meta">逐行校验 · 任一行有误则整体不导入</div></div>
    <div class="file-row">
      <input type="file" accept=".csv,text/csv" data-act="import-file">
      <span class="sub">选择本地 CSV 文件，或直接把内容粘贴到下方</span>
    </div>
    <textarea class="import-area" id="import-text" placeholder="name,kind,sku_code,category,tags,unit,cost,price,low_stock,status,location,acquired_at,note,qty&#10;单反相机,asset,,,,摄影,8500,,,,书房,2025-06-01,含 24-70 镜头,&#10;可乐 330ml,sku,SKU-0001,饮品,快消;饮料,罐,2.5,4.5,20,,一号仓,,,120"></textarea>
    <div class="import-btns">
      <button class="btn btn-ghost" data-act="import-dry">预检（不写入）</button>
      <button class="btn btn-ink" data-act="import-run">执行导入</button>
    </div>
    <div id="import-result"></div>
    <div class="code-hint">必需列：name · 可选列：kind(asset/sku，默认 asset)、sku_code、group(分组)、category(分类)、unit、cost、price、low_stock、status(在用/闲置/借出/维修/报废)、location(不存在会自动创建)、acquired_at、note、qty(仅 sku 初始库存)</div>
  </div>`;
}

/* CSV 导入 */
/* ═══════════════ CSV import ═══════════════ */
function errList(errors, prefix) {
  return `<div class="result-err">${esc(prefix)}<ul class="err-list">${errors.map(x => `<li>${x.line ? '第 ' + x.line + ' 行：' : ''}${esc(x.error || '未知错误')}</li>`).join('')}</ul></div>`;
}
async function runImport(dry) {
  const box = $('#import-result');
  const ta = $('#import-text');
  const text = (ta && ta.value ? ta.value : '').replace(/^\uFEFF/, '').trim();
  if (!text) { box.innerHTML = '<div class="result-err">请先粘贴 CSV 内容或选择文件</div>'; return; }
  box.innerHTML = '<div class="result-info">处理中…</div>';
  try {
    const res = await api('/api/import.csv' + (dry ? '?dry_run=1' : ''), { method: 'POST', body: text, contentType: 'text/csv; charset=utf-8' });
    if (res.dry_run) {
      box.innerHTML = `<div class="result-ok">预检通过 · 共 ${res.rows} 行数据可导入（尚未写入）</div>`;
    } else {
      box.innerHTML = `<div class="result-ok">导入完成 · 已创建 ${res.imported} 条记录</div>`;
      toast('CSV 导入完成');
      refresh();
    }
  } catch (e) {
    const errs = e.data && e.data.errors;
    if (errs && errs.length) {
      const prefix = e.data.imported != null ? `已导入 ${e.data.imported} 条，另有 ${errs.length} 处失败：` : `发现 ${errs.length} 处问题，未导入任何数据：`;
      box.innerHTML = errList(errs, prefix);
    } else {
      box.innerHTML = `<div class="result-err">${esc(e.message)}</div>`;
    }
  }
}

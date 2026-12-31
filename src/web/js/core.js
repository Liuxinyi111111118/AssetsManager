'use strict';
/* ═══════════════ Core helpers ═══════════════ */
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));
const esc = s => String(s == null ? '' : s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const nf = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 2 });
const money = x => '¥' + nf.format(Math.round((Number(x) || 0) * 100) / 100);
const num = x => nf.format(Number(x) || 0);
const p2 = n => String(n).padStart(2, '0');
function dstr(ts, withTime) {
  if (!ts) return '—';
  const d = new Date(ts * 1000);
  const s = `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}`;
  return withTime === false ? s : `${s} ${p2(d.getHours())}:${p2(d.getMinutes())}`;
}
const splitTags = s => String(s || '').split(/[,，;；、\s]+/).map(t => t.trim()).filter(Boolean);

const STATUS = ['在用', '闲置', '借出', '维修', '报废'];
const STRGB = { '在用': '30,107,87', '闲置': '180,123,24', '借出': '63,99,132', '维修': '122,69,102', '报废': '125,122,114' };
const pill = s => s ? `<span class="pill" style="--c:${STRGB[s] || '125,122,114'}">${esc(s)}</span>` : '';
const tagsHtml = tags => {
  const a = tags || [];
  if (!a.length) return '<span class="sub">—</span>';
  const shown = a.slice(0, 3).map(t => `<span class="tagmini">${esc(t)}</span>`).join('');
  return shown + (a.length > 3 ? `<span class="sub">+${a.length - 3}</span>` : '');
};
const emptyState = (title, sub, action) => `<div class="empty"><div class="empty-mark">空</div><div class="empty-title">${title}</div><div class="empty-sub">${sub}</div>${action || ''}</div>`;
const errorState = msg => `<div class="card">${emptyState('加载失败', esc(msg || '请确认本地服务仍在运行'), '<button class="btn btn-ghost btn-sm" data-act="refresh">重试</button>')}</div>`;
const skCard = h => `<div class="card sk" style="height:${h || 200}px"></div>`;

const state = {
  page: 'overview',
  params: {},
  operator: localStorage.getItem('am_operator') || '管理员',
  detailId: null,
  stockOp: 'in',
  ovSdMode: localStorage.getItem('am_sd_mode') || 'count',
  stats: null,
  _confirm: null,
  _locs: [],
};

const NAV = [
  { id: 'overview', label: '总览', sub: 'Overview' },
  { id: 'assets', label: '资产', sub: 'Assets' },
  { id: 'inventory', label: '库存', sub: 'Inventory' },
  { id: 'locations', label: '地点', sub: 'Locations' },
  { id: 'ledger', label: '流水', sub: 'Ledger' },
  { id: 'data', label: '数据', sub: 'Data' },
];
const TITLES = {
  overview: '总览', assets: '资产台账', inventory: '库存与仓库',
  locations: '存放地点', ledger: '操作流水', data: '数据导入导出',
};

async function api(path, opts = {}) {
  const init = { method: opts.method || 'GET', headers: {} };
  if (opts.body !== undefined) {
    if (typeof opts.body === 'string') {
      init.body = opts.body;
      init.headers['Content-Type'] = opts.contentType || 'text/plain; charset=utf-8';
    } else {
      init.body = JSON.stringify(opts.body);
      init.headers['Content-Type'] = 'application/json';
    }
  }
  let res;
  try { res = await fetch(path, init); }
  catch (e) { setConn(false); throw new Error('无法连接本地服务'); }
  setConn(true);
  const text = await res.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { data = { raw: text }; }
  if (!res.ok) {
    const msg = (data && (data.error || (data.errors && data.errors[0] && data.errors[0].error))) || `请求失败（${res.status}）`;
    const err = new Error(msg);
    err.status = res.status; err.data = data;
    throw err;
  }
  return data;
}
function setConn(ok) {
  const dot = $('#conn-dot'), label = $('#conn-state');
  if (!dot) return;
  dot.classList.toggle('off', !ok);
  label.textContent = ok ? '本地服务已连接' : '服务连接中断';
}

function toast(msg, isErr) {
  const root = $('#toast-root');
  const el = document.createElement('div');
  el.className = 'toast' + (isErr ? ' err' : '');
  el.textContent = msg;
  root.appendChild(el);
  setTimeout(() => {
    el.style.transition = 'opacity .3s, transform .3s';
    el.style.opacity = '0'; el.style.transform = 'translateY(6px)';
    setTimeout(() => el.remove(), 320);
  }, 2500);
}
function showErr(box, msg) {
  if (!box) return;
  box.textContent = msg;
  box.classList.add('show');
}
function openModal(html) {
  const root = $('#modal-root');
  root.innerHTML = `<div class="modal-mask" data-act="close-modal"></div><div class="modal">${html}</div>`;
  root.classList.add('open');
}
function closeModal() {
  const root = $('#modal-root');
  root.classList.remove('open');
  root.innerHTML = '';
  if (state._confirm) { const r = state._confirm; state._confirm = null; r(false); }
}
function confirmDialog(title, desc, okLabel) {
  return new Promise(resolve => {
    state._confirm = resolve;
    openModal(`<div class="modal-head"><div><div class="modal-title">${esc(title)}</div><div class="modal-sub">${esc(desc)}</div></div><button class="x-btn" data-act="close-modal">×</button></div>
      <div class="modal-foot"><button class="btn btn-ghost" data-act="close-modal">取消</button><button class="btn btn-ink" style="background:var(--red)" data-act="confirm-yes">${esc(okLabel || '确定')}</button></div>`);
  });
}
function closeDrawer() {
  state.detailId = null;
  const root = $('#drawer-root');
  root.classList.remove('open');
  root.innerHTML = '';
}

/* ═══════════════ Router ═══════════════ */
function parseHash() {
  const h = location.hash.replace(/^#\/?/, '');
  const [page, qs] = h.split('?');
  const params = {};
  new URLSearchParams(qs || '').forEach((v, k) => { params[k] = v; });
  return { page: page || 'overview', params };
}
function go(page, params = {}, opts = {}) {
  const clean = {};
  Object.keys(params).forEach(k => {
    const v = params[k];
    if (v !== '' && v != null && !(k === 'page' && String(v) === '1')) clean[k] = v;
  });
  const qs = new URLSearchParams(clean).toString();
  const target = '#/' + page + (qs ? '?' + qs : '');
  if (opts.top) state._forceTop = true;
  if (location.hash === target) {
    state.page = page; state.params = clean; render();
  } else {
    location.hash = target;
  }
}
function refresh() { render(); }

function render() {
  const page = NAV.some(n => n.id === state.page) ? state.page : 'overview';
  state.page = page;
  const nav = NAV.find(n => n.id === page);
  $$('.nav-item').forEach(el => el.classList.toggle('active', el.dataset.page === page));
  $('#page-kicker').textContent = nav.sub.toUpperCase() + ' · 资产管家';
  $('#page-title').textContent = TITLES[page] || nav.label;
  const gs = $('form[data-form="gsearch"] input[name=q]');
  if (gs) gs.value = (page === 'assets' && state.params.q) ? state.params.q : '';
  document.title = (TITLES[page] || '资产管家') + ' · 资产管家';
  const root = $('#view');
  const fn = PAGES[page] || renderOverview;
  const samePage = state._renderedPage === page;
  const toTop = !samePage || !!state._forceTop;
  state._renderedPage = page;
  state._forceTop = false;
  const mySeq = (state._renderSeq = (state._renderSeq || 0) + 1);
  const y = toTop ? 0 : window.scrollY;
  if (toTop) {
    // 切换页面 / 分页跳转：回到顶部并先显示骨架
    root.classList.remove('page-enter');
    root.innerHTML = '<div class="card sk" style="height:320px"></div>';
    window.scrollTo({ top: 0, behavior: 'instant' });
  }
  // 离屏渲染完成后一次性替换：同页刷新/切换筛选时保留滚动位置，不闪骨架屏；
  // 渲染序号保证快速连续点击/切页时过期结果不会覆盖新页面
  const tmp = document.createElement('div');
  fn(tmp)
    .catch(e => { tmp.innerHTML = errorState(e && e.message ? e.message : String(e)); })
    .then(() => {
      if (state._renderSeq !== mySeq) return;
      root.classList.remove('page-enter');
      if (toTop) {
        void root.offsetWidth;
        root.classList.add('page-enter');
      }
      root.innerHTML = tmp.innerHTML;
      const maxY = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
      window.scrollTo({ top: Math.min(y, maxY), behavior: 'instant' });
    });
}


/* 通用分页条 */
function pagerHtml(page, pageSize, total) {
  const pages = Math.max(1, Math.ceil(total / pageSize));
  return `<div class="pager"><span>共 ${total} 条 · 第 ${page} / ${pages} 页</span><div class="pager-btns">
    <button class="btn btn-ghost btn-sm" data-act="page-go" data-page="${page - 1}" ${page <= 1 ? 'disabled' : ''}>上一页</button>
    <button class="btn btn-ghost btn-sm" data-act="page-go" data-page="${page + 1}" ${page >= pages ? 'disabled' : ''}>下一页</button>
  </div></div>`;
}

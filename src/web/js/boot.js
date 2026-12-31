'use strict';
const PAGES = {
  overview: renderOverview, assets: renderAssets, inventory: renderInventory,
  locations: renderLocations, ledger: renderLedger, data: renderData,
};

/* ═══════════════ Init ═══════════════ */
function init() {
  const op = $('#operator-input');
  if (op) op.value = state.operator;
  window.addEventListener('hashchange', () => {
    const r = parseHash();
    state.page = NAV.some(n => n.id === r.page) ? r.page : 'overview';
    state.params = r.params;
    render();
  });
  const r = parseHash();
  state.page = NAV.some(n => n.id === r.page) ? r.page : 'overview';
  state.params = r.params;
  render();
  api('/api/health').then(() => setConn(true)).catch(() => setConn(false));
}
init();

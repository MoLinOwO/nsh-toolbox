(() => {
  if (window !== window.top || location.origin !== 'https://pay.envoygames.tw'
      || !/^\/nsh\/(?:[^/]+\/)?topup\/?$/.test(location.pathname)) return;
  const uid = __BOUND_UID__;
  const key = 'nsh-toolbox-logged-in-uid';
  if (!uid || sessionStorage.getItem(key) === uid) return;

  const visible = el => !!el && el.getClientRects().length > 0;
  let prepared;
  let submitted = false;
  const timeout = Date.now() + 60000;
  const timer = setInterval(() => {
    if (Date.now() >= timeout) return clearInterval(timer);
    const logout = [...document.querySelectorAll('button,a,[role="button"],[class*="logout"]')]
      .some(el => visible(el) && el.innerText?.replace(/\s/g, '') === '登出');
    if (logout) {
      sessionStorage.setItem(key, uid);
      return clearInterval(timer);
    }
    if (submitted) return;
    const form = [...document.querySelectorAll('.userid-login')].find(visible);
    const input = form?.querySelector('input[placeholder*="ID"]:not(:disabled)');
    if (!visible(input)) {
      const tab = [...document.querySelectorAll('.roleid-tab-item,.adm-tabs-tab,.bui-tabs-bar,[role="tab"]')]
        .find(el => visible(el) && el.innerText?.replace(/\s/g, '') === '角色ID登入');
      if (tab && !tab.matches('.active,.adm-tabs-tab-active,.bui-tabs-bar-active,[aria-selected="true"]')) tab.click();
      return;
    }
    const button = form.querySelector('button.userid-login-btn');
    const consent = form.querySelector('input.bui-checkbox-input');
    if (!visible(button) || !consent || consent.disabled) return;
    if (input.value !== uid) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, uid);
      input.dispatchEvent(new Event('input', {bubbles: true}));
      prepared = null;
      return;
    }
    if (!consent.checked) {
      consent.click();
      prepared = null;
      return;
    }
    // WebView 縮放後官網可能重建手機版表單，再確認一次目前的欄位與按鈕。
    if (prepared !== button) {
      prepared = button;
      return;
    }
    if (!button.disabled) {
      submitted = true;
      button.click();
    }
  }, 300);
})();

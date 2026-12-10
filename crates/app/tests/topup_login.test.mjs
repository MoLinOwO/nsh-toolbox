import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../src/topup_login.js', import.meta.url), 'utf8')
  .replace('__BOUND_UID__', '"123456"');

test('只在儲值首頁的頂層文件代入 UID', () => {
  const window = {};
  window.top = window;
  for (const url of ['https://example.org/nsh/topup', 'https://pay.envoygames.tw/nsh/payment']) {
    runInNewContext(script, { window, location: new URL(url) });
  }
  runInNewContext(script, { window: { top: {} }, location: new URL('https://pay.envoygames.tw/nsh/topup') });
});

test('換成小視窗表單後只送出當前 UID 一次，確認登入才記錄成功', () => {
  const visible = { getClientRects: () => [1] };
  class Input {
    get value() { return this.text || ''; }
    set value(v) { this.text = v; }
    dispatchEvent() {}
    getClientRects() { return [1]; }
  }
  function form() {
    const input = new Input();
    const consent = { checked: false, click() { this.checked = true; } };
    const button = { ...visible, clicks: 0, click() { this.clicks++; } };
    return { ...visible, input, button, querySelector(selector) {
      if (selector.includes('placeholder')) return input;
      return selector.startsWith('button') ? button : consent;
    } };
  }

  const desktop = form();
  const mobile = form();
  let current = desktop;
  let signedIn = false;
  let tick;
  const saved = new Map();
  const window = {};
  window.top = window;
  const context = {
    window, location: new URL('https://pay.envoygames.tw/nsh/zh-TW/topup'),
    HTMLInputElement: Input, Event,
    sessionStorage: { getItem: k => saved.get(k), setItem: (k, v) => saved.set(k, v) },
    document: { querySelectorAll(selector) {
      if (selector === '.userid-login') return [current];
      return signedIn ? [{ ...visible, innerText: '登出' }] : [];
    } },
    setInterval: fn => { tick = fn; return 1; },
    clearInterval: () => { tick = null; },
  };
  runInNewContext(script, context);
  for (let i = 0; i < 3; i++) tick();
  assert.equal(desktop.input.value, '123456');
  current = mobile;
  for (let i = 0; i < 8; i++) tick();
  assert.equal(mobile.input.value, '123456');
  assert.equal(desktop.button.clicks, 0);
  assert.equal(mobile.button.clicks, 1);
  assert.equal(saved.size, 0);
  signedIn = true;
  tick();
  assert.equal(tick, null);
  signedIn = false;
  runInNewContext(script, context);
  assert.equal(tick, null, '手動登出後重新載入應保留登出狀態');
});

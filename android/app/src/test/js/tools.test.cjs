const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const assets = path.resolve(__dirname, '../../main/assets/crow-tools');

function setup(load) {
  let initialized = 0, destroyed = 0, shown = 0;
  const library = { init() { initialized++; }, show() { shown++; }, destroy() { destroyed++; } };
  const sandbox = {};
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'tools.js'), 'utf8'), sandbox);
  const tools = sandbox.CrowContentTools.create(load, () => library);
  return { tools, counts: () => ({ initialized, destroyed, shown }) };
}

test('inspection loads the packaged library on demand and can reopen', async () => {
  let loads = 0;
  const { tools, counts } = setup(async () => { loads++; });
  assert.equal(loads, 0);
  await tools.inspector(true);
  await tools.inspector(true);
  assert.deepEqual(counts(), { initialized: 1, destroyed: 0, shown: 2 });
  await tools.inspector(false);
  await tools.inspector(true);
  assert.deepEqual(counts(), { initialized: 2, destroyed: 1, shown: 3 });
});

test('turning inspection off during library loading cannot reopen it later', async () => {
  let finish;
  const { tools, counts } = setup(() => new Promise(resolve => { finish = resolve; }));
  const pending = tools.inspector(true);
  await tools.inspector(false);
  finish();
  await pending;
  assert.equal(counts().initialized, 0);
});

test('page disposal invalidates delayed inspection commands', async () => {
  let finish;
  const { tools, counts } = setup(() => new Promise(resolve => { finish = resolve; }));
  const pending = tools.inspector(true);
  tools.dispose();
  finish();
  await pending;
  assert.equal(counts().initialized, 0);
});

test('back-forward cache restoration reconnects page tools without keeping old transfers', () => {
  const events = {};
  const ports = [];
  let disposed = 0;
  const window = { addEventListener(type, handler) { events[type] = handler; } };
  window.top = window;
  const sandbox = { window, document: { readyState: 'complete' }, fetch() {}, btoa() {},
    CrowContentTools: { create() { return { inspector() {}, dispose() { disposed++; } }; } },
    CrowTransfer: { create() { return { receive() {}, dispose() { disposed++; } }; } },
    browser: { runtime: { connectNative() {
      const port = { onMessage: { addListener() {} }, onDisconnect: { addListener() {} },
        postMessage() {}, disconnect() { this.closed = true; } };
      ports.push(port);
      return port;
    } } },
  };
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'content.js'), 'utf8'), sandbox);
  assert.equal(ports.length, 1);
  events.pagehide();
  assert.equal(ports[0].closed, true);
  assert.equal(disposed, 2);
  events.pageshow({ persisted: true });
  assert.equal(ports.length, 2);
});

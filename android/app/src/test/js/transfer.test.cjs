const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const assets = path.resolve(__dirname, '../../main/assets/crow-tools');

function create(send, fetcher) {
  const sandbox = { URL, Uint8Array, AbortController, setTimeout, clearTimeout };
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'transfer.js'), 'utf8'), sandbox);
  return sandbox.CrowTransfer.create(send, fetcher, bytes => Buffer.from(bytes).toString('base64'));
}

test('streams credentialed fetches with bounded, acknowledged chunks', async () => {
  const bytes = new Uint8Array(90_000).map((_, i) => i % 251);
  const packets = [];
  let transfer;
  transfer = create(packet => {
    packets.push(packet);
    if (['downloadMeta', 'downloadChunk', 'downloadDone'].includes(packet.type)) {
      queueMicrotask(() => transfer.receive({ type: 'ack', id: packet.id, seq: packet.seq }));
    }
  }, async (url, options) => {
    assert.equal(url, 'https://example.com/private-file');
    assert.equal(options.credentials, 'include');
    return new Response(bytes, { headers: { 'Content-Type': 'video/mp4' } });
  });
  await transfer.receive({ type: 'download', id: 'requested-by-native', url: 'https://example.com/private-file' });
  const chunks = packets.filter(p => p.type === 'downloadChunk');
  assert.ok(chunks.length >= 3);
  assert.ok(chunks.every(p => Buffer.from(p.data, 'base64').length <= 32768));
  assert.deepEqual(Buffer.concat(chunks.map(p => Buffer.from(p.data, 'base64'))), Buffer.from(bytes));
  assert.equal(packets.at(-1).type, 'downloadDone');
  assert.equal(packets.at(-1).total, bytes.length);
});

test('no chunk is sent before native metadata acknowledgement', async () => {
  const packets = [];
  const transfer = create(p => packets.push(p), async () => new Response('bytes'));
  const pending = transfer.receive({ type: 'download', id: 'one', url: 'blob:https://example.com/id' });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(packets.length, 1);
  assert.equal(packets[0].type, 'downloadMeta');
  transfer.receive({ type: 'cancel', id: 'one' });
  await pending;
  assert.equal(packets.some(p => p.type === 'downloadDone'), false);
});

test('HTTP errors and unsupported schemes never publish file data', async () => {
  const packets = [];
  let requests = 0;
  const transfer = create(p => packets.push(p), async () => { requests++; return new Response('denied', { status: 403 }); });
  await transfer.receive({ type: 'download', id: 'one', url: 'https://example.com/file' });
  await transfer.receive({ type: 'download', id: 'two', url: 'file:///private-data' });
  assert.equal(requests, 1);
  assert.equal(packets.some(p => p.type === 'downloadChunk'), false);
  assert.equal(packets.some(p => p.type === 'downloadDone'), false);
});

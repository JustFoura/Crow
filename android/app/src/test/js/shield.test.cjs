const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const assets = path.resolve(__dirname, '../../main/assets/crow-tools');

function policy(enabled = true, httpsOnly = true) {
  const sandbox = { URL };
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'policy.js'), 'utf8'), sandbox);
  return sandbox.CrowShieldPolicy.create(['ads.example', 'tracker.example'], enabled, httpsOnly);
}

test('blocks subresources, subdomains, and trailing-dot bypasses', () => {
  const shield = policy();
  for (const type of ['script', 'image', 'xmlhttprequest', 'sub_frame']) {
    assert.equal(shield.decide({ url: 'https://sub.ads.example./pixel', type }).cancel, true);
  }
  assert.equal(shield.decide({ url: 'https://ads.example.evil.test/' }).cancel, undefined);
  assert.equal(shield.decide({ url: 'https://ads.example@captcha.example/' }).cancel, undefined);
  assert.equal(shield.decide({ url: 'https://captcha.example@ads.example/' }).cancel, true);
  assert.equal(shield.decide({ url: 'https://challenges.cloudflare.com/' }).cancel, undefined);
});

test('disabling tracker blocking does not disable transport protection', () => {
  const shield = policy(false, true);
  assert.equal(shield.decide({ url: 'https://ads.example/' }).cancel, undefined);
  assert.equal(shield.decide({ url: 'http://ads.example/file' }).redirectUrl, 'https://ads.example/file');
});

test('upgrades HTTP and WebSockets, with private protection independent of normal mode', () => {
  assert.equal(policy().decide({ url: 'ws://example.com/socket' }).redirectUrl, 'wss://example.com/socket');
  assert.equal(policy(true, false).decide({ url: 'http://example.com/', incognito: true }).redirectUrl, 'https://example.com/');
  assert.equal(policy(true, false).decide({ url: 'http://example.com/', incognito: false }).redirectUrl, undefined);
});

test('native policy must be ready before requests are allowed', () => {
  let beforeRequest, onMessage, onDisconnect;
  const posts = [];
  const port = {
    onMessage: { addListener(fn) { onMessage = fn; } },
    onDisconnect: { addListener(fn) { onDisconnect = fn; } },
    postMessage(message) { posts.push(message); },
  };
  const sandbox = { URL, setTimeout() {}, browser: {
    runtime: { connectNative() { return port; }, onMessage: { addListener() {} } },
    webRequest: { onBeforeRequest: { addListener(fn) { beforeRequest = fn; } } },
  } };
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'policy.js'), 'utf8'), sandbox);
  vm.runInNewContext(fs.readFileSync(path.join(assets, 'background.js'), 'utf8'), sandbox);
  assert.equal(beforeRequest({ url: 'https://example.com/' }).cancel, true);
  onMessage({ type: 'policy', domains: ['ads.example'], enabled: true, httpsOnly: true });
  assert.equal(posts[0].type, 'policyApplied');
  assert.equal(beforeRequest({ url: 'https://example.com/' }).cancel, undefined);
  assert.equal(beforeRequest({ url: 'https://ads.example/pixel' }).cancel, true);
  assert.equal(posts.at(-1).type, 'blocked');
  onDisconnect();
  assert.equal(beforeRequest({ url: 'https://example.com/' }).cancel, true);
});

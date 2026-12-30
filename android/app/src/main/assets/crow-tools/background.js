'use strict';

let policy = null;
let nativePort = null;

browser.webRequest.onBeforeRequest.addListener(request => {
  if (!policy) return { cancel: true };
  const decision = policy.decide(request);
  if (decision.cancel && nativePort) nativePort.postMessage({ type: 'blocked' });
  return decision;
}, { urls: ['<all_urls>'] }, ['blocking']);

function connectNative() {
  const port = browser.runtime.connectNative('crow_tools');
  nativePort = port;
  port.onMessage.addListener(message => {
    if (message.type !== 'policy' || !Array.isArray(message.domains)) return;
    policy = CrowShieldPolicy.create(message.domains, message.enabled === true, message.httpsOnly === true);
    port.postMessage({ type: 'policyApplied' });
  });
  port.onDisconnect.addListener(() => {
    if (nativePort !== port) return;
    policy = null;
    nativePort = null;
    setTimeout(connectNative, 1000);
  });
}

connectNative();

browser.runtime.onMessage.addListener((message, sender) => {
  if (message.type !== 'loadInspector' || sender.id !== browser.runtime.id || !sender.tab) return undefined;
  return browser.tabs.executeScript(sender.tab.id, { file: 'eruda.js', frameId: sender.frameId || 0 });
});

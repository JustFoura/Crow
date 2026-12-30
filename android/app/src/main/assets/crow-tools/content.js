'use strict';

(() => {
  if (window.top !== window) return;
  let cleanup = null;
  function connect() {
    if (cleanup) cleanup();
    const port = browser.runtime.connectNative('crow_tools');
    const transfer = CrowTransfer.create(packet => port.postMessage(packet), fetch, bytes => btoa(String.fromCharCode(...bytes)));
    let libraryReady = null;
    const tools = CrowContentTools.create(async () => {
      if (!libraryReady) libraryReady = browser.runtime.sendMessage({ type: 'loadInspector' }).catch(error => {
        libraryReady = null;
        throw error;
      });
      await libraryReady;
      if (document.readyState === 'loading') {
        await new Promise(resolve => document.addEventListener('DOMContentLoaded', resolve, { once: true }));
      }
    }, () => globalThis.eruda);
    port.onMessage.addListener(message => {
      if (message.type === 'inspector') {
        tools.inspector(message.enabled === true).catch(() => {
          try { port.postMessage({ type: 'inspectorError' }); } catch (_) {}
        });
      }
      transfer.receive(message);
    });
    let active = true;
    const close = () => {
      if (!active) return;
      active = false;
      transfer.dispose();
      tools.dispose();
      if (cleanup === close) cleanup = null;
      try { port.disconnect(); } catch (_) {}
    };
    cleanup = close;
    port.onDisconnect.addListener(close);
    port.postMessage({ type: 'ready' });
  }
  window.addEventListener('pagehide', () => { if (cleanup) cleanup(); });
  window.addEventListener('pageshow', event => { if (event.persisted) connect(); });
  connect();
})();

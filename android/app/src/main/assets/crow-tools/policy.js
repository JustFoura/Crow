'use strict';

globalThis.CrowShieldPolicy = {
  create(domains, enabled, httpsOnly) {
    const blocked = new Set(domains.map(domain => domain.toLowerCase().replace(/\.+$/, '')));
    return {
      decide(request) {
        let url;
        try { url = new URL(request.url); } catch (_) { return {}; }
        if (!['http:', 'https:', 'ws:', 'wss:'].includes(url.protocol)) return {};
        if (enabled) {
          let host = url.hostname.toLowerCase().replace(/\.+$/, '');
          while (host) {
            if (blocked.has(host)) return { cancel: true };
            const dot = host.indexOf('.');
            if (dot < 0) break;
            host = host.slice(dot + 1);
          }
        }
        if ((httpsOnly || request.incognito) && ['http:', 'ws:'].includes(url.protocol)) {
          url.protocol = url.protocol === 'http:' ? 'https:' : 'wss:';
          return { redirectUrl: url.href };
        }
        return {};
      },
    };
  },
};

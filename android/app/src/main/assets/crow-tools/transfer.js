'use strict';

globalThis.CrowTransfer = {
  create(send, fetcher, encode) {
    const jobs = new Map();
    function cancel(job) {
      job.cancelled = true;
      job.controller.abort();
      if (job.waiting) job.waiting.reject(new Error('Cancelled'));
    }
    async function start(message) {
      if (jobs.has(message.id) || jobs.size >= 4) return;
      const urls = Array.isArray(message.urls) ? message.urls.slice(0, 4) : [message.url];
      const mediaKind = ['image', 'video', 'audio'].includes(message.kind);
      if (!urls.length) return;
      const job = { controller: new AbortController(), waiting: null, seq: 0, cancelled: false };
      jobs.set(message.id, job);
      function request(type, fields) {
        const seq = job.seq++;
        return new Promise((resolve, reject) => {
          const timer = setTimeout(() => { job.waiting = null; reject(new Error('Transfer acknowledgement timed out')); }, 120000);
          const finish = callback => value => { clearTimeout(timer); job.waiting = null; callback(value); };
          job.waiting = { seq, resolve: finish(resolve), reject: finish(reject) };
          try { send({ type, id: message.id, seq, ...fields }); }
          catch (error) { job.waiting.reject(error); }
        });
      }
      let reader;
      try {
        let response = null;
        for (const candidate of urls) {
          let url;
          try { url = new URL(candidate); } catch (_) { continue; }
          if (!['http:', 'https:', 'blob:'].includes(url.protocol)) continue;
          let attempt;
          try {
            attempt = await fetcher(candidate, {
              credentials: 'include', redirect: 'follow', referrerPolicy: 'strict-origin-when-cross-origin', signal: job.controller.signal,
            });
          } catch (error) {
            if (job.controller.signal.aborted) throw error;
            continue;
          }
          const mime = (attempt.headers.get('content-type') || '').split(';', 1)[0].trim().toLowerCase();
          const incompatibleType = mediaKind && (
            ['text/html', 'application/xhtml+xml'].includes(mime) ||
            (message.kind === 'video' && (mime.startsWith('image/') || mime.startsWith('audio/'))) ||
            (message.kind === 'image' && (mime.startsWith('video/') || mime.startsWith('audio/'))) ||
            (message.kind === 'audio' && (mime.startsWith('image/') || mime.startsWith('video/')))
          );
          if (!attempt.ok || incompatibleType) {
            if (attempt.body) await attempt.body.cancel().catch(() => {});
            continue;
          }
          response = attempt;
          break;
        }
        if (!response) throw new Error('No media candidate returned a downloadable response');
        await request('downloadMeta', {
          url: response.url || urls[0],
          mime: response.headers.get('content-type') || 'application/octet-stream',
          disposition: (response.headers.get('content-disposition') || '').slice(0, 4096),
        });
        let total = 0;
        if (response.body) {
          reader = response.body.getReader();
          while (true) {
            const { done, value } = await reader.read();
            if (done) break;
            for (let offset = 0; offset < value.length; offset += 32768) {
              const chunk = value.subarray(offset, Math.min(offset + 32768, value.length));
              await request('downloadChunk', { offset: total, data: encode(chunk) });
              total += chunk.length;
            }
          }
        }
        await request('downloadDone', { total });
      } catch (_) {
        job.controller.abort();
        if (!job.cancelled) {
          try { send({ type: 'downloadError', id: message.id }); } catch (_) {}
        }
      } finally {
        if (job.waiting) job.waiting.reject(new Error('Transfer ended'));
        if (reader) reader.releaseLock();
        jobs.delete(message.id);
      }
    }
    return {
      receive(message) {
        if (!message || typeof message.id !== 'string' || message.id.length > 128) return;
        if (message.type === 'download') return start(message);
        const job = jobs.get(message.id);
        if (!job) return;
        if (message.type === 'cancel') cancel(job);
        if (message.type === 'ack' && job.waiting && message.seq === job.waiting.seq) {
          if (message.error) job.waiting.reject(new Error('Native transfer rejected'));
          else job.waiting.resolve();
        }
      },
      dispose() { for (const job of jobs.values()) cancel(job); },
    };
  },
};

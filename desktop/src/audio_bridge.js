(() => {
  if (window.__crowAudioBridge) {
    try { window.__crowAudioBridge.report(); } catch (error) {}
    return;
  }
  let muted = window.__crowTabMuted === true;
  let lastReport = "";
  let reportQueued = false;
  const forcedMedia = new Set();
  const mediaSiteMuted = new WeakMap();
  const mediaDesc = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "muted");
  const nativePlay = HTMLMediaElement.prototype.play;

  function sendReport(serialized) {
    const report = window.__crowAudioReport;
    if (typeof report === "function") {
      try { report(serialized); } catch (error) {}
    }
  }

  function deepMedia(root) {
    const found = [];
    if (!root || !root.querySelectorAll) return found;
    const visit = (scope) => {
      for (const el of scope.querySelectorAll("audio,video")) found.push(el);
      for (const el of scope.querySelectorAll("*")) {
        if (el.shadowRoot) visit(el.shadowRoot);
      }
    };
    visit(root);
    return found;
  }

  function ensureElementMuted(el) {
    if (!mediaDesc || !mediaDesc.get || !mediaDesc.set) return;
    if (!mediaSiteMuted.has(el)) mediaSiteMuted.set(el, mediaDesc.get.call(el));
    forcedMedia.add(el);
    if (!mediaDesc.get.call(el)) mediaDesc.set.call(el, true);
  }

  function restoreElement(el) {
    if (!mediaDesc || !mediaDesc.set) return;
    if (mediaSiteMuted.has(el)) {
      const value = mediaSiteMuted.get(el);
      mediaSiteMuted.delete(el);
      mediaDesc.set.call(el, value);
    }
  }

  if (mediaDesc && mediaDesc.get && mediaDesc.set) {
    Object.defineProperty(HTMLMediaElement.prototype, "muted", {
      configurable: true,
      enumerable: mediaDesc.enumerable,
      get() {
        if (mediaSiteMuted.has(this)) return mediaSiteMuted.get(this);
        return mediaDesc.get.call(this);
      },
      set(value) {
        const wanted = Boolean(value);
        if (muted || mediaSiteMuted.has(this)) {
          mediaSiteMuted.set(this, wanted);
          mediaDesc.set.call(this, true);
        } else {
          mediaDesc.set.call(this, wanted);
        }
      },
    });
  }
  if (nativePlay) {
    HTMLMediaElement.prototype.play = function () {
      if (muted) ensureElementMuted(this);
      return nativePlay.apply(this, arguments);
    };
  }

  function mediaIsAudible(el) {
    if (el.paused || el.ended) return false;
    if (el.readyState < 2) return false;
    if (el.volume === 0) return false;
    if (el.muted) return false;
    if (el.tagName === "VIDEO") {
      const hasAudio = el.mozHasAudio === true ||
        (typeof el.webkitAudioDecodedByteCount === "number" && el.webkitAudioDecodedByteCount > 0) ||
        (el.audioTracks && el.audioTracks.length > 0);
      if (!hasAudio) return false;
    }
    return true;
  }

  function onMediaEvent(event) {
    const el = event.target;
    if (!el || !el.tagName) return;
    const tag = el.tagName;
    if (tag !== "AUDIO" && tag !== "VIDEO") return;
    if (muted) ensureElementMuted(el);
    scheduleReport();
  }
  const MEDIA_EVENTS = [
    "play", "playing", "pause", "ended", "emptied", "volumechange",
    "loadedmetadata", "durationchange", "canplay", "timeupdate", "progress",
    "waiting", "stalled", "suspend", "error",
  ];
  for (const type of MEDIA_EVENTS) {
    document.addEventListener(type, onMediaEvent, true);
  }

  // Web Audio: track contexts and started source nodes so a running context
  // that is producing audio shows the indicator. Muting suspends the context.
  const NativeAudioContext = window.AudioContext || window.webkitAudioContext;
  const audioContexts = new Set();
  const audioInfo = new WeakMap();
  let nativeResume = null;
  let nativeSuspend = null;

  function contextIsAudible(ctx) {
    const info = audioInfo.get(ctx);
    if (!info || info.sources <= 0) return false;
    if (ctx.state === "running") return true;
    return muted && (info.wasRunning || info.pendingResume);
  }

  function registerContext(ctx) {
    if (audioContexts.has(ctx)) return;
    audioContexts.add(ctx);
    const info = { sources: 0, wasRunning: false, pendingResume: false };
    audioInfo.set(ctx, info);
    if (muted && ctx.state === "running") {
      info.wasRunning = true;
      if (nativeSuspend) nativeSuspend.call(ctx).catch(() => {});
    }
    scheduleReport();
  }

  if (NativeAudioContext) {
    nativeResume = NativeAudioContext.prototype.resume;
    nativeSuspend = NativeAudioContext.prototype.suspend;
    const nativeClose = NativeAudioContext.prototype.close;
    const nativeCreateMediaStreamSource = NativeAudioContext.prototype.createMediaStreamSource;
    const WrappedAudioContext = function (...args) {
      const ctx = new NativeAudioContext(...args);
      registerContext(ctx);
      return ctx;
    };
    WrappedAudioContext.prototype = NativeAudioContext.prototype;
    Object.setPrototypeOf(WrappedAudioContext, NativeAudioContext);
    window.AudioContext = WrappedAudioContext;
    if (window.webkitAudioContext) window.webkitAudioContext = WrappedAudioContext;

    if (nativeResume && nativeSuspend) {
      NativeAudioContext.prototype.resume = function () {
        if (muted) {
          const info = audioInfo.get(this);
          if (info) info.pendingResume = true;
          scheduleReport();
          return Promise.resolve();
        }
        return nativeResume.apply(this, arguments);
      };
      NativeAudioContext.prototype.suspend = function () {
        const info = audioInfo.get(this);
        if (info) info.pendingResume = false;
        return nativeSuspend.apply(this, arguments);
      };
    }
    if (nativeClose) {
      NativeAudioContext.prototype.close = function () {
        const info = audioInfo.get(this);
        if (info && audioContexts.delete(this)) scheduleReport();
        return nativeClose.apply(this, arguments);
      };
    }
    if (nativeCreateMediaStreamSource) {
      NativeAudioContext.prototype.createMediaStreamSource = function (stream) {
        const node = nativeCreateMediaStreamSource.apply(this, arguments);
        const info = audioInfo.get(this);
        if (info) {
          info.sources += 1;
          let released = false;
          const release = () => {
            if (released) return;
            released = true;
            info.sources = Math.max(0, info.sources - 1);
            scheduleReport();
          };
          const tracks = stream && stream.getAudioTracks ? stream.getAudioTracks() : [];
          for (const track of tracks) track.addEventListener("ended", release, { once: true });
          if (tracks.length === 0) release();
          scheduleReport();
        }
        return node;
      };
    }
  }

  const scheduledProto = window.AudioScheduledSourceNode && window.AudioScheduledSourceNode.prototype;
  if (scheduledProto && scheduledProto.start) {
    const nativeStart = scheduledProto.start;
    scheduledProto.start = function () {
      const info = this.context ? audioInfo.get(this.context) : null;
      if (info && !this.__crowCounted) {
        this.__crowCounted = true;
        info.sources += 1;
        this.addEventListener("ended", () => {
          info.sources = Math.max(0, info.sources - 1);
          scheduleReport();
        }, { once: true });
        scheduleReport();
      }
      return nativeStart.apply(this, arguments);
    };
  }

  function isAudible() {
    for (const el of document.querySelectorAll("audio,video")) {
      if (mediaIsAudible(el)) return true;
    }
    for (const ctx of audioContexts) {
      if (contextIsAudible(ctx)) return true;
    }
    return false;
  }

  function reportNow(force) {
    const serialized = JSON.stringify({ audible: isAudible(), muted });
    if (!force && serialized === lastReport) return;
    lastReport = serialized;
    sendReport(serialized);
  }

  function scheduleReport() {
    if (reportQueued) return;
    reportQueued = true;
    Promise.resolve().then(() => {
      reportQueued = false;
      reportNow(false);
    });
  }

  function setMuted(next) {
    next = Boolean(next);
    if (next === muted) {
      reportNow(true);
      return;
    }
    muted = next;
    window.__crowTabMuted = muted;
    if (muted) {
      for (const el of deepMedia(document)) ensureElementMuted(el);
      for (const ctx of audioContexts) {
        const info = audioInfo.get(ctx);
        if (!info) continue;
        if (ctx.state === "running") {
          info.wasRunning = true;
          if (nativeSuspend) nativeSuspend.call(ctx).catch(() => {});
        }
      }
    } else {
      for (const el of forcedMedia) restoreElement(el);
      forcedMedia.clear();
      for (const ctx of audioContexts) {
        const info = audioInfo.get(ctx);
        if (!info) continue;
        const shouldResume = info.wasRunning || info.pendingResume;
        info.wasRunning = false;
        info.pendingResume = false;
        if (shouldResume && nativeResume) nativeResume.call(ctx).catch(() => {});
      }
    }
    reportNow(true);
  }

  window.__crowAudioBridge = {
    setMuted,
    state: () => ({ audible: isAudible(), muted }),
    report: () => reportNow(true),
  };
  setInterval(() => {
    if (muted) {
      for (const el of document.querySelectorAll("audio,video")) ensureElementMuted(el);
    }
    scheduleReport();
  }, 1500);
  reportNow(true);
})();

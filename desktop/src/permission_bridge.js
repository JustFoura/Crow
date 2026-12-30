(() => {
  if (window.__crowPermissionBridge) return;

  let nextId = 1;
  const pending = new Map();

  function requestPermission(kind) {
    return new Promise((resolve) => {
      const report = window.__crowPermissionRequest;
      if (typeof report !== "function") {
        resolve(false);
        return;
      }
      const id = nextId++;
      const timer = setTimeout(() => {
        if (pending.delete(id)) resolve(false);
      }, 120000);
      pending.set(id, (granted) => {
        clearTimeout(timer);
        resolve(Boolean(granted));
      });
      try {
        report(JSON.stringify({ id, kind, origin: window.location.origin || "" }));
      } catch (_) {
        clearTimeout(timer);
        pending.delete(id);
        resolve(false);
      }
    });
  }

  window.__crowPermissionBridge = {
    resolve(id, granted) {
      const cb = pending.get(id);
      if (cb) {
        pending.delete(id);
        cb(Boolean(granted));
      }
    },
  };

  // Camera & Microphone: navigator.mediaDevices.getUserMedia
  if (navigator.mediaDevices && typeof navigator.mediaDevices.getUserMedia === "function") {
    const nativeGUM = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async function (constraints) {
      const wantVideo = Boolean(constraints && constraints.video);
      const wantAudio = Boolean(constraints && constraints.audio);
      if (wantVideo) {
        const ok = await requestPermission("camera");
        if (!ok) {
          throw new DOMException("Camera access was denied.", "NotAllowedError");
        }
      }
      if (wantAudio) {
        const ok = await requestPermission("microphone");
        if (!ok) {
          throw new DOMException("Microphone access was denied.", "NotAllowedError");
        }
      }
      return nativeGUM(constraints);
    };
  }

  // Geolocation: getCurrentPosition & watchPosition
  if (navigator.geolocation) {
    const geo = navigator.geolocation;
    if (typeof geo.getCurrentPosition === "function") {
      const nativeGet = geo.getCurrentPosition.bind(geo);
      geo.getCurrentPosition = function (success, error, options) {
        requestPermission("location").then((ok) => {
          if (ok) {
            nativeGet(success, error, options);
          } else if (typeof error === "function") {
            error({ code: 1, message: "Location access was denied.", PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 });
          }
        });
      };
    }
    if (typeof geo.watchPosition === "function") {
      const nativeWatch = geo.watchPosition.bind(geo);
      let nextWatchId = 1;
      geo.watchPosition = function (success, error, options) {
        const fakeId = nextWatchId++;
        requestPermission("location").then((ok) => {
          if (ok) {
            nativeWatch(success, error, options);
          } else if (typeof error === "function") {
            error({ code: 1, message: "Location access was denied.", PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 });
          }
        });
        return fakeId;
      };
    }
  }

  // Notifications: Notification.requestPermission
  if (typeof window.Notification === "function" && typeof window.Notification.requestPermission === "function") {
    const nativeNotif = window.Notification.requestPermission.bind(window.Notification);
    window.Notification.requestPermission = function (callback) {
      const promise = requestPermission("notifications").then((ok) => {
        if (!ok) return "denied";
        try {
          return nativeNotif();
        } catch (_) {
          return "granted";
        }
      });
      if (typeof callback === "function") {
        promise.then(callback);
      }
      return promise;
    };
  }

  // Clipboard reads: navigator.clipboard.read & readText
  if (navigator.clipboard) {
    if (typeof navigator.clipboard.readText === "function") {
      const nativeReadText = navigator.clipboard.readText.bind(navigator.clipboard);
      navigator.clipboard.readText = async function () {
        const ok = await requestPermission("clipboard");
        if (!ok) {
          throw new DOMException("Clipboard read was denied.", "NotAllowedError");
        }
        return nativeReadText();
      };
    }
    if (typeof navigator.clipboard.read === "function") {
      const nativeRead = navigator.clipboard.read.bind(navigator.clipboard);
      navigator.clipboard.read = async function () {
        const ok = await requestPermission("clipboard");
        if (!ok) {
          throw new DOMException("Clipboard read was denied.", "NotAllowedError");
        }
        return nativeRead();
      };
    }
  }
})();

'use strict';

globalThis.CrowContentTools = {
  create(loadInspector, getInspector) {
    let generation = 0;
    let initialized = false;
    let disposed = false;
    return {
      async inspector(enabled) {
        const current = ++generation;
        if (!enabled) {
          if (initialized) getInspector().destroy();
          initialized = false;
          return;
        }
        await loadInspector();
        if (disposed || current !== generation) return;
        const inspector = getInspector();
        if (!inspector) throw new Error('Inspector did not load');
        if (!initialized) { inspector.init(); initialized = true; }
        inspector.show();
      },
      dispose() {
        disposed = true;
        generation++;
        if (initialized) getInspector().destroy();
        initialized = false;
      },
    };
  },
};

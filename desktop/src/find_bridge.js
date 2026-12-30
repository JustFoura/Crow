(() => {
  if (window.__crowFind) return;

  const STYLE_ID = "__crow_find_style";
  let ranges = [];
  let activeIndex = -1;
  let lastQuery = "";

  function ensureStyle() {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = [
      "::highlight(crow-find-all) { background-color: rgba(250, 204, 21, 0.38); color: inherit; }",
      "::highlight(crow-find-active) { background-color: #3B82F6; color: #FFFFFF; }",
    ].join("\n");
    (document.head || document.documentElement).appendChild(style);
  }

  function isVisibleElement(el) {
    if (!el || el.nodeType !== Node.ELEMENT_NODE) return false;
    const tag = el.tagName;
    if (
      tag === "SCRIPT" ||
      tag === "STYLE" ||
      tag === "NOSCRIPT" ||
      tag === "TEMPLATE" ||
      tag === "IFRAME" ||
      tag === "SVG"
    ) {
      return false;
    }
    const style = window.getComputedStyle(el);
    if (!style || style.display === "none" || style.visibility === "hidden") {
      return false;
    }
    return true;
  }

  function collectRanges(query) {
    const found = [];
    if (!query || !document.body) return found;
    const needle = query.toLowerCase();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        if (!node.nodeValue || !node.nodeValue.trim()) {
          return NodeFilter.FILTER_REJECT;
        }
        if (!isVisibleElement(node.parentElement)) {
          return NodeFilter.FILTER_REJECT;
        }
        return NodeFilter.FILTER_ACCEPT;
      },
    });
    let node;
    while ((node = walker.nextNode())) {
      const hay = node.nodeValue.toLowerCase();
      let start = 0;
      while (true) {
        const idx = hay.indexOf(needle, start);
        if (idx === -1) break;
        const range = document.createRange();
        range.setStart(node, idx);
        range.setEnd(node, idx + needle.length);
        const rect = range.getBoundingClientRect();
        if (rect.width > 0 || rect.height > 0) {
          found.push(range);
          if (found.length >= 2000) return found;
        }
        start = idx + needle.length;
      }
    }
    return found;
  }

  function applyHighlights() {
    if (!window.CSS || !CSS.highlights || typeof Highlight === "undefined") {
      return;
    }
    ensureStyle();
    if (ranges.length === 0) {
      CSS.highlights.delete("crow-find-all");
      CSS.highlights.delete("crow-find-active");
      return;
    }
    CSS.highlights.set("crow-find-all", new Highlight(...ranges));
    if (activeIndex >= 0 && activeIndex < ranges.length) {
      CSS.highlights.set("crow-find-active", new Highlight(ranges[activeIndex]));
    } else {
      CSS.highlights.delete("crow-find-active");
    }
  }

  function scrollActiveIntoView() {
    if (activeIndex < 0 || activeIndex >= ranges.length) return;
    const range = ranges[activeIndex];
    const rect = range.getBoundingClientRect();
    const inView =
      rect.top >= 40 &&
      rect.bottom <= (window.innerHeight || document.documentElement.clientHeight) - 40;
    if (!inView) {
      const targetY = window.scrollY + rect.top - (window.innerHeight || 600) * 0.4;
      window.scrollTo({
        top: Math.max(0, targetY),
        behavior: "smooth",
      });
    }
  }

  function clear() {
    ranges = [];
    activeIndex = -1;
    lastQuery = "";
    if (window.CSS && CSS.highlights) {
      CSS.highlights.delete("crow-find-all");
      CSS.highlights.delete("crow-find-active");
    }
    return { total: 0, active: 0 };
  }

  function search(query) {
    query = typeof query === "string" ? query : "";
    if (!query) {
      return clear();
    }
    lastQuery = query;
    ranges = collectRanges(query);
    if (ranges.length === 0) {
      activeIndex = -1;
      applyHighlights();
      return { total: 0, active: 0 };
    }
    activeIndex = 0;
    applyHighlights();
    scrollActiveIntoView();
    return { total: ranges.length, active: activeIndex + 1 };
  }

  function step(delta) {
    if (!lastQuery) return { total: 0, active: 0 };
    if (ranges.length === 0) {
      return search(lastQuery);
    }
    const dir = delta < 0 ? -1 : 1;
    activeIndex = (activeIndex + dir + ranges.length) % ranges.length;
    applyHighlights();
    scrollActiveIntoView();
    return { total: ranges.length, active: activeIndex + 1 };
  }

  window.__crowFind = { search, step, clear };
})();

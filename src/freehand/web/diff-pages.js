// Keep review controls and comments bound to the patch's original lines, even when a split view pairs two lines.
"use strict";
const diffPages = (() => {
  const size = 240;
  const positions = new WeakMap();
  const tr = (en, zh) => document.documentElement.lang === "zh-CN" ? zh : en;

  function remember(pane) {
    const saved = new Map();
    for (const block of pane.querySelectorAll(".d-file")) {
      const state = positions.get(block);
      if (state) saved.set(block.dataset.path, state);
    }
    return saved;
  }

  function mount(container, patch, { split = false, path = "", saved } = {}) {
    const files = diffModel(patch, split, path);
    container.innerHTML = diffMarkup(files, size);
    container.querySelectorAll(".d-file").forEach((block, i) => {
      const file = files[i];
      if (file.rows.length > size) attach(block, file, saved?.get(file.path));
    });
  }

  function attach(block, file, saved) {
    const content = block.querySelector(".d-body");
    const bar = el("div", "d-pager");
    const field = el("input", "wb-filter");
    field.type = "search";
    field.maxLength = 256;
    field.placeholder = tr("Find in diff", "查找差异");
    field.setAttribute("aria-label", field.placeholder);
    field.spellcheck = false;
    field.value = saved?.query || "";
    const count = el("span", "d-count");
    count.setAttribute("role", "status");
    const previous = el("button", "btn", "‹"), next = el("button", "btn", "›");
    previous.type = next.type = "button";
    bar.append(field, count, previous, next);
    content.before(bar);

    const rows = file.rows;
    const last = Math.floor((rows.length - 1) / size);
    let page = 0, hits = [], active = -1;
    if (saved) {
      const anchor = rows.findIndex((pair) => pair.some((cell) => cell?.index === saved.source));
      page = Math.max(0, Math.floor(anchor / size));
    }

    function draw(reveal) {
      const hit = hits[active];
      if (hit) page = Math.floor(hit.row / size);
      const start = page * size, end = Math.min(rows.length, start + size);
      const searching = !!field.value;
      count.textContent = searching ? (active + 1) + " / " + hits.length
        : (start + 1) + "–" + end + " / " + rows.length;
      previous.disabled = searching ? hits.length < 2 : !page;
      next.disabled = searching ? hits.length < 2 : page === last;
      previous.title = searching ? tr("Previous match", "上一处匹配") : tr("Previous page", "上一页");
      next.title = searching ? tr("Next match", "下一处匹配") : tr("Next page", "下一页");
      previous.setAttribute("aria-label", previous.title);
      next.setAttribute("aria-label", next.title);
      const source = hit?.source ?? (rows[start][0] || rows[start][1]).index;
      positions.set(block, { source, query: field.value });
      if (reveal || saved) content.innerHTML = diffRows(file, start, end, hit?.source);
      if (!reveal) return;
      const match = content.querySelector(".d-match");
      if (match) match.scrollIntoView({ block: "center", inline: "nearest" });
      else if (!searching) block.scrollIntoView({ block: "start", inline: "nearest" });
    }

    function search(reveal) {
      hits = [];
      const needle = field.value.toLowerCase();
      if (needle) {
        rows.forEach((pair, row) => {
          pair.forEach((cell, column) => {
            if (!cell || (column && pair[0] === cell)) return;
            const text = cell.num ? cell.line.slice(1) : cell.line;
            if (text.toLowerCase().includes(needle)) hits.push({ row, source: cell.index });
          });
        });
      }
      active = hits.length ? 0 : -1;
      if (hits.length && !reveal && saved) active = Math.max(0, hits.findIndex((h) => h.source === saved.source));
      draw(reveal);
    }

    function move(by) {
      if (field.value) {
        if (!hits.length) return;
        active = (active + by + hits.length) % hits.length;
      } else {
        page = Math.min(last, Math.max(0, page + by));
      }
      draw(true);
    }

    field.addEventListener("input", () => search(true));
    field.addEventListener("keydown", (event) => {
      if (event.isComposing || event.key !== "Enter") return;
      event.preventDefault();
      event.stopPropagation();
      move(event.shiftKey ? -1 : 1);
    });
    previous.addEventListener("click", () => move(-1));
    next.addEventListener("click", () => move(1));
    search(false);
  }
  return { remember, mount };
})();

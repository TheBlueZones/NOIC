// The Git snapshot belongs to one checkout. Only the query and page survive a refresh, never checked files.
"use strict";
function buildGitReview({ button, tr, select, textBox, row, danger }) {
  const perPage = 60;
  const conflict = (file) => file.index === "U" || file.worktree === "U"
    || ["AA", "DD"].includes(file.index + file.worktree);
  const staged = (file) => ![" ", "?"].includes(file.index) && !conflict(file);
  const working = (file) => file.worktree !== " ";
  const discardable = (file) => working(file) && file.worktree !== "?" && !conflict(file);
  const filename = (file) => file.from ? file.from + " → " + file.path : file.path;

  function pages({ items, state, label, name, list, render, scopes, refresh }) {
    const search = textBox(state.query, "search", label);
    search.className = "wb-filter";
    search.setAttribute("aria-label", label);
    search.maxLength = 512;
    const filter = row(search);
    filter.classList.add("git-filter");
    const count = el("span", "git-count");
    count.setAttribute("role", "status");
    const pager = el("div", "git-pager");
    const previous = button(tr("Previous", "上一页"), () => draw(-1));
    const next = button(tr("Next", "下一页"), () => draw(1));
    const index = items.map((item) => name(item).toLowerCase());
    let matches = items;
    function draw(move = 0) {
      const end = Math.max(0, Math.ceil(matches.length / perPage) - 1);
      state.page = Math.min(end, Math.max(0, (state.page || 0) + move));
      const start = state.page * perPage;
      const page = matches.slice(start, start + perPage);
      list.replaceChildren(...page.map(render));
      if (!page.length) list.append(el("p", "lede", tr("No matches", "没有匹配结果")));
      list.scrollTop = 0;
      count.textContent = end ? (start + 1) + "–" + (start + page.length) + " / " + matches.length
        : matches.length + " / " + items.length;
      pager.replaceChildren();
      if (state.page > 0) pager.append(previous);
      pager.append(count);
      if (state.page < end) pager.append(next);
      refresh?.(matches, page);
    }
    const apply = (reset) => {
      state.query = search.value;
      if (reset) state.page = 0;
      const query = state.query.trim().toLowerCase();
      const include = scopes?.find(([key]) => key === state.scope)?.[2];
      matches = items.filter((item, i) => (!include || include(item)) && (!query || index[i].includes(query)));
      draw();
    };
    if (scopes) {
      const scope = select(scopes.map(([id, name]) => [id, name]), state.scope || "all", (value) => {
        state.scope = value;
        apply(true);
      });
      scope.setAttribute("aria-label", tr("Filter by status", "按文件状态筛选"));
      filter.append(scope);
    }
    search.addEventListener("input", () => apply(true));
    filter.append(pager);
    apply(false);
    return filter;
  }

  function confirmation(lines, danger = false) {
    const extra = el("pre", "git-confirm-files", lines.join("\n"));
    extra.tabIndex = 0;
    return { extra, danger, scoped: true };
  }

  function changes({ data, list, selection, state, show, reset, op }) {
    const chosen = new Set();
    let visible = [];
    const choose = button("", () => {
      const all = chosen.size === visible.length;
      chosen.clear();
      if (!all) for (const file of visible) chosen.add(file);
      for (const checkbox of list.querySelectorAll("input")) checkbox.checked = !all;
      controls();
    });
    function controls() {
      choose.textContent = chosen.size && chosen.size === visible.length
        ? tr("Clear selection", "取消全选") : tr("Select all matches", "全选匹配项");
      choose.hidden = !visible.length;
      selection.hidden = !chosen.size;
      selection.replaceChildren();
      if (!chosen.size) return;
      selection.append(el("span", "git-count", tr(chosen.size + " selected", "已选 " + chosen.size + " 项")));
      for (const [action, title, eligible] of [
        ["stage", tr("Stage selected", "暂存所选"), working],
        ["unstage", tr("Unstage", "取消暂存"), staged],
        ["discard", tr("Discard unstaged…", "丢弃未暂存修改…"), discardable],
      ]) {
        const paths = [...chosen].filter(eligible).map((f) => f.path);
        const discard = action === "discard";
        const item = button(title, async () => {
          if (!paths.length) return;
          if (discard && !await confirmDialog(tr("Discard unstaged changes?", "丢弃未暂存修改？"),
            tr(`Restore ${paths.length} files from the index? This cannot be undone.`,
              `将以下 ${paths.length} 个文件恢复至暂存版本。此操作无法撤销。`),
            tr("Discard", "丢弃"), confirmation([data.branch || "HEAD", "", ...paths], true))) return;
          await op(action, { paths, confirm: discard });
        }, discard ? "danger" : "");
        item.disabled = !paths.length;
        item.title = title + " (" + paths.length + ")";
        selection.append(item);
      }
    }
    function render(file) {
      const check = el("input");
      check.type = "checkbox";
      check.checked = chosen.has(file);
      check.setAttribute("aria-label", tr("Select ", "选择 ") + file.path);
      check.addEventListener("change", () => {
        if (check.checked) chosen.add(file); else chosen.delete(file);
        controls();
      });
      const name = button("", () => show(file), "file-name");
      name.title = filename(file);
      const code = (file.index + file.worktree).trim() || "M";
      const status = conflict(file) ? "conflict" : code[0] === "?" ? "U" : code[0];
      name.replaceChildren(el("span", "git-st st-" + status, code), el("span", "git-path", name.title));
      const line = row(check, name);
      line.dataset.path = file.path;
      if (staged(file)) line.append(button(tr("Staged", "已暂存"), () => show(file, true)));
      return line;
    }
    const scopes = [["all", tr("All changes", "全部改动")], ["working", tr("Unstaged", "未暂存"), working],
      ["staged", tr("Staged", "已暂存"), staged], ["new", tr("Untracked", "未跟踪"), (f) => f.index === "?"],
      ["conflict", tr("Conflicts", "冲突"), conflict]];
    const filter = pages({ items: data.files, state, label: tr("Filter files", "筛选文件路径"),
      name: filename, list, render, scopes, refresh(matches, page) {
        visible = matches;
        if (chosen.size) {
          const keep = new Set(matches);
          for (const file of chosen) if (!keep.has(file)) chosen.delete(file);
        }
        controls();
        reset(page);
      } });
    filter.insertBefore(choose, filter.lastChild);
    return filter;
  }

  function branches({ data, state, op }) {
    const list = el("div", "git-files git-branches");
    function render(branch) {
      const name = el("code", "file-name", branch);
      name.title = branch;
      if (branch === data.branch) return row(name, el("span", "git-count", tr("Current", "当前分支")));
      return row(name, button(tr("Switch", "切换"), () => op("switch", { branch })),
        button(tr("Delete…", "删除…"), async () => {
          if (await danger(tr("Delete merged branch?", "删除已合并分支？"), branch, tr("Delete", "删除")))
            await op("branch-delete", { branch, confirm: true });
        }), button(tr("Merge…", "合并…"), async () => {
          const target = branch + " → " + data.branch;
          if (await danger(tr("Merge branch?", "合并分支？"), target, tr("Merge", "合并")))
            await op("merge", { branch });
        }));
    }
    const filter = pages({ items: data.branches, state, label: tr("Filter local branches", "筛选本地分支"),
      name: (name) => name, list, render });
    return [filter, list];
  }
  return { changes, branches, staged, conflict, filename, confirmation };
}

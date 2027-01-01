const byId = id => document.getElementById(id);
const menu = byId("menu");
menu.onclick = () => {
  const open = byId("chapters").classList.toggle("open");
  menu.setAttribute("aria-expanded", String(open));
};
const search = byId("search");
function filter() {
  const q = search.value.toLowerCase().trim();
  const hits = byId("hits");
  hits.replaceChildren();
  byId("list").hidden = !!q;
  if (!q) return;
  const terms = q.split(/\s+/);
  const matches = chapters.filter(row => terms.every(t => row.slice(1).join(" ").toLowerCase().includes(t)));
  const score = row => Number(row[2].toLowerCase().includes(q));
  matches.sort((a,b) => score(b) - score(a));
  for (const [url, page, title] of matches) {
    const a = document.createElement("a");
    a.href = url;
    a.textContent = page === title ? title : page + " · " + title;
    a.onclick = () => { if (byId("chapters").classList.contains("open")) menu.click(); };
    hits.append(a);
  }
  if (!matches.length) hits.textContent = "No results. Try a shorter word.";
}
search.oninput = filter;
search.onkeydown = e => {
  if (e.key === "Enter") byId("hits").querySelector("a")?.click();
  if (e.key === "Escape") { search.value = ""; filter(); }
};
filter();
if (byId("demo")) {
  const lines = document.querySelector(".lines");
  const original = lines.innerHTML;
  const mode = document.querySelector(".status strong");
  byId("demo").hidden = false;
  byId("hint").textContent = "Select a key to see what it does.";
  for (const button of document.querySelectorAll("[data-key]")) {
    button.onclick = () => {
      const key = button.dataset.key;
      mode.textContent = {i:"INSERT", esc:"NORMAL", buffers:"BUFFERS"}[key];
      lines.innerHTML = key === "buffers" ? "<b>Open buffers</b><br>▶ shopping.md<br>  recipes.md" :
        key === "i" ? original.replace("<mark>C</mark>", "<mark>▏</mark>C") : original;
      byId("hint").textContent = {
        i:"Insert mode lets you type before the cursor.",
        esc:"Normal mode lets you move and run commands.",
        buffers:"Pick another document without closing this one."
      }[key];
    };
  }
}

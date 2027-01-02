"""Render the handbook from GitHub Markdown. Run from the repository root."""
import html
import json
import re
import shutil
import subprocess
from pathlib import Path
from string import Template

docs = Path("docs")
site = docs / "site"
out = Path("_site")
out.mkdir(exist_ok=True)
repo = "https://github.com/dme86/vimacs"
groups = {
    "Start here": ["index", "install", "first-file"],
    "Everyday editing": ["editing", "files", "markdown", "org", "code", "servers", "terminal", "plugins"],
    "Plugin development": ["api", "lua-api"],
    "Reference": ["keys", "development", "releases"],
}
names = [name for group in groups.values() for name in group]
pages = {name: (docs / (name + ".md")).read_text() for name in names}
titles = {name: text.splitlines()[0].removeprefix("# ") for name, text in pages.items()}
template = Template((site / "page.html").read_text())
search = []
rendered = {}


def plain(fragment):
    return html.unescape(re.sub(r"<[^>]*>", "", fragment)).strip()


def link(name, current):
    active = ' aria-current="page"' if name == current else ""
    return f'<a href="{name}.html"{active}>{html.escape(titles[name])}</a>'


def permalink(match):
    level, anchor, title = match.groups()
    # Avoid nesting links when a Markdown heading already contains one.
    if "<a " in title:
        content = f'{title} <a class="permalink" href="#{anchor}" aria-label="Link to section">#</a>'
    else:
        content = f'<a class="permalink" href="#{anchor}">{title}<span aria-hidden="true"> #</span></a>'
    return f'<h{level} id="{anchor}">{content}</h{level}>'


for i, (name, text) in enumerate(pages.items()):
    body = subprocess.check_output(
        ["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none"],
        input=text, text=True,
    )
    body = re.sub(r'href="([\w-]+)\.md(?=["#])', r'href="\1.html', body)
    body = body.replace('href="../', f'href="{repo}/blob/main/')
    body = body.replace("<table>", '<div class="scroll"><table>').replace("</table>", "</table></div>")
    sections = re.split(r'(?=<h[123] )', body)
    toc = []
    for section in sections:
        header = re.match(r'<h([123]) id="([^"]+)">(.*?)</h[123]>', section)
        if not header:
            continue
        level, anchor, title = header.groups()
        if level == "2":
            toc.append(f'<a href="#{anchor}">{html.escape(plain(title))}</a>')
        search.append([name + ".html#" + anchor, titles[name], plain(title),
                       " ".join(plain(section).split())])
    # Add links after indexing to keep the visual marker out of search and navigation.
    body = re.sub(r'<h([2-6]) id="([^"]+)">(.*?)</h\1>', permalink, body, flags=re.S)
    nav = "".join(f"<h3>{group}</h3>" + "".join(link(n, name) for n in items)
                  for group, items in groups.items())
    if name == "index":
        intro, rest = body.split("<h2 ", 1)
        body = '<div class="hero">' + intro + (site / "demo.html").read_text() + '</div><h2 ' + rest
    rendered[name] = template.substitute(
        title=html.escape(titles[name]), body=body, nav=nav, repo=repo,
        toc='<details><summary>On this page</summary>' + "".join(toc) + "</details>" if toc else "",
        previous="← " + link(names[i-1], name) if i else "",
        following=link(names[i+1], name) + " →" if i+1 < len(names) else "",
        name=name,
    )

for name, page in rendered.items():
    for target, fragment in re.findall(r'href="([\w-]+\.html|)(?:#([^"]+))?"', page):
        dest = rendered[target.removesuffix(".html") or name]
        if fragment and f'id="{fragment}"' not in dest:
            raise ValueError(f"{name}: broken link {target}#{fragment}")
    (out / (name + ".html")).write_text(page)
for file in ["style.css", "guide.js"]:
    shutil.copyfile(site / file, out / file)
shutil.copyfile("assets/vimacs-dark.svg", out / "vimacs.svg")
(out / "search.js").write_text("const chapters = " + json.dumps(search) + ";")
print(f"Checked {len(pages)} chapters, indexed {len(search)} sections")

# Preview Markdown

## Try a live preview

Open a file named `notes.md`, press **i** and type the following text.

```markdown
# Weekend

| Task | Status |
| --- | --- |
| Bake bread | Done |
| Go hiking | Planned |
```

Press **F5**. Change “Planned” to “Done” and watch the table update.
Press **Esc**, type `:md browser` and press Enter for a larger preview.

## Live Markdown preview

Press **F5** while editing, even in Insert or Visual mode. In Normal mode,
**`<leader> m p`**, **`:md`**, **`:markdown`** and **`:MarkdownPreview`**
also toggle the preview. Use `:md on` or `:md off` to set it explicitly.
Try it on the project README or an unsaved buffer.

The preview follows your cursor and updates as you type. It appears on the
right in wide panes and below the source in narrow ones. If the pane is too
small, enlarge it to bring the preview back. Each buffer remembers its setting
while open. Your existing splits and focus stay intact.

Scroll the preview with **Alt+↑/↓** or `:md up` and `:md down`. Moving the
source cursor resumes automatic scrolling. Open LSP documentation takes
priority for the Alt shortcuts.

Vimacs renders headings, emphasis, links, lists, task boxes, block quotes,
code blocks, local images and tables directly in the terminal. The terminal
preview runs in memory and needs no browser or image conversion tools.
Heading levels use distinct rules, colors and emphasis within the
terminal's fixed-size cells. Tables respect column alignment and wrap long
values inside cells. In very narrow panes each value gets its column label.

### Images in the terminal

Open the project README and run `:md` to see the logo. Vimacs supports Markdown
images like `![Icon](assets/vimacs-dark.svg)`, HTML `<img>` tags and
`<picture>` with light and dark sources. Use `:md light` or `:md dark` to
choose the matching source for your terminal. Images scale with the pane.

| Command | Image display |
| --- | --- |
| `:md images` | Show the current mode |
| `:md images auto` | Detect Kitty or Ghostty, iTerm2 or WezTerm. Use colored half blocks elsewhere, including inside tmux and screen |
| `:md images blocks` | Force colored text cells if native graphics look wrong |
| `:md images kitty` / `:md images iterm` | Force a supported graphics protocol |
| `:md images off` | Show alternative text |

Set `VIMACS_IMAGES` to `auto`, `blocks`, `kitty`, `iterm` or `off` to set the
startup preference. Supported formats are PNG, JPEG, GIF, WebP and SVG.
The terminal shows a static frame. SVGs work best with text converted to
paths. Embedded files and external resources in SVGs are disabled.

Both previews resolve images relative to the named Markdown file. Paths
must stay within its folder or subfolders. Remote URLs, missing files and
unsupported images fall back to text. The previews limit local image data
to 12 MiB per file and 32 MiB in total per preview.

### Browser preview

Use **`<leader> m b`** or **`:md browser`** to open the current buffer in your
default browser. This view has six heading sizes, light and dark themes, and
scrollable tables. Clear **Follow cursor** to read elsewhere while editing.
The browser and terminal previews can run together.

Only one buffer is served at a time, including unsaved edits. Switching buffers
leaves the preview pinned to its original document. Toggle it again there,
close that buffer or use **`:md stop`** from any buffer to stop serving.
Closing just the tab leaves the preview service running until stopped. The
last rendered page can remain visible in an open tab after disconnecting.

The browser option starts a read-only server on `127.0.0.1` with a random
per-session URL. Anyone with local access and that URL can read the preview.
Vimacs writes no preview files and loads no external assets. Only referenced
local images are served. Click an image or focus it and press Enter to
enlarge it. Press Esc to return. The preview recognizes a small set of README
tags for images, headings, centered paragraphs and emphasis. Other HTML is
escaped and links stay inert. Opening the tab uses `open` on macOS and
`xdg-open` on Linux.

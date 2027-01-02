# Org notes and agenda

Available on main after v0.4.0. Type **:capture** from any document, enter
“Review deployment” and press Enter. Vimacs creates `~/org/inbox.org` if
needed and leaves your current document in place. Press **Esc** instead to
cancel. For a one-line shortcut, try `:capture Call Alex`.

## Find a task

Type **:agenda**. Start typing part of a task or filename to narrow the list.
Use the arrow keys to select a result. Wide terminals show the file path and
a preview on the right. Enter opens the heading. **Ctrl+V** opens a vertical
split and **Ctrl+S** a horizontal split. **Esc** goes back.

- **Ctrl+T** cycles the selected status and refreshes the agenda. A completed
  task drops out of the list. You can reopen it from the file.
- **Ctrl+D** shows today and overdue tasks. **Ctrl+W** includes the next six
  days as well. **Ctrl+A** restores all open tasks, including undated ones.
- Start directly with `:agenda today` or `:agenda week`. An exclamation mark
  indicates an earlier date. When both dates exist, the earlier one determines
  placement. Dates use the computer's local time.

The agenda reads the current contents of open buffers. Changes from capture
and agenda are saved directly for closed or clean files. If the target buffer
already has unsaved edits, both changes stay in that buffer until you use
**:w**. A stale selection cannot overwrite changed text. Refresh with **:agenda**.

## Edit an outline

Open a file named `work.org`, press **i** and paste this example.

```org
* TODO Ship the update [0/2]
SCHEDULED: <2027-01-04 Mon> DEADLINE: <2027-01-08 Fri>
- [ ] Run tests
- [ ] Read release notes
** TODO Draft announcement
* WAITING Feedback
```

Press **Esc**. Move to a checkbox and press **Enter**. The first heading
now reads **[1/2]**. A percentage such as **[0%]** also updates. With no
counter in the file, Vimacs displays progress beside the heading.

| Normal mode | Action |
| --- | --- |
| Tab / Shift+Tab | Fold the current section / collapse top sections or expand all |
| Enter | Check a list item or cycle status on a heading |
| Alt+Up / Down | Move a whole section between siblings |
| Alt+Left / Right | Promote or demote a section and its children |
| Leader o t | Cycle the current heading's task state |
| Leader o s / o d | Set a schedule or deadline using YYYY-MM-DD, today or tomorrow |
| Leader o a / o c | Open the agenda or capture a task from any file |

Leader defaults to Space. **Ctrl+W w** still switches windows. If your terminal
intercepts Alt, try `:org up`, `:org down`, `:org promote` or `:org demote`.
Use **u** to undo an outline edit and **:w** to save. Folding and display
bullets leave the original stars intact.

## Choose files, colors and keys

The bundled [Lua plugin](../plugins/org.lua) loads on the first Org command or
.org file. By default it checks the top level of `~/org`, open .org buffers
and the inbox. An explicit list replaces discovery. The inbox is always included.
To customize it, add the following to your init.lua. This loads Org at startup.

```lua
require("vimacs.org").setup {
  directory = "~/org",
  agenda_files = {"~/org/work.org", "~/org/private.org", "~/org/projects.org"},
  inbox = "~/org/inbox.org",
  todo_keywords = {"TODO", "IN_PROGRESS", "WAITING", "DONE", "CANCELLED"},
  done_keywords = {"DONE", "CANCELLED"},
  colors = {TODO="#E06C75", IN_PROGRESS="#E5C07B", WAITING="#61AFEF",
            DONE="#98C379", CANCELLED="#7F848E"},
  folding = true, progress = true, conceal = true,
  keys = {fold="tab", all="backtab", check="enter", up="alt-up",
          down="alt-down", promote="alt-left", demote="alt-right"},
}
```

Set a key to false to release it, or use `fold="f6"` to free Tab. The agenda
scans on demand and skips unreadable files and files over 2 MiB. It uses no
database. This is a subset of Org syntax for notes and tasks. It does not run
source blocks, calculate recurring dates or synchronize calendars.

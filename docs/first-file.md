# Your first five minutes

Start in a directory where you can create a practice file. In your terminal, run:

```sh
vimacs
```

The large area is your document. Look near the bottom for the mode and status
line. The last line is also where Vimacs asks questions and displays commands.

## 1. Write a note

In **Normal** mode, letters are shortcuts. Press **i** once to enter **Insert**
mode. Now type the following three lines, pressing Enter between them.

```markdown
# Shopping list
Coffee
Bread
```

Press **Esc**. You are back in Normal mode. Use the arrow keys to move.
The letters **h**, **j**, **k** and **l** do the same thing: left, down, up and right.

## 2. Save your work

Choose a filename that does not already exist. Type `:w shopping.md` and press
**Enter**. The colon opens a command line. The **w** means “write” and the rest
is your filename. Next time, `:w` alone saves this file.

Press **F5** to preview the heading. Press **F5** again to hide the preview.

## 3. Make a change and undo it

Press **g** twice to reach the first line. Press **j** once to reach Coffee.
Press **d** twice. Coffee disappears. Press **u** to bring it back.
If letters appear in the document instead, press **Esc** before trying again.

## 4. Discover shortcuts

Press **Space** and pause. This prefix key is called the *leader*. Press **f**
to see file actions, then **s** to save. The guide writes that as **SPC f s**.
Press the keys one after another. In contrast, **Ctrl+P** means hold Ctrl while
pressing P. Try it to see the list of open documents. Press **Esc** to close it.

## 5. Leave and return

Type `:q` and press **Enter**. If you have unsaved changes, cancel the prompt
and use `:wq` to save and quit. Back in the shell, run `vimacs shopping.md`
to reopen your note.

Next, [move two lines together](editing.md) or [open another file alongside your note](files.md).

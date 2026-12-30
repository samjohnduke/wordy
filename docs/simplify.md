# Making Wordy simpler

Decided 30 December 2026. Some features came too early and got in the way of writing. Both apps make the
same changes, because both open the same books.

**Nothing in a book is deleted.** The file format does not change. Fields we stop showing stay in the
file, survive edits, sync, duplicating and restoring, and are never cleared. An older Wordy can still open
the book.

## Stage 1: remove

- **Streak, daily word counts, goals and targets**, for the book and for scenes, with deadlines. Stop
  recording the daily baseline too. Keep plain word counts for a scene, a chapter and the book.
- **Tags**, everywhere: page heading, sheets, search and menus.
- **Status** (Idea, Draft, Revised, Final): marks, menus, page heading and lists.
- **"Left to fill in"**: the TK list and anything else that looks for placeholders.
- **The chart and chapter table on Home.** Home is the book's title, its length and Continue writing
  (or Start writing), plus whatever is not a report.
- **The sidebar's filter box**, with its shortcut. Search, Find and Quick Open stay.
- **Small caps and strikethrough** buttons and shortcuts, and all highlight colours but yellow. Text that
  already has them keeps them, on screen and in exports, and Clear formatting removes them. The Highlight
  button turns off a highlight of any colour.

World types stay as they are. So does leaving a scene or chapter out of the book.

**Renaming** asks one question: "Change Mara to Marta in your book?", with how many places in how many
scenes.

- *Change* replaces every use that Wordy recognises as that entry, linked or not: whole words, matching
  case, possessives included. A use that could mean another entry is left alone. A version of each changed
  scene is saved first.
- *Keep Mara* changes no text, and adds the old name to "Also called" so it is still recognised.
- It asks only if the old name is in the text. Escape is the same as Keep.

## Stage 2: chapters you can write in

A chapter is a **page** when its only child is a scene that has a blank title and is not left out of the
book. The two act as one item, and the author never sees the scene:

- One row in the sidebar, with no arrow. Opening the chapter opens the scene's text.
- The heading, tab, Quick Open, search results, mentions, Home and exports use the chapter's title.
  Editing the title renames the chapter.
- Rename, move, duplicate, trash, restore and leave out act on the chapter.
- Cursor, comments, versions and attachments stay with the scene, as now.

**New chapter** makes the chapter and its blank-titled scene in one change, opens it and selects the title.
Start writing in an empty book makes one too, but puts the cursor on the page. New Item (Cmd-N) in the
manuscript makes a chapter. The New menu lists Chapter, Scene, Act in that order.

**Add scene**, on a chapter's menu, adds a scene with a blank title at the end and opens it. The chapter
then has two scenes, so it opens out into rows. New scene, while in a chapter, does the same after the
current scene.

A blank title inside a chapter is shown as "Scene 1", "Scene 2" and so on by position. The number is never
saved. Elsewhere a blank title is shown as "Untitled scene". Renaming one saves the name typed; clearing it
goes back to the number. When a chapter is down to one blank-titled scene, it is a page again.

Books made before this open as they were: a chapter whose one scene has a name still shows both. A chapter
with no scenes offers Start writing, which adds the blank scene. Opening a chapter never changes the book.

A new scene break inside a page is the existing `* * *`. In exports, a blank scene title prints nothing,
and scenes are separated as they are today.

## Undo

In the web app, undo and redo cover more than text: adding, duplicating, moving, renaming, trashing,
restoring, and leaving out of the book, for anything in the sidebar. The desktop app does not do this yet;
its undo is still for text only.

- With the cursor in the text, Cmd-Z takes back whichever came last, the writing or the change to the book.
  Writing is only ever undone in the scene that is open. Elsewhere, Cmd-Z takes back the last change to the
  book. A title or other field being typed in keeps its own undo.
- Moving and trashing show a message with an Undo button, because they are the easiest to do by accident.
  Every undo and redo says what it did.
- Undoing something added puts it in the trash, never deletes it, so writing in it is safe.
- Undoing a World rename asks about the name in the text again, the other way round.
- Undo covers this visit and this device only. If someone has since changed the same thing, theirs stays and
  a message says so.
- Deleting permanently, details on a World sheet, comments and attachments are not covered.

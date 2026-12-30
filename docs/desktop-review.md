# Desktop review

Reviewed 29 December 2026 against 0.1.1 (`c462a08`). The aim is better, easier and clearer, not more
features. The audience is authors.

The page itself, the character sheets and the name recognition are good. The problems are around
them: a few ways to lose or misplace work, a first launch that looks blank, and character details
that are hard to reach while writing.

Line numbers are from the reviewed commit. **Checked** says how a finding was confirmed: *live* in
the running app, *code* by reading the lines, *reviewer* traced once and not rechecked. Tick an item
when its fix is committed. If an item turns out to be wrong, say so here instead of ticking it.

## Stage 1: protect the work

- [x] **1.1** With a manuscript item selected, + in World files the new character inside the
  manuscript, where World does not show it (`sidebar.rs:1112`, `project.rs:485`). Use the selection
  only if it is live and in the space on screen. *Live*
- [x] **1.2** A failed save shows only the usual "unsaved", nothing in focus mode, and closing,
  quitting or switching project goes ahead anyway (`workspace.rs:317, 1701, 1785`). Show a banner in
  every mode, retry automatically, and stop before closing. *Code*
- [x] **1.3** The toolbar's Comment and Link buttons open a box, then give the keyboard back to the
  page, so typing should land in the scene (`panels/editor.rs:1109`). *Code, not tried*
- [x] **1.4** Reopened scenes start at the first character (`editor.rs:286`, `layout.rs:13`).
  Remember the cursor and scroll position per scene. *Code*
- [x] **1.5** A project that will not open makes Wordy quit (`app.rs:298`). Show a window with Try
  again, Open another project and Show in Finder. *Code*
- [x] **1.6** Synced edits that cannot be applied leave the queue and can be marked as received
  (`sync.rs:88, 753`). A failed save after a sync is reported as saved. *Code*
- [x] **1.7** Nothing stops one project being open in two copies of Wordy, where the last save
  probably wins. *Guard missing: code. Loss: not tested*
- [x] **1.8** Delete permanently, delete version, unlink and remove machine act on one click.
  Confirm each. Move to Trash stays as it is. *Code*
- [x] **1.9** Restoring a version does not save the current text first. View can leave the version
  hidden behind the Sheet tab. *Reviewer; View: code*
- [x] **1.10** Trashing a chapter leaves its open scenes editable (*reviewer*). Restore puts items at
  the end of the space, not where they were (*code*).
- [x] **1.11** Someone with view-only access to a shared project can type edits that never sync.
  Make the page read-only and say why. *Code*
- [x] **1.12** Being signed out or losing access only makes the sync word disappear. *Reviewer*

## Stage 1b: found while reviewing stage 1

An independent review of the stage 1 fixes, on 30 December 2026, found these. Those marked *released*
are also in 0.1.1. *Reproduced* means in a test, not in the running app.

- [x] **1.13** If the connection drops while edits from another computer are arriving, those edits
  are skipped for good, and a first download can be silently incomplete (`cloud/room.rs:562`,
  `fetch.rs`). Copies already affected need one full replay. *Released; reproduced*
- [x] **1.14** Edits can be uploaded and counted as sent before they are saved on this computer, so
  after a crash this copy never gets them back (`sync.rs:801`). *Released; code*
- [x] **1.15** Once history is a year old it is trimmed, and every earlier saved version of a scene
  stops opening (`momentum.rs:395`). *Released; reproduced*
- [x] **1.16** An update can partly apply while Wordy thinks nothing changed (`sync.rs:769`).
  *Reproduced in Loro*
- [x] **1.17** Repairs made while merging are marked as sent and never go up (`project.rs:343`).
  *Released; reproduced*
- [x] **1.18** One permanently bad update stalls syncing with only a "syncing" status
  (`inbox.rs`). *Code*
- [x] **1.19** If a new project's first save fails, every later try says the folder is not empty
  (`project.rs:90`). *Reproduced*
- [x] **1.20** Smaller: a reader can still change "Show scene titles"; a failed `project.json` copy
  is reported as a failed save; the web app leaves an old restore position behind; no notice when
  the project could not be locked; a project that only has backups drops out of recents. *Code*
- [x] **1.21** Once history is a year old, trimming cuts it to today, so a copy that was away can no
  longer merge (`project.rs`). Keep a year, and never trim a project that syncs. *Released;
  reproduced*
- [x] **1.22** The web app drops an edit that arrived before the one it builds on, and stops syncing
  for good at one it can't read (`web/src/sync/room.ts`). *Released; reproduced*
- [x] **1.23** A project file that can't be read for a moment is replaced by an older backup
  (`project.rs`). *Released; reproduced*
- [x] **1.24** An attachment edited here is overwritten by the synced one (`cloud/room.rs`). Keep both
  when both changed. *Released; code*
- [x] **1.25** Quitting from the Dock or shutting down loses the edits if the save fails
  (`workspace.rs`). macOS can't be asked to wait, so keep a copy and bring it back. *Released; code*
- [x] **1.26** An attachment whose copy was cut short stays broken, even when added again
  (`panels/sheet.rs`). *Released; reproduced*
- [x] **1.27** A damaged `cloud.json` silently turns syncing off (`cloud/state.rs`). *Released;
  reproduced*
- [x] **1.28** After a reconnect, an answer to an older upload can count newer edits as sent
  (`sync.rs`). *Released; code*
- [ ] **1.29** If the server's copy of a project is made again and already holds more updates than
  this computer last saw, Wordy doesn't notice and skips the first ones (`project-room.ts:164`,
  `cloud/state.rs`). Needs an id for the room in the server's `welcome`. *Code*

## Stage 2: the first five minutes

- [x] **2.1** The welcome screen is painted over, so the centre looks blank (`panels/empty.rs`, and
  `dock.rs:60` in gpui-component). *Live*
- [x] **2.2** Starting a book takes about six actions. One Start writing button should make Chapter 1
  and a scene, with the cursor in it. *Live*
- [x] **2.3** With Settings in front, the Manuscript, World and Notes buttons seem dead
  (`workspace.rs:465, 928`). *Live*
- [x] **2.4** Settings never show which option is on (`settings.rs:855`). *Live*
- [x] **2.5** There are no Mac menus. Add them for existing commands only, Export included. *Live*
- [x] **2.6** Closing the window on a Mac leaves Wordy running with no way to bring it back. *Code*
- [x] **2.7** Tooltips say Ctrl on a Mac. *Live*
- [x] **2.8** Quote is Shift-Cmd-Q, the Mac's Log Out. Replace is Cmd-H, which is Hide. *Code*
- [x] **2.9** Reword the interface using the table below. *Live*

## Stage 3: characters while writing

- [x] **3.1** Characters called Will, Rose or May light up ordinary words (`mentions.rs:77`). A
  capitalised name needs a capital in the text. Do this before the card. *Live*
- [x] **3.2** The character card, below.
- [x] **3.3** Clicking a name opens a side panel and shifts the text, even in focus mode
  (`editor.rs:691`, `workspace.rs:610`). A plain click should only place the cursor. *Live*
- [x] **3.4** Reference and Sheet split one job. Reference is read-only and cuts off after about four
  fields; Sheet is blank while a scene is open. Use one editable panel. *Live*
- [x] **3.5** Focus mode: Esc leaves, tabs are hidden, underlines in dimmed text are quieter, serious
  problems still show, and the sidebar comes back after quitting in focus mode
  (`workspace.rs:454, 1104`). *Live; sidebar: code*
- [x] **3.6** Renaming a character stops the old name being recognised, silently. Offer to keep it as
  another name. *Code*
- [x] **3.7** A relation to a mistyped name does nothing, silently. *Code*
- [x] **3.8** World is one flat list with nothing to tell people, places and objects apart. *Live*
- [x] **3.9** The plus button in World always makes a character. *Reviewer*
- [x] **3.10** Appears in is sorted by title, not story order, and names no chapter. *Code*

### The character card

| Part | Design |
|---|---|
| Opens | After the pointer rests on a name for about 400 ms, in every mode. Also a shortcut for the name at the cursor. |
| Shows | Portrait, name, other names, role, age, pronunciation, two lines of appearance, two or three relations. Blank fields are left out. Places show type, region and two lines. |
| Leaves out | Backstory and the scene list. |
| Position | Just below the line, flipping above near the bottom of the window. The text never moves. |
| Closes | On typing, scrolling, Esc, or when the pointer leaves both the name and the card. |
| Click | A plain click places the cursor. Cmd-click opens the full sheet. Keep open pins it to the side panel outside focus mode. |
| Shared names | List each candidate with a role. |

It must not open while dragging, typing or composing an accent, when text scrolls under a still
pointer, or in the blank margin beside a line. It must never take the keyboard.

## Stage 4: writing

- [x] **4.1** Interrupted dialogue gets a backwards closing quote after a dash (`typography.rs:10`).
  *Code*
- [x] **4.2** Find misses "don't" because the text has curly quotes. *Code*
- [x] **4.3** Replace all changes parts of words: Sam to Tom turns "same" into "Tome". Show a count.
  *Code*
- [x] **4.4** Cutting and pasting a paragraph drops its comments. *Code*
- [x] **4.5** No Page Up or Page Down (*code*), and no scrollbar (*reviewer*).
- [x] **4.6** Next scene on the last scene jumps to the first. *Code*
- [x] **4.7** Two toolbars are stacked above every scene. Merge them and move Snippet to a menu. *Live*
- [x] **4.8** Notes in the margin can vanish when the side panel is open. *Reviewer*
- [x] **4.9** Enter on an empty quote line makes another. Return to body text. *Reviewer*

## Stage 5: finding your way

- [x] **5.1** Quick open cannot tell two scenes with the same name apart. Show the chapter, and the
  type instead of "entity". Match other names. *Live; other names: reviewer*
- [x] **5.2** In a small window with both panels open the text is about three words wide. *Live*
- [x] **5.3** Long scene titles push other tabs out of sight. *Live*
- [x] **5.4** Status dots have no label and most are nearly invisible. *Live*
- [x] **5.5** Renaming an item also opens it. *Reviewer*
- [x] **5.6** Search ignores the details on character sheets. *Code*
- [x] **5.7** The sidebar does not scroll to the open scene. *Reviewer*
- [x] **5.8** New Chapter on a chapter nests inside it. *Reviewer*

## Stage 6: Home, settings and export

- [x] **6.1** Typing 80,000 as a goal saves 80, and a badly formatted deadline is ignored silently.
  *Code*
- [x] **6.2** Export is only in Settings, not in the command list. *Live*
- [x] **6.3** ePub and PDF print # between scenes. Use `* * *` there and keep # in Word. *Code*
- [x] **6.4** Private highlights are exported. *Code*
- [x] **6.5** Word headers take the last word of the author's name, so Le Guin becomes Guin. *Code*
- [x] **6.6** Trashing old scenes lowers today's count and can break a streak. *Code*
- [x] **6.7** Clicking anywhere on a tag deletes it. *Code*
- [x] **6.8** Reports says to set a goal on a chapter page, which does not exist. *Code*
- [x] **6.9** Small grey text is faint in the light themes, 3.7 to 4.9 against a 4.5 target.
  *Reviewer*
- [x] **6.10** Cut the status bar to words, words today and the save state. *Live*
- [x] **6.11** Simplify Settings: remove Compact history, Scrollbars, account Refresh and theme
  Reload; put server address, your themes and your fonts under Advanced; open on Text. *Live*
- [x] **6.12** Trim Reports: the 26-week chart, the sessions table and the second chapter table.
  *Reviewer*

## Words to change

| Now | Better |
|---|---|
| Entity | Character, place or object |
| New Entity | New character, New place |
| Include in compile | Include in the book |
| Compile the manuscript to a file | Save your book as Word, ePub or PDF |
| Aliases | Also called |
| Fields | About |
| This machine | This computer |
| Cloud live | Synced |
| Live body matches this version | Nothing has changed since this version |
| Saved versions of this body | Earlier versions of this scene |
| @ Mention an entity | [[ Link a character or place |
| 12 sc | 12 scenes |

## Already good, leave alone

- The page: typeface, spacing, light and dark.
- Automatic name recognition, possessives included, and the "Which one?" picker.
- Character sheets, and filtering the manuscript to one character's scenes.
- Safe file writing, rolling backups, and updates that save first.
- Quick open's speed and keyboard control.
- No AI, free, and offline.

## Left out on purpose

Real gaps, but they lean towards more: rich text from Word, spelling beyond US English, moving
several scenes at once, and changing unlinked names in the text after a rename. VoiceOver support
needs testing before anything is promised.

## The web app

Brought level on 30 December 2026. The web app shares only the file format with the desktop, so each
fix was built there again, following the desktop's rules and reusing its test cases.

- **Built:** 1.4, 1.8 (versions), 1.10, 2.2, 2.7, 2.8, 3.2, 3.4, 3.5, 3.6, 3.8, 3.10, 4.1, 4.2, 4.3,
  4.9, 5.2 to 5.7, 6.1, 6.6, 6.8 to 6.12.
- **Already right:** 1.1, 1.9, 1.11, 1.12, 1.13, 1.15, 1.17, 1.22, 3.1, 3.3, 3.7, 3.9, 4.4, 5.1, 5.8,
  6.7. Most were confirmed by reading the code only.
- **Does not apply:** export (6.2 to 6.5), the Mac menus, project locks and crash recovery.
- **Different on purpose:** Quote is Cmd-Alt-4 or Ctrl-Alt-4 everywhere, because some browsers may
  keep Ctrl-Shift-Q for themselves. Page Down scrolls without moving the cursor, as browsers on a Mac
  do. There is no next or previous scene command.

Still open:

- [ ] **1.29** applies to both apps.
- [ ] **Desktop only:** duplicating a scene, or leaving it out of the book and putting it back, changes
  today's word count. The web app no longer does this. `duplicate_node` and `set_include_in_compile`
  need `keeping_todays_words`. *Code*
- [ ] **Web only:** a title too long for the page is cut off in the heading.
- [ ] The web app was tested in Chrome on a Mac only, not in Safari or Firefox, or on Windows or Linux.

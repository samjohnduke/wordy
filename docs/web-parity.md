# Web and desktop parity

What the desktop app does, the web app does too. This lists where the two differ on purpose, so
that a gap not on this list is a bug.

## Settings

The web app has the desktop's eight sections, in the same order.

| Section | In the browser |
|---|---|
| Account | Signing in and out goes through the site. Lists linked computers and removes them. |
| Export | Word, ePub, PDF and Markdown from the same code as the desktop. Files go to Downloads. The backup is one `.zip` of the project folder. |
| Appearance | The same four themes, light, dark or matching the device. |
| Text | The same type settings. Browsers only list a computer's fonts in Chrome and Edge, after asking, so elsewhere the list is of common ones. |
| Project | Rename, open and start projects. There is no folder to choose, because projects live in the account. |
| Shortcuts | The same groups, with the keys a browser leaves free. |
| Updates | Always the newest version, so there is a date, a reload button and the changelog, and no installing. |
| Advanced | Theme files made for the desktop work unchanged. Themes and fonts are kept in the browser. The server is the site itself. |

Appearance, Text, themes and fonts belong to one browser, as they belong to one computer on the
desktop. Book title, author, spelling and dictionary belong to the project and sync.

## Differences that stay

- **Tabs.** The browser keeps ⌘W, ⌃Tab and ⌘1–9. Next, previous and close tab are in the command
  list (⌘P, then `>`).
- **Spelling.** The browser checks it with its own dictionary. Words added to the project's
  dictionary are used by the desktop app.
- **Opening a folder.** The web app can't open or import a project folder, so a backup is restored
  in the desktop app.

## The exporter

`crates/wordy-web` wraps `wordy-export` as WebAssembly. `web/scripts/build-exporter.sh` builds it
into `web/src/exporter/`, which isn't committed; CI and the deploy each build it. It comes in two
parts, both fetched only when needed: a small one, and one with the PDF engine (about 11 MB), so
that only someone making a PDF waits for it. Both run in a worker, so typing never stalls.

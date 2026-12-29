# Wordy

A private, personal fiction-writing app: manuscript, world and notes in one
window, rich text on a Loro CRDT document, and optional sync between your
computers through a Wordy account. Native (Rust, gpui) on macOS, Linux and Windows.
`PLAN.md` is the design and the build log.

## Build

```sh
cargo build            # debug build: target/debug/wordy
cargo run              # opens the most recent project under ~/Wordy
cargo run -- ~/Wordy/My\ Novel   # or a specific project folder
```

Linux needs the usual gpui development packages (Wayland, X11, fontconfig,
freetype, ALSA, Vulkan, OpenSSL). The exact apt list is in
`.github/workflows/ci.yml`. macOS needs only Xcode's command line tools. Windows
needs the Visual Studio Build Tools (C++ workload) and a Windows SDK; the icon and
version info are embedded by `crates/wordy-app/build.rs` from
`packaging/windows/wordy.ico`.

## Checks

CI runs on `macos-latest`, `ubuntu-latest` and `windows-latest` and gates on all four:

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo build --all-targets
cargo test --all-targets
```

## Release checklist

1. CI green on all three operating systems. On Windows that includes the launch
   check: nobody on the project has a Windows machine, so CI starting the debug
   build on a fresh folder and finding it alive with `project.loro` written 25
   seconds later is the only run the Windows build gets.
2. **Manual: the Mac binary launches.** CI builds and tests on macOS but
   cannot open a window. On an Apple Silicon Mac, from a clean checkout:

   ```sh
   cargo build --release
   ./target/release/wordy /tmp/launch-check
   ```

   Expect a window titled "Wordy — launch-check" with the empty-manuscript
   hint, type a sentence into a new scene, quit with Cmd-Q, relaunch with
   the same path and see the sentence again. Delete `/tmp/launch-check`.
3. Walk through [`docs/localhost-testing.md`](docs/localhost-testing.md) once: link two
   app instances to accounts on a local server and see an edit cross between them.
4. Bump `version` in the root `Cargo.toml`, add `site/src/content/changelog/<version>.md`,
   then push a `v<version>` tag. `.github/workflows/release.yml` builds the Linux
   tarball, the macOS app zip and the Windows zip and publishes a GitHub Release with the changelog
   entry as its notes. The website then redeploys itself so the
   download page lists it, and installed copies update to it within a day.

### How installed copies update

`crates/wordy-update` reads `wordy-update.json` from the latest release once a day,
downloads the build in the background and offers "Restart to update". The new app is
swapped in beside the old one after Wordy has quit; if it stops before opening a window,
the old one is put back and that version is not offered again. Copies built from source,
and ones in a folder the user cannot write to, do not update themselves.

The file is signed by the release workflow with `UPDATE_SIGNING_KEY`, a secret of the
`release` environment, and checked against `crates/wordy-update/update-key.pub`. **Losing
the private key means no installed copy can be updated again**, so keep a backup outside
GitHub. To replace the key, ship a release with the new public key signed by the old one
first. A release published by hand without `wordy-update.json` stops updates until the
next one that has it.

## Install

Linux, per user (no root): builds a release binary if needed and puts the
command, the launcher entry and the icon under `~/.local`.

```sh
packaging/linux/install.sh             # add --uninstall to remove it again
```

macOS: builds `target/release/Wordy.app` (ad-hoc signed, not notarised) from the same sources.

```sh
packaging/macos/bundle.sh
```

Windows: `cargo build --release` is the whole story; the release zip is
`target/release/wordy.exe` renamed to `Wordy.exe` beside `packaging/windows/README.txt`.

The icon is `packaging/wordy.svg`; the PNGs next to the scripts are rendered
from it with `rsvg-convert` and checked in so neither script needs it.

## Website and accounts

`site/` is the public site (landing page, downloads, changelog), the account server
(sign-in, passkeys, linked computers) and the sync server (one Durable Object per project,
updates and attachments in R2): Astro on Cloudflare Workers, deployed with Wrangler. The
download page reads the latest GitHub Release at build time, so it needs no changes per
release. Accounts live in D1 (better-auth), sign-in is passkeys only after the first email
link, and email goes out through Cloudflare's `send_email` binding.

```sh
cd site
pnpm install
cp .dev.vars.example .dev.vars          # then set BETTER_AUTH_SECRET
pnpm wrangler d1 migrations apply DB    # local database for dev and tests
pnpm dev                                # http://localhost:4321
pnpm preview                            # production build served by wrangler dev
pnpm test:e2e                           # headless Chromium walk-through against :8787
pnpm test:e2e:room                      # project rooms over websockets against :8787
pnpm test:e2e:share                     # invitations, roles and removal against :8787
pnpm run deploy                         # build, then deploy to wordy.samduke.dev
```

Every push to `main` deploys the site and the web app once all of CI passes, and every release
deploys them again so the download page lists it. Database migrations stay manual: apply a new
one with `pnpm wrangler d1 migrations apply DB --remote`, then record it with
`gh variable set APPLIED_MIGRATION --body <file name>`; until then the deploy refuses to run.
CI needs `CLOUDFLARE_API_TOKEN` as a secret of the `production` environment and the
`CLOUDFLARE_ACCOUNT_ID` variable.

First deployment, once: `pnpm wrangler login`, `pnpm wrangler d1 create wordy` (put the id
in `wrangler.jsonc`), `pnpm wrangler d1 migrations apply DB --remote`,
`pnpm wrangler r2 bucket create wordy-projects`, `pnpm wrangler secret put
BETTER_AUTH_SECRET`, and verify the sending domain under Email Sending in the Cloudflare
dashboard. Locally, `wrangler dev` writes outgoing mail under `.wrangler/tmp/email/`
instead of sending it, and keeps the rooms and the bucket under `.wrangler/state/`.

[`docs/localhost-testing.md`](docs/localhost-testing.md) walks through running all of it
on one computer: passkeys in the browser, the app pointed at `http://localhost:8787`, a
second app instance (`WORDY_CONFIG_DIR`, `WORDY_PROJECTS_DIR`) and sharing between two
accounts; `pnpm mail` prints the emails wrangler wrote.

In the app, Settings → Account → "Link this computer" opens the browser at `/device` with a
code; approving it there with a passkey gives the app a bearer token, stored in
`sync.json` (owner-readable only). "Sync this project" then keeps the open project in its
room on the server: every save sends the new edits, edits from other computers land after
a short pause in typing without moving the caret, custom words and attachments follow,
and the project keeps working offline (changes go up on reconnect). `cloud.json` in the
project folder holds the switch and the sync position. "On the server" in the same card
lists every project the account can reach, own or shared; "Get a copy" downloads one this
computer has no folder for and opens it in a new window, syncing from the start. The Rust client is
`wordy-sync::cloud`; its tests run against a local `wrangler dev --port 8787` and skip
when there is none.

Sharing happens on the website: under Account, each synced project lists its members, and
the owner can invite an address as an editor or a reader. The emailed link signs the
invitee in, or creates their account (with a passkey) if they are new, and adds the
project to their account; a linked computer then opens it like any of its own. Readers
see every change live but their own edits stay on their computer; the owner can change a
role or remove someone at any time, and open connections follow suit immediately.

## Web app

`web/` is Wordy in the browser: a React Router app on its own Cloudflare Worker, served at
`/app` on the site's hostname. It opens the projects synced to an account, edits them with
the same live merging as the desktop app, and can start new ones. Edits made while the
connection is down are kept in the browser and sent later. Export is only in the desktop app.

```sh
cd web
pnpm install
pnpm dev             # http://localhost:5180/app, needs the site running on :8787
pnpm test            # binding, commands, sync and document tests
pnpm test:e2e        # headless Chrome walk-through; needs both servers
pnpm run deploy      # react-router build && cf deploy, after the site is deployed
```

`src/doc` mirrors `wordy-doc`. After changing how either one stores a project, run
`cargo test -p wordy-doc` and `pnpm test`: each reads files written by the other.

## Data on disk

Each project is a folder (default under `~/Wordy/`):

| File | What |
| --- | --- |
| `project.loro` | the project: a Loro snapshot, the only file that matters |
| `project.json` | readable mirror of the current state, rewritten at most every 30 s and on quit |
| `snapshots/` | rolling backups, taken on explicit save, every 30 minutes of autosave, and before any history compaction |
| `assets/` | attachments by content hash |
| `cloud.json` | whether the project syncs to the account, and how far it got |
| `index.sqlite` | derived search index; safe to delete |

On launch, a project whose edit history reaches back more than a year is
backed up to `snapshots/` and compacted automatically; the status bar says
so once.

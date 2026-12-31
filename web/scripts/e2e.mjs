// The web app in a real browser against the real site, both running locally:
//
//   pnpm wrangler dev --port 8787   (in site/)
//   pnpm dev                        (here)
//   pnpm test:e2e [writing] [world] [organising] [matching]
import { mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { launch, poll, sleep } from "./browser.mjs";

const SITE = process.env.WORDY_SITE_URL ?? "http://localhost:8787";
const APP = process.env.E2E_APP ?? "http://localhost:5180/app";
const MAIL_DIR = join(import.meta.dirname, "../../site/.wrangler/tmp/email");
const SHOTS = process.env.E2E_SHOTS;
const STAMP = Date.now();

const equal = (actual, expected, what) => {
  if (actual !== expected)
    throw new Error(`${what}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
};

function mailWith(pattern, since) {
  return poll(`mail with ${pattern}`, () => {
    for (const name of readdirSync(MAIL_DIR, { recursive: true })) {
      const path = join(MAIL_DIR, name);
      const stat = statSync(path);
      if (!name.includes("email-text") || !stat.isFile() || stat.mtimeMs < since) continue;
      const found = readFileSync(path, "utf8").match(pattern);
      if (found) return found[0];
    }
  });
}

async function signIn(page, email) {
  const since = Date.now();
  const response = await fetch(`${SITE}/api/auth/sign-in/magic-link`, {
    method: "POST",
    headers: { "content-type": "application/json", origin: SITE },
    body: JSON.stringify({ email, callbackURL: "/account" }),
  });
  equal(response.status, 200, "magic link request");
  await page.goto(await mailWith(/https?:\/\/\S+magic-link\/verify\S+/, since));
}

async function addPasskey(page) {
  await page.send("WebAuthn.enable");
  await page.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  await page.click("#add-passkey button");
  await poll("passkey saved", () => page.eval(`location.pathname !== "/account/passkey"`));
}

async function shot(page, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.screenshot(join(SHOTS, `${name}.png`));
}

const prose = (page) => page.eval(`document.querySelector(".prose")?.innerText`);
const synced = (page) =>
  poll("sync", () => page.eval(`document.querySelector("[data-sync]")?.textContent === "Synced"`));
const reads = (page, text) =>
  poll(`text ${JSON.stringify(text)}`, async () => (await prose(page))?.includes(text));
const menu = async (page, row, item) => {
  await page.eval(
    `[...document.querySelectorAll(".row")].find((row) => row.querySelector(".name")?.textContent === ${JSON.stringify(row)})?.querySelector("[aria-haspopup]").click()`,
  );
  await page.click(`.menu button >> ${item}`);
};
const section = async (page, name) => {
  await page.click(`.settings-nav button >> ${name}`);
  await page.see(`.settings h1 >> ${name}`);
};
const paper = (page) => page.eval(`getComputedStyle(document.body).backgroundColor`);
/** Notes what the page saves instead of downloading it. */
const catchSaves = (page) =>
  page.eval(`(() => {
    window.saved = [];
    const made = URL.createObjectURL;
    let last;
    URL.createObjectURL = (blob) => made.call(URL, (last = blob));
    HTMLAnchorElement.prototype.click = function () {
      const name = this.download;
      const blob = last;
      void blob.slice(0, 4).text().then((starts) => saved.push({ name, starts, size: blob.size }));
    };
  })()`);
const saves = async (page, name, starts) => {
  const file = await poll(
    `${name} to be saved`,
    () => page.eval(`saved.find(({ name }) => name === ${JSON.stringify(name)})`),
    20_000,
  );
  equal(file.starts, starts, `how ${name} starts`);
  if (file.size < 60) throw new Error(`${name} is only ${file.size} bytes`);
};
const addFile = (page, label, name, base64) =>
  page.eval(`(async () => {
    const bytes = Uint8Array.from(atob("${base64}"), (char) => char.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], "${name}"));
    const label = [...document.querySelectorAll(".button.file")].find((one) =>
      one.textContent.includes("${label}"),
    );
    const input = label.querySelector("input");
    input.files = transfer.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
const inText = (page) => page.eval(`!!document.activeElement?.closest(".prose")`);
const titleSelected = (page) =>
  poll("title focus", () =>
    page.eval(
      `document.activeElement?.matches(".heading .title") && document.activeElement.selectionEnd > 0`,
    ),
  );
const rows = (page, names) => poll(`rows ${names}`, async () => (await rowNames(page)) === names);
const add = async (page, item, title) => {
  await page.click(".sidebar-head button");
  const from = await page.eval("location.href");
  await page.click(`.menu button >> ${item}`);
  if (item === "Scene") {
    await poll("the new scene", async () => (await page.eval("location.href")) !== from);
    await poll("the caret in its text", () => inText(page));
    await page.fill(".heading .title", title);
  } else {
    await titleSelected(page);
    await page.type(title);
  }
  await page.press("Enter");
  await page.see(`.row .name >> ${title}`);
};

const rowNames = (page) =>
  page.eval(`[...document.querySelectorAll(".row .name")].map((name) => name.textContent).join()`);
const attachPicture = (page, name) =>
  page.eval(`(async () => {
    const canvas = new OffscreenCanvas(40, 30);
    canvas.getContext("2d").fillRect(0, 0, 40, 30);
    const file = new File([await canvas.convertToBlob()], "${name}", { type: "image/png" });
    const transfer = new DataTransfer();
    transfer.items.add(file);
    const input = document.querySelector(".button.file input");
    input.files = transfer.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);

const showPanel = async (page) => {
  if (!(await page.eval(`!!document.querySelector(".panel")`)))
    await page.click('[aria-label="Show or hide the side panel"]');
};

// Mail is matched by time, so only one person may be waiting for a link at once.
let queue = Promise.resolve();
const alone = (work) => {
  const done = queue.then(work);
  queue = done.catch(() => {});
  return done;
};

const TEXT = 'Mara said "wait" -- and the tide went out.\n***The TK bell rang.';

/** A new account with one scene, open in one tab. */
async function start({ context, open }, name) {
  const a = await open(context);
  await alone(() => signIn(a, `e2e-web-${name}-${STAMP}@example.test`));
  await addPasskey(a);
  await createScene(a);
  await a.click(".prose");
  await a.type(TEXT);
  await synced(a);
  return { a, url: await a.eval("location.href") };
}

async function createScene(page) {
  await page.goto(APP);
  await page.see(".welcome form input");
  await shot(page, "welcome");
  await page.fill(".projects form input", "The Salt Road");
  await page.press("Enter");
  await page.see(".home .lead button >> Start writing");
  await synced(page);
  await shot(page, "home-new");
  await add(page, "Chapter", "One");
  equal(await rowNames(page), "One", "a new chapter is one row");
  await poll("Enter to move on to the text", () => inText(page));
  await shot(page, "page-new");
  await menu(page, "One", "Add scene");
  await rows(page, "One,Scene 1,Scene 2");
  await page.see(".tab[data-current] >> Scene 2");
  await page.click(".row .name >> Scene 1");
  await page.see(".tab[data-current] >> Scene 1");
  await page.fill(".heading .title", "Harbour");
  await page.press("Enter");
  await menu(page, "Scene 2", "Move to trash");
  await page.click(".trash summary");
  await menu(page, "Untitled scene", "Delete permanently");
  await page.click(".modal button >> Delete permanently");
  await page.gone(".trash");
  await rows(page, "One,Harbour");
  await page.see(".tab[data-current] >> Harbour");
}

async function writing({ context, open, step }) {
  step("a signed-out visitor is sent to sign in");
  const a = await open(context, APP);
  await poll("sign-in page", () => a.eval(`location.pathname === "/login"`));
  await alone(() => signIn(a, `e2e-web-writing-${STAMP}@example.test`));

  step("without a passkey the site asks for one first");
  await a.goto(APP);
  await poll("passkey page", () => a.eval(`location.pathname === "/account/passkey"`));
  await a.goto(`${SITE}/account/passkey`);
  await addPasskey(a);

  step("create a project, a chapter and a scene");
  await createScene(a);

  step("sign in again with the passkey, from the web app's own address");
  await synced(a);
  const scene = await a.eval("location.href");
  await a.send("Network.clearBrowserCookies");
  await a.goto(APP);
  await poll("sign-in page", () =>
    a.eval(`location.pathname === "/login" && document.readyState === "complete"`),
  );
  await a.click("#passkey-signin");
  await a.see(".book >> The Salt Road");
  await shot(a, "projects");
  await a.goto(scene);
  await a.see(".prose");

  step("site pages open from the web app's own address");
  equal((await fetch(new URL("/changelog", APP))).status, 200, "changelog");

  step("write, with typography, a scene break and formatting");
  await a.click(".prose");
  await a.type(TEXT);
  await reads(a, "Mara said “wait” — and the tide went out.");
  await a.see(".prose .break");
  await a.press("Shift+Home");
  await a.press("Meta+b");
  await a.see(".prose strong >> The TK bell rang.");
  await a.press("Meta+z");
  await a.gone(".prose strong");
  await a.press("Meta+Shift+z");
  await a.see(".prose strong");
  await synced(a);

  step("focus mode leaves only the page, and fades every paragraph but the current one");
  await a.click(".tabs button >> Focus");
  await a.gone(".rail");
  const strengths = () =>
    a.eval(
      `new Set([...document.querySelectorAll(".prose > *")].map((one) => getComputedStyle(one).color)).size`,
    );
  await poll("faded paragraphs", async () => (await strengths()) === 2);
  equal(
    await a.eval(`document.querySelectorAll(".prose > .active").length`),
    1,
    "current paragraphs",
  );
  equal(await a.eval(`document.querySelector(".toolbar").checkVisibility()`), false, "toolbar");
  await shot(a, "focus");
  await a.press("Meta+ArrowUp");
  await poll("the first paragraph to be current", () =>
    a.eval(`document.querySelector(".prose > .active")?.textContent.startsWith("Mara")`),
  );
  await a.press("Escape");
  await a.see(".rail");
  await poll("full strength again", async () => (await strengths()) === 1);

  step("speech that breaks off closes, and an empty quote line ends the quote");
  await a.press("Meta+ArrowDown");
  await a.press("Enter");
  await a.press("Meta+Alt+4");
  await a.type('"I never--" \'Tis late.\n\nPlain.');
  await a.see(".prose blockquote >> “I never—” ’Tis late.");
  await a.see(".prose > p >> Plain.");
  await a.press("Enter");
  await a.press("Meta+Alt+4");
  await a.see(".prose blockquote:has(> br:only-child)");
  await a.press("Backspace");
  await a.gone(".prose blockquote:has(> br:only-child)");
  await synced(a);

  step("shortcuts are written with this computer's keys");
  const mac = await a.eval(`navigator.platform.startsWith("Mac")`);
  await a.see(`[aria-label="Comment (${mac ? "⇧⌘M" : "Ctrl+Shift+M"})"]`);
  await a.press("Meta+,");
  await section(a, "Shortcuts");
  await a.see(`.shortcuts div:has(dd) >> ${mac ? "⌥⌘4" : "Ctrl+Alt+4"}`);
  await shot(a, "settings");
  await a.goto(scene);
  await a.see(".prose");
  await a.click(".prose p");

  step("a second tab shows the same text and edits travel both ways");
  const url = await a.eval("location.href");
  const b = await open(context, url);
  await reads(b, "the tide went out");
  await b.click(".prose p");
  // ProseMirror undoes a jump to the start of the text within 200 ms of gaining focus.
  await sleep(250);
  await b.press("Meta+ArrowUp");
  await b.type("Dawn. ");
  await reads(a, "Dawn. Mara");

  step("edits made offline merge with edits made meanwhile");
  await b.offline(true);
  await b.eval(`window.dispatchEvent(new Event("offline"))`);
  await b.type("Cold. ");
  await a.press("Meta+ArrowDown");
  await a.type(" Twice.");
  await sleep(300);
  await b.offline(false);
  await b.eval(`window.dispatchEvent(new Event("online"))`);
  for (const page of [a, b]) {
    await reads(page, "Cold. ");
    await reads(page, "Twice.");
  }
  equal(await prose(a), await prose(b), "both tabs");

  step("a reload keeps everything");
  await synced(b);
  const before = await prose(b);
  await b.goto(url);
  await reads(b, "Twice.");
  equal(await prose(b), before, "text after a reload");
  await shot(b, "scene");
}

async function world(run) {
  const { context, open, step } = run;
  const { a, url } = await start(run, "world");
  const b = await open(context, url);

  step("world: a character is recognised in the text and has a sheet");
  await a.click('.rail [aria-label="World"]');
  await add(a, "Character", "Mara");
  await a.fill(".panel .field input[aria-label='Add name']", "Captain");
  await a.press("Enter");
  await a.see(".panel .chip >> Captain");
  await a.fill(".panel-body > label:nth-of-type(2) input", "Smuggler");
  await a.fill(".panel-body > label:nth-of-type(4) input", "34");
  await a.fill(".panel-body > label:nth-of-type(5) textarea", "Tall, with a burnt hand.");
  await attachPicture(a, "mara.png");
  await a.see(".attachments img");
  await a.see(".row .entity-type");
  await a.click(".panel .links button >> One, Harbour");
  await a.see(".prose .mention >> Mara");

  step("resting on a name opens its card without moving the text or taking the keyboard");
  const name = ".prose .mention >> Mara";
  const away = () => a.hover(".heading .title");
  const textTop = () => a.eval(`document.querySelector(".prose").getBoundingClientRect().top`);
  const top = await textTop();
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");
  await a.hover(name);
  await sleep(200);
  equal(await a.eval(`!!document.querySelector(".name-card")`), false, "a card at once");
  await a.see(".name-card >> Smuggler · age 34");
  await a.see(".name-card img");
  equal(await textTop(), top, "top of the text with a card open");
  equal(await a.eval(`document.activeElement.matches(".prose")`), true, "focus in the text");
  await shot(a, "card");
  await a.hover(".name-card .about");
  await sleep(500);
  await a.see(".name-card");
  await away();
  await a.gone(".name-card");

  step("the card in focus mode, where Escape closes only the card");
  await a.press("Meta+Shift+d");
  await a.see(".shell[data-focus]");
  await a.hover(name);
  await a.see(".name-card >> Smuggler");
  equal(await a.eval(`!!document.querySelector(".name-card .link")`), false, "Keep open");
  await shot(a, "card-focus");
  await a.press("Escape");
  await a.gone(".name-card");
  equal(await a.eval(`!!document.querySelector(".shell[data-focus]")`), true, "focus mode");
  await a.press("Escape");
  await a.gone(".shell[data-focus]");

  step("typing closes the card, and the keyboard opens it beside the caret");
  await away();
  await a.hover(name);
  await a.see(".name-card");
  await a.type(" Mara");
  await a.gone(".name-card");
  await a.press("Meta+j");
  await a.see(".name-card >> Smuggler");
  await a.press("Meta+j");
  await a.gone(".name-card");
  await a.press("Meta+j");
  for (let i = 0; i < 5; i++) await a.press("Backspace");
  await a.gone(".name-card");

  step("keep a card open beside the scene, edit it there, and go back to the scene");
  await away();
  await a.hover(name);
  await a.click(".name-card button >> Keep open");
  await a.see(".panel h2 >> Mara");
  await a.fill(".panel-body > label:nth-of-type(2) input", "Pilot");
  await a.press("Enter");
  await shot(a, "kept");
  await away();
  await a.hover(name);
  await a.see(".name-card >> Pilot · age 34");
  await away();
  await a.click('.panel [aria-label="Close"]');
  await a.see(".panel h3 >> In this text");
  await a.see(".panel .button.file");
  await a.click(".panel .links button >> Mara");
  await a.see(".panel h2 >> Mara");

  step("link with [[, then rename the character and the text follows");
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");
  await a.type(" [[");
  await a.see(".palette");
  await a.type("Mar");
  await a.press("Enter");
  await a.see(".prose .link >> Mara");
  equal((await prose(a)).includes("[["), false, "brackets left behind");
  await a.click(".tab button >> Mara");
  const titled = (title) =>
    poll(`the page of ${title}`, () =>
      a.eval(`document.querySelector(".heading .title")?.value === ${JSON.stringify(title)}`),
    );
  const rename = async (title) => {
    await a.fill(".heading .title", title);
    await a.press("Enter");
  };
  await titled("Mara");
  await rename("Marta");
  await a.see(".modal h2 >> Change Mara to Marta in your book?");
  await a.see(".modal p >> 2 places.");
  await shot(a, "renamed");
  await a.press("Escape");
  await a.gone(".modal");
  await a.see(".panel .chip >> Mara");
  await rename("Mara");
  await sleep(300);
  equal(
    await a.eval(`!!document.querySelector(".modal")`),
    false,
    "asked for a name not in the text",
  );
  await rename("Marta");
  await a.click(".modal button >> Change");
  await a.gone(".modal");
  await a.see(".panel .links small >> 2");
  await a.click(".tab button >> Harbour");
  await a.see(".prose .link >> Marta");

  step("a name two people share asks which one");
  await a.click('.rail [aria-label="World"]');
  await add(a, "Character", "Tobias");
  await a.fill(".panel .field input[aria-label='Add name']", "Marta");
  await a.press("Enter");
  await add(a, "Place", "Port Sel");
  await shot(a, "world-icons");
  await a.click(".tab button >> Harbour");
  await a.hover(".prose .ambiguous >> Marta");
  await a.see(".name-card .choice >> Marta");
  await shot(a, "card-choices");
  await a.click(".name-card .choice >> Tobias");
  await a.see(".name-card >> Also called Marta");
  await a.click(".prose .ambiguous >> Marta", { modifiers: 4 });
  await a.see('.palette [role="option"] >> Marta');
  await shot(a, "which");
  await a.click('.palette [role="option"] >> Tobias');
  await titled("Tobias");
  await a.click(".tab button >> Harbour");

  step("the card at other sizes and in the dark");
  for (const [theme, width] of [
    ["dark", 1440],
    ["light", 820],
    ["light", 390],
  ]) {
    await a.look(theme, width);
    if (width < 860 && (await a.eval(`!!document.querySelector(".panel")`)))
      await a.click('[aria-label="Show or hide the side panel"]');
    await sleep(300);
    if ((await a.eval(`!!document.querySelector(".sidebar")`)) && width < 860)
      await a.eval(`document.querySelector(".scrim").click()`);
    await away();
    await a.hover(".prose .link >> Marta");
    await a.see(".name-card >> Pilot");
    await sleep(300);
    const inside = await a.eval(`(() => {
      const box = document.querySelector(".name-card").getBoundingClientRect();
      return box.left >= 8 && box.top >= 8 && box.right <= innerWidth - 8 && box.bottom <= innerHeight - 8;
    })()`);
    equal(inside, true, `card inside a ${width} px window`);
    await shot(a, `card-${theme}-${width}`);
  }
  await away();
  await a.look("light", 1440);
  await a.eval(`localStorage.removeItem("wordy-prefs")`);
  await a.goto(url);
  await a.see(".prose");
  await showPanel(a);

  step("comment on a word");
  await a.click(".prose .link");
  await a.press("Meta+Shift+m");
  await a.see(".comments textarea");
  await a.type("Check the tide tables");
  await a.eval("document.activeElement.blur()");
  await b.see(".prose .comment");
  await b.click(".prose .comment");
  await poll("comment text", () =>
    b.eval(`document.querySelector(".comments textarea")?.value === "Check the tide tables"`),
  );
  await shot(b, "comments");
  await b.click(".comments button >> Resolve");
  await poll("the resolved comment to lose its highlight", () =>
    a.eval(
      `getComputedStyle(document.querySelector(".prose .comment")).backgroundColor === "rgba(0, 0, 0, 0)"`,
    ),
  );

  step("save a version, change the text, compare and restore");
  await a.click(".panel-tabs button >> Versions");
  await a.click(".panel button >> Save version");
  await a.see(".versions li");
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");
  await a.type(" Regrettable.");
  await a.click(".versions button >> Compare");
  await a.see(".diff ins >> Regrettable");
  await a.press("Escape");
  await a.gone(".modal");
  await a.click(".versions button >> Restore");
  await poll("restored text", async () => !(await prose(a)).includes("Regrettable"));
  await poll("restored text elsewhere", async () => !(await prose(b)).includes("Regrettable"));

  step("deleting a version asks first");
  const versions = () => a.eval(`document.querySelectorAll(".versions li").length`);
  const before = await versions();
  await a.click(".versions button >> Delete");
  await a.see(".modal >> Your current text stays as it is.");
  await shot(a, "delete-version");
  await a.click(".modal button >> Keep it");
  await a.gone(".modal");
  equal(await versions(), before, "versions kept");
  await a.click(".versions button >> Delete");
  await a.click(".modal button >> Delete version");
  await poll("one version fewer", async () => (await versions()) === before - 1);
}

async function organising(run) {
  const { browser, context, open, step } = run;
  const { a, url } = await start(run, "organising");
  const b = await open(context, url);
  step("find and replace");
  await a.click(".prose p");
  await a.press("Meta+Alt+f");
  await a.type("tide");
  await a.see(".found.current");
  await a.see(".find output >> 1 of 1");
  await a.fill('[aria-label="Find"]', "tid");
  await a.see(".find output >> No matches");
  await a.fill('[aria-label="Find"]', '"wait"');
  await a.see(".found.current >> “wait”");
  await a.fill('[aria-label="Find"]', "tide");
  await a.fill('[aria-label="Replace with"]', "water");
  await shot(a, "replace");
  await a.click(".find button >> Replace all");
  await reads(a, "the water went out");
  await a.see(".find output >> Replaced 1");
  // Changes made close together are undone together.
  await sleep(800);
  await a.fill('[aria-label="Find"]', "the");
  await a.see(".find output >> 2 of 2");
  await a.fill('[aria-label="Replace with"]', "the the");
  await a.press("Enter");
  await reads(a, "the the TK bell rang.");
  await a.see(".find output >> 1 of 3");
  await a.press("Escape");
  await a.press("Meta+z");
  await poll("the replacement to be undone", async () => (await prose(a)).includes("The TK bell"));

  step("search the project, organise, trash and restore");
  await a.press("Meta+Shift+f");
  await a.see('[aria-label="Search the project"]');
  await a.fill('[aria-label="Search the project"]', "water");
  await a.click(".result >> water");
  await a.click('.rail [aria-label="Manuscript"]');
  await menu(a, "Harbour", "Duplicate");
  await a.see(".row .name >> Harbour copy");
  await menu(a, "Harbour copy", "Move up");
  await poll("new order", async () => (await rowNames(a)) === "One,Harbour copy,Harbour");
  await a.see(".tab[data-current] >> Harbour copy");
  await menu(a, "Harbour copy", "Move to trash");
  await a.see(".trash summary >> Trash (1)");
  await a.gone(".tab >> Harbour copy");
  await a.see(".tab[data-current] >> Harbour");
  await a.click(".trash summary");
  await a.click(".trash .name >> Harbour copy");
  await a.see(".banner >> in the trash");
  await a.click(".banner button >> Restore");
  await a.gone(".trash");
  equal(await rowNames(a), "One,Harbour copy,Harbour", "order after restoring");
  await menu(a, "Harbour copy", "Move to trash");
  await a.click(".trash summary");
  await menu(a, "Harbour copy", "Delete permanently");
  await a.click(".modal button >> Delete permanently");
  await a.gone(".trash");

  step("undo a move, a rename, trashing and a new chapter");
  const said = (text) => a.see(`.toast >> ${text}`);
  const inBook = (names) =>
    poll(`${names} in the book`, () =>
      a.eval(
        `[...document.querySelectorAll(".row .name")].filter((name) => !name.closest(".trash")).map((name) => name.textContent).join() === ${JSON.stringify(names)}`,
      ),
    );
  const editing = (title) =>
    poll(`the text of ${title} to open`, () =>
      a.eval(`document.activeElement?.getAttribute("aria-label") === "Text of ${title}"`),
    );
  const undoButton = () => a.click(".toast button >> Undo");
  await reads(a, "TK bell");
  const harbour = await prose(a);
  await a.click(".prose p");
  await add(a, "Chapter", "Two");
  await inBook("One,Harbour,Two");
  await a.type("Gulls.");
  await reads(a, "Gulls.");
  await menu(a, "Two", "Move up");
  await inBook("Two,One,Harbour");
  await said("Moved “Two”.");
  await shot(a, "undo-move");
  await undoButton();
  await inBook("One,Harbour,Two");
  await said("“Two” is back where it was.");
  await a.press("Meta+Shift+z");
  await inBook("Two,One,Harbour");
  await a.click(".prose p");
  await a.press("Meta+z");
  await inBook("One,Harbour,Two");
  await reads(a, "Gulls.");
  await a.press("Meta+z");
  await poll("the text to be undone", async () => !(await prose(a)).includes("Gulls."));
  await inBook("One,Harbour,Two");
  await a.press("Meta+z");
  await inBook("One,Harbour,New chapter");
  await a.press("Meta+z");
  await inBook("One,Harbour");
  await a.see(".trash summary >> Trash (1)");
  await editing("Harbour");
  for (const count of [1, 2, 3]) {
    await a.press("Meta+Shift+z");
    await inBook(count === 1 ? "One,Harbour,New chapter" : "One,Harbour,Two");
    await editing(count === 1 ? "New chapter" : "Two");
  }
  await reads(a, "Gulls.");
  await menu(a, "Two", "Move to trash");
  await said("“Two” is in the trash.");
  await undoButton();
  await inBook("One,Harbour,Two");
  await a.see(".tab[data-current] >> Two");
  await reads(a, "Gulls.");
  await menu(a, "Two", "Move to trash");
  await a.click(".trash summary");
  await menu(a, "Two", "Delete permanently");
  await a.click(".modal button >> Delete permanently");
  await a.gone(".trash");
  await a.click(".row .name >> Harbour");
  await poll("the first scene as it was", async () => (await prose(a)) === harbour);

  step("a double click renames without opening, and one click opens");
  await a.press("Meta+0");
  await a.see(".home");
  await a.click(".row .name >> Harbour", { count: 2 });
  await a.see(".row input");
  await sleep(400);
  equal(await a.eval(`!!document.querySelector(".home")`), true, "still on Home");
  await a.press("Escape");
  await a.click(".row .name >> Harbour");
  await a.see(".prose");

  step("the sidebar unfolds to what opens, and a folded chapter then stays folded");
  const twist = `[...document.querySelectorAll(".row")].find((row) => row.textContent.includes("One")).querySelector(".twist")`;
  await a.eval(`${twist}.click()`);
  await a.gone(".row .name >> Harbour");
  await a.click('.rail [aria-label^="World"]');
  await a.click('.rail [aria-label^="Manuscript"]');
  await a.see(".row .name >> One");
  equal(await rowNames(a), "One", "rows while folded");
  await a.press("Meta+0");
  await a.see(".home");
  await a.click(".home .lead button >> Continue writing");
  await a.see(".row[data-current] .name >> Harbour");

  step("the caret comes back after a reload");
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");
  await a.press("ArrowLeft");
  await a.press("ArrowLeft");
  const caret = () =>
    a.eval(`(() => {
      const { anchorNode, anchorOffset } = getSelection();
      return document.querySelector(".prose").contains(anchorNode) && anchorNode.data?.slice(anchorOffset);
    })()`);
  const before = await caret();
  equal(before, "g.", "text after the caret");
  // The editor hears of a caret move a moment after the page does.
  await sleep(200);
  await a.goto(await a.eval("location.href"));
  await a.see(".prose");
  equal(
    await a.eval(
      `Object.entries(localStorage).some(([key, value]) => key.startsWith("wordy-places-") && JSON.parse(value).length > 0)`,
    ),
    true,
    "stored places",
  );
  await a.eval(`document.querySelector(".prose").focus()`);
  await poll("the caret", async () => (await caret()) === "g.");

  step("search finds what is on a character sheet");
  await a.click('.rail [aria-label^="World"]');
  await a.click(".sidebar-head button");
  await a.click(".menu button >> Character");
  await poll("title focus", () => a.eval(`document.activeElement?.matches(".heading .title")`));
  await a.type("Mara");
  await a.press("Enter");
  await showPanel(a);
  await a.eval(`(() => {
    const field = document.querySelector(".panel textarea");
    field.focus();
  })()`);
  await a.type("Wears a gull-feather hat.");
  await a.press("Tab");
  await synced(a);
  await a.press("Meta+Shift+f");
  await a.fill('[aria-label="Search the project"]', "feather");
  await a.see(".result >> gull-feather hat");
  await shot(a, "search-sheet");
  await a.click('.rail [aria-label^="Manuscript"]');
  await a.click(".row .name >> Harbour");
  await a.see(".prose");

  step("home is the title, the length and a way back in");
  await a.press("Meta+0");
  await a.see(".home");
  await a.see(".home .length >> 12 words");
  await a.see(".home .lead button >> Continue writing");
  await shot(a, "home");
  await a.look("light", 1440);
  await a.click(".row .name >> One");
  await a.see(".contents q >> Mara said");
  await shot(a, "chapter-light");
  await a.click(".row .name >> Harbour");
  await a.see(".prose");
  await shot(a, "scene-light");
  for (const name of [
    "Low water",
    "A long title that says what happens on the harbour wall that night",
    "Another long title about the salt road and everyone who walked it",
  ])
    await add(a, "Scene", name);
  const title = await a.eval(`(() => {
    const { clientHeight, scrollHeight, scrollWidth, clientWidth } = document.querySelector(".heading .title");
    return clientHeight > 80 && scrollHeight <= clientHeight + 4 && scrollWidth <= clientWidth;
  })()`);
  equal(title, true, "a long title wraps, and all of it shows");
  for (const theme of ["light", "dark"])
    for (const width of [1300, 1100, 1000, 900]) {
      await a.look(theme, width);
      await showPanel(a);
      await sleep(150);
      const text = await a.eval(`document.querySelector(".prose").getBoundingClientRect().width`);
      if (!(text > 310)) throw new Error(`text ${text}px wide at ${width}`);
      const inView = await a.eval(`(() => {
        const list = document.querySelector(".tab-list").getBoundingClientRect();
        const tab = document.querySelector(".tab[data-current]").getBoundingClientRect();
        return tab.left >= list.left - 1 && tab.right <= list.right + 1;
      })()`);
      equal(inView, true, `open tab in view at ${width}`);
      await shot(a, `both-panels-${theme}-${width}`);
    }
  await a.click('[aria-label="All open tabs"]');
  await a.click(".menu button >> Harbour");
  await a.see(".tab[data-current] >> Harbour");
  await a.look("light", 1440);
  await a.click(".row .name >> Harbour");
  await a.press("Meta+0");
  await a.see(".home");
  await shot(a, "home-light");
  await a.click('[aria-label^="Settings"]');
  await a.see(".settings h1");
  await shot(a, "settings-light");
  await a.click('.rail [aria-label^="Home"]');
  await a.see(".home");
  await a.look("light", 820);
  await a.click(".scrim");
  await poll("the drawer to close", () => a.eval(`!document.querySelector(".sidebar")`));
  await shot(a, "home-narrow");
  await a.click('.rail [aria-label^="Manuscript"]');
  await a.click(".row .name >> Harbour");
  await poll("opening a scene to close the drawer", () =>
    a.eval(`!!document.querySelector(".prose") && !document.querySelector(".sidebar")`),
  );
  await shot(a, "scene-narrow");
  await a.goto(APP);
  await a.see(".book .count >> 12 words");
  await shot(a, "projects-narrow");
  await a.look("light", 390);
  const fits = () =>
    a.eval(`document.documentElement.scrollWidth <= document.documentElement.clientWidth`);
  await poll("projects to fit a phone", fits);
  await shot(a, "projects-phone");
  await a.click(".book");
  await a.see(".home");
  await poll("the project to fit a phone", fits);
  await shot(a, "home-phone");
  await a.click(".home .lead button >> Continue writing");
  await a.see(".prose");
  await poll("a scene to fit a phone", fits);
  await shot(a, "scene-phone");
  await a.look("dark", 1440);
  await a.eval(`localStorage.removeItem("wordy-prefs")`);

  step("attach a picture to a scene and see it in the other tab");
  await a.goto(url);
  await a.see(".prose");
  await synced(a);
  await showPanel(a);
  await a.click(".panel-tabs button >> Sheet");
  await attachPicture(a, "map.png");
  await a.see(".attachments img");
  await showPanel(b);
  await b.click(".panel-tabs button >> Sheet");
  await b.see(".attachments img");

  step("starting a new book puts the caret in its first chapter, one item");
  await a.goto(APP);
  await a.fill(".projects form input", "Second Book");
  await a.press("Enter");
  await a.click(".home .lead button >> Start writing");
  await poll("the caret in the text", () => inText(a));
  await a.type("Rain.");
  await reads(a, "Rain.");
  await a.fill(".heading .title", "Low Water");
  await a.press("Enter");
  equal(await rowNames(a), "Low Water", "rows of a new book");
  equal(await a.eval(`!!document.querySelector(".row .twist")`), false, "an arrow on a page");
  equal(await a.eval(`!!document.querySelector(".heading .within")`), false, "a chapter above");
  await a.see(".tab[data-current] >> Low Water");
  await synced(a);
  const second = await a.eval("location.href");
  for (const [theme, width] of [
    ["light", 1440],
    ["dark", 1440],
    ["light", 900],
    ["light", 390],
  ]) {
    await a.look(theme, width);
    if (width === 390) await a.eval(`document.querySelector(".scrim").click()`);
    await sleep(200);
    await shot(a, `page-${theme}-${width}`);
  }
  await a.look("light", 1440);
  await a.click('.rail [aria-label^="Manuscript"]');

  step("a page is listed once, and searched by its chapter's name");
  await a.press("Meta+p");
  await a.see('.palette [role="option"] >> Low Water');
  equal(await a.eval(`document.querySelectorAll('.palette [role="option"]').length`), 1, "items");
  await a.press("Escape");
  await poll("the list to close", () => a.eval(`!document.querySelector("dialog")`));
  equal(
    await a.eval(`document.querySelector(".prose").getAttribute("aria-label")`),
    "Text of Low Water",
    "name of the text",
  );
  await a.press("Meta+Shift+f");
  await a.fill('[aria-label="Search the project"]', "rain");
  await a.see(".result-title >> Low Water");
  await a.click(".result >> Rain");
  await a.click('.rail [aria-label^="Manuscript"]');
  await a.press("Meta+0");
  await a.see(".home h2 >> Low Water");
  await shot(a, "home-page");
  await a.click(".home .lead button >> Continue writing");
  await reads(a, "Rain.");

  step("adding a scene opens the chapter out, and the open tab in another window stays put");
  await b.goto(second);
  await reads(b, "Rain.");
  await menu(a, "Low Water", "Add scene");
  await rows(a, "Low Water,Scene 1,Scene 2");
  await poll("the caret in the new scene", () => inText(a));
  await a.type("Later that night.");
  await b.see(".tab[data-current] >> Scene 1");
  await reads(b, "Rain.");
  equal(await b.eval("location.href"), second, "address of the other window");
  for (const [theme, width] of [
    ["light", 1440],
    ["dark", 1440],
    ["light", 900],
    ["light", 390],
  ]) {
    await a.look(theme, width);
    if (width === 390) await a.eval(`document.querySelector(".scrim").click()`);
    await sleep(200);
    await shot(a, `two-scenes-${theme}-${width}`);
  }
  await a.look("light", 1440);
  await a.click('.rail [aria-label^="Manuscript"]');
  await a.fill(".heading .title", "The boat");
  await a.press("Enter");
  await rows(a, "Low Water,Scene 1,The boat");
  await a.click(".heading .title");
  await a.eval(`document.activeElement.select()`);
  await a.press("Backspace");
  await sleep(900);
  equal(await rowNames(a), "Low Water,Scene 1,The boat", "rows while the title is empty");
  await a.press("Enter");
  await rows(a, "Low Water,Scene 1,Scene 2");
  await a.click(".row .name >> Low Water");
  await a.see(".contents button >> Scene 2");
  await shot(a, "chapter-two-scenes");

  step("back to one unnamed scene, the chapter folds into a page, open list and all");
  await menu(a, "Scene 2", "Move to trash");
  await rows(a, "Low Water,Untitled scene");
  await reads(a, "Rain.");
  equal(await a.eval("location.href"), second, "address of the page");
  await b.see(".tab[data-current] >> Low Water");
  await a.fill(".heading .title", "High Water");
  await a.press("Enter");
  await b.see(".row .name >> High Water");

  step("a scene dropped on a page joins it, and a chapter dropped on one goes beside it");
  await add(a, "Chapter", "Two");
  await menu(a, "Two", "Add scene");
  await a.see(".tab[data-current] >> Scene 2");
  await a.type("Moved.");
  const drag = (from, onto) =>
    a.eval(`(async () => {
      const row = (name) => [...document.querySelectorAll(".row")].find((one) => one.querySelector(".name")?.textContent === name);
      const [from, onto] = [row(${JSON.stringify(from)}), row(${JSON.stringify(onto)})];
      const box = onto.getBoundingClientRect();
      const send = (to, type) => to.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: new DataTransfer(), clientX: box.left + 40, clientY: box.top + box.height * 0.6 }));
      send(from, "dragstart");
      send(onto, "dragover");
      await new Promise((done) => setTimeout(done, 100));
      send(onto, "drop");
      send(from, "dragend");
    })()`);
  await drag("Two", "High Water");
  await sleep(300);
  equal(
    await rowNames(a),
    "High Water,Two,Scene 1,Scene 2,Untitled scene",
    "rows after dropping a chapter on a page",
  );
  await drag("Scene 2", "High Water");
  await rows(a, "High Water,Scene 1,Scene 2,Two,Untitled scene");
  await reads(a, "Moved.");
  await menu(a, "Scene 2", "Move to trash");
  await rows(a, "High Water,Two,Untitled scene,Untitled scene");
  await a.click(".row .name >> High Water");
  await reads(a, "Rain.");
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");

  step("the scroll position comes back after a reload");
  await a.type("\n".repeat(60));
  await synced(a);
  await a.eval(`document.querySelector(".page-scroll").scrollTop = 700`);
  await a.goto(await a.eval("location.href"));
  await poll("the scroll position", () =>
    a.eval(`Math.abs(document.querySelector(".page-scroll")?.scrollTop - 700) < 3`),
  );
  await synced(a);
  await a.goto(url);
  await a.see(".prose");

  step("a reader can open the project but not change it");
  const projectId = new URL(url).pathname.split("/")[3];
  const reader = await open(await browser.context());
  await alone(async () => {
    const since = Date.now();
    const invited = await a.eval(`fetch("/api/projects/${projectId}/invitations", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ email: "e2e-web-reader-${STAMP}@example.test", role: "reader" }),
  }).then((response) => response.status)`);
    equal(invited, 200, "invitation");
    await reader.goto(await mailWith(/https?:\/\/\S+\/invite\/\S+/, since));
    const asked = Date.now();
    await reader.click("form button[type=submit]");
    await reader.goto(await mailWith(/https?:\/\/\S+magic-link\/verify\S+/, asked));
  });
  await poll("passkey page", () => reader.eval(`location.pathname === "/account/passkey"`));
  await addPasskey(reader);
  await reader.click("form button[type=submit]");
  await poll("joined", () => reader.eval(`document.body.innerText.includes("You are in")`));
  await reader.goto(url);
  await reads(reader, "the water went out");
  await reader.see(".status >> View only");
  equal(await reader.eval(`!!document.querySelector(".toolbar")`), false, "reader's toolbar");

  step("a reader gets the card, and a sheet they can only read");
  await a.click('.rail [aria-label="World"]');
  await add(a, "Character", "Mara");
  await reader.hover(".prose .mention >> Mara");
  await reader.see(".name-card >> gull-feather hat");
  await reader.click(".name-card button >> Keep open");
  await reader.see(".panel h2 >> Mara");
  await reader.see(".panel select:disabled");
  equal(
    await reader.eval(`!!document.querySelector(".panel :is(input, textarea):not([readonly])")`),
    false,
    "a field the reader could type in",
  );
  await shot(reader, "reader-kept");
  await a.click(".tab button >> Harbour");
  await a.see(".prose .mention >> Mara");
  equal(
    await reader.eval(`document.querySelector(".prose").contentEditable`),
    "false",
    "reader's text is editable",
  );
  await reader.press("Meta+f");
  await reader.fill('[aria-label="Find"]', "wat");
  await reader.see(".find output >> 1 of 1");
  equal(
    await reader.eval(`!!document.querySelector('[aria-label="Replace with"]')`),
    false,
    "replace",
  );
  await reader.press("Escape");
  await reader.press("Meta+,");
  await section(reader, "Shortcuts");
  await reader.see(".shortcuts dd >> Search the project");
  let settings = await reader.eval(`document.querySelector(".settings").innerText`);
  await section(reader, "Account");
  await reader.see(".settings p >> Shared with you to read");
  settings += await reader.eval(`document.querySelector(".settings").innerText`);
  for (const offer of ["Replace on this page", "Share this project"])
    equal(settings.includes(offer), false, `reader is offered "${offer}"`);
  await shot(reader, "settings-reader");
  await reader.goto(url);
  await reads(reader, "the water went out");
  await a.click(".prose p");
  await a.press("Meta+ArrowDown");
  await a.type(" Still here.");
  await reads(reader, "Still here.");

  step("an address nobody has used creates nothing");
  await a.goto(`${APP}/p/01ARZ3NDEKTSV4RRFFQ69G5FAV`);
  await a.see(".notice >> no project at this address");

  step("signing out stops this browser opening stored projects without the server");
  equal(await reader.eval(`!!localStorage.getItem("wordy-account")`), true, "account remembered");
  await reader.goto(`${new URL(APP).origin}/account`);
  await reader.click('form[action="/logout"] button');
  await poll("the front page", () => reader.eval(`location.pathname === "/"`));
  equal(await reader.eval(`localStorage.getItem("wordy-account")`), null, "account after sign-out");
  await reader.send("Network.enable");
  await reader.send("Network.setBlockedURLs", { urls: ["*/api/*"] });
  await reader.goto(APP);
  await reader.see("body");
  await sleep(1500);
  equal(await reader.eval(`!!document.querySelector(".book")`), false, "projects after sign-out");
}

async function matching({ context, open, step }) {
  const { a, url } = await start({ context, open }, "matching");
  const look = async (name) => {
    for (const [theme, width] of [
      ["light", 1440],
      ["dark", 1440],
      ["light", 700],
    ]) {
      await a.look(theme, width);
      if (width === 700) await a.click(".scrim");
      await sleep(300);
      await shot(a, `settings-${name}-${theme}-${width}`);
    }
    await a.look("light", 1440);
    await a.click('[aria-label*="sidebar"]');
  };

  step("every settings section opens, and Settings goes back to where you were");
  await a.press("Meta+,");
  for (const name of [
    "Account",
    "Export",
    "Appearance",
    "Text",
    "Project",
    "Shortcuts",
    "Updates",
    "Advanced",
  ]) {
    await section(a, name);
    await sleep(400);
    await look(name.toLowerCase());
  }
  await a.click(".button >> Back to the project");
  await a.see(".tab[data-current] >> Harbour");

  step("the account section knows this browser and lists what is linked");
  await a.press("Meta+,");
  await section(a, "Account");
  await a.see(".settings p >> Signed in as e2e-web-matching");
  await a.see(".listing small >> this browser");
  equal(
    await a.eval(`!!document.querySelector(".listing button")`),
    false,
    "removing this browser",
  );

  step("export the book in every format, and back it up");
  await section(a, "Export");
  await a.see("[data-counts] >> 1 chapter, 1 scene");
  await a.fill(".settings .field input", "Low Water");
  await a.press("Enter");
  await catchSaves(a);
  for (const [button, name, starts] of [
    ["Word", "Low Water.docx", "PK\u0003\u0004"],
    ["ePub", "Low Water.epub", "PK\u0003\u0004"],
    ["PDF", "Low Water.pdf", "%PDF"],
    ["Markdown", "Low Water.md", "# Lo"],
    ["Back up project", "The Salt Road.zip", "PK\u0003\u0004"],
  ]) {
    await a.click(`.settings .button:not(:disabled) >> ${button}`);
    await saves(a, name, starts);
  }

  step("themes change the colours, light and dark, and are remembered");
  await section(a, "Appearance");
  const plain = await paper(a);
  for (const family of ["Catppuccin", "High contrast", "Default"]) {
    await a.click(`.themes label >> ${family}`);
    await shot(a, `theme-${family}-light`);
    await a.look("dark", 1440);
    await shot(a, `theme-${family}-dark`);
    await a.look("light", 1440);
  }
  await a.click(".themes label >> Catppuccin");
  await poll("other colours", async () => (await paper(a)) !== plain);
  const catppuccin = await paper(a);
  await a.goto(url);
  await a.see(".prose");
  equal(await paper(a), catppuccin, "the theme after a reload");
  await shot(a, "page-catppuccin");
  await a.press("Meta+Alt+t");
  await poll("dark", async () => (await paper(a)) !== catppuccin);
  await shot(a, "page-catppuccin-dark");
  await a.click('[aria-label^="Switch to light"]');
  await poll("light", async () => (await paper(a)) === catppuccin);

  step("the text settings change the page, and go back");
  await a.press("Meta+,");
  await section(a, "Text");
  const style = (name) => a.eval(`getComputedStyle(document.querySelector(".prose")).${name}`);
  const before = await style("lineHeight");
  await a.eval(`(() => {
    const spacing = [...document.querySelectorAll(".settings label")]
      .find((label) => label.textContent.includes("Line spacing")).querySelector("input");
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(spacing, "2.2");
    spacing.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await poll("wider lines", async () => (await style("lineHeight")) !== before);
  await a.click(".button >> Reset to defaults");
  await poll("the usual lines", async () => (await style("lineHeight")) === before);

  step("add a theme and a font, and refuse files that are neither");
  await section(a, "Advanced");
  await addFile(a, "Add themes", "broken.json", btoa("{"));
  await a.see('.settings [role="alert"] >> broken.json');
  const theme = readFileSync(
    join(import.meta.dirname, "../../crates/wordy-app/themes/catppuccin.json"),
    "utf8",
  ).replace(/"name": *"Catppuccin"/, '"name": "Harbour lights"');
  await addFile(a, "Add themes", "harbour.json", btoa(unescape(encodeURIComponent(theme))));
  await a.see(".listing li >> Harbour lights");
  await addFile(a, "Add fonts", "not-a-font.ttf", btoa("hello"));
  await a.see('.settings [role="alert"] >> not-a-font.ttf');
  const font = readFileSync(
    join(import.meta.dirname, "../../assets/fonts/LibertinusSerif-Italic.otf"),
  );
  await addFile(a, "Add fonts", "Mine.otf", font.toString("base64"));
  await a.see(".listing small >> Mine.otf");
  await shot(a, "settings-advanced-filled");
  await section(a, "Appearance");
  await a.see(".themes label >> Harbour lights");
  await a.goto(url);
  await a.see(".prose");
  await a.press("Meta+,");
  await section(a, "Advanced");
  await a.see(".listing small >> Mine.otf");
  await a.click('.listing [aria-label="Remove Harbour lights"]');
  await a.gone(".listing li >> Harbour lights");

  step("the command list finds and runs commands, and shows their keys");
  await a.goto(url);
  await a.see(".prose");
  await a.press("Meta+p");
  await a.type(">foc");
  await a.see('.palette [role="option"] >> Focus mode');
  await shot(a, "commands");
  await a.eval(`document.querySelector('.palette input').select()`);
  await a.type(">home");
  await a.press("Enter");
  await a.see(".home");

  step("make a picture of the paragraph being written");
  await a.goto(url);
  await a.see(".prose");
  await catchSaves(a);
  await a.click(".prose p");
  await a.click('[aria-label="Picture of the selection"]');
  await a.click(".menu button >> Wide, dark");
  const picture = await poll("the picture", () => a.eval("saved[0]"), 20_000);
  equal(/^snippet-\d{8}-\d{6}\.png$/.test(picture.name), true, `picture name ${picture.name}`);
  equal(picture.starts.slice(1), "PNG", "how the picture starts");

  step("list only the scenes that mention someone");
  await a.goto(url);
  await add(a, "Chapter", "Two");
  await a.click('.rail [aria-label^="World"]');
  await add(a, "Character", "Mara");
  await showPanel(a);
  await a.click(".panel button >> Show 1 scene in Manuscript");
  await a.see(".only >> Mentions Mara");
  await rows(a, "One,Harbour");
  await shot(a, "mentions");
  await a.click('[aria-label="Show the whole book again"]');
  await rows(a, "One,Harbour,Two");

  step("the keyboard trashes a row and moves between pages");
  await a.click(".row .name >> Two");
  await a.see(".tab[data-current] >> Two");
  await a.press("Meta+Alt+ArrowUp");
  await a.see(".tab[data-current] >> Harbour");
  await a.press("Meta+e");
  const onRow = (name) =>
    poll(`focus on ${name}`, () =>
      a.eval(`document.activeElement?.querySelector(".name")?.textContent === "${name}"`),
    );
  await onRow("Harbour");
  await a.press("ArrowDown");
  await onRow("Two");
  await a.press("Delete");
  await a.see(".trash summary");
  await a.press("Meta+z");
  await rows(a, "One,Harbour,Two");

  step("Enter on New project goes to the form for one");
  await a.press("Meta+,");
  await section(a, "Project");
  await a.click(".button >> New project…");
  await a.see(".projects form input");
  await poll("the name field focused", () =>
    a.eval(`document.activeElement?.matches(".projects form input")`),
  );
}

const scenarios = { writing, world, organising, matching };
const only = process.argv.slice(2);
const browser = await launch();

async function run([name, scenario]) {
  const pages = [];
  const step = (message) => console.log(`• ${name}: ${message}`);
  const open = async (context, url) => {
    const page = await context.page(url);
    pages.push(page);
    return page;
  };
  try {
    await scenario({ browser, context: await browser.context(), open, step });
    for (const page of pages) {
      // Going offline and being signed out are part of the test.
      const errors = page.errors.filter(
        (error) =>
          !/ERR_INTERNET_DISCONNECTED|ERR_BLOCKED_BY_CLIENT|Failed to fetch|WebSocket|401|403|passkey/.test(
            error,
          ),
      );
      if (errors.length) throw new Error(`errors in the page:\n${errors.join("\n")}`);
    }
  } catch (error) {
    process.exitCode = 1;
    console.error(`✗ ${name}: ${error.message}`);
    for (const [index, page] of pages.entries()) {
      await shot(page, `failed-${name}-${index}`).catch(() => {});
      const focused = await page
        .eval(`document.activeElement?.outerHTML.slice(0, 200)`)
        .catch(() => undefined);
      console.error(`  page ${index}, focus on: ${focused}`);
      const text = await page.eval(`document.body.innerText.slice(0, 600)`).catch(() => undefined);
      console.error(`  page ${index}, showing: ${JSON.stringify(text)}`);
      for (const error of page.errors.slice(-3)) console.error(`  page ${index}: ${error}`);
    }
  }
}

try {
  await Promise.all(
    Object.entries(scenarios)
      .filter(([name]) => !only.length || only.includes(name))
      .map(run),
  );
  if (!process.exitCode) console.log("all good");
} finally {
  await browser.close();
}

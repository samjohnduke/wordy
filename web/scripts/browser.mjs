import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const MAC_CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const CHROME = process.env.CHROME ?? (existsSync(MAC_CHROME) ? MAC_CHROME : "chromium");

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function poll(what, check, timeout = 10_000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try {
      last = await check();
      if (last) return last;
    } catch (error) {
      last = error;
    }
    await sleep(50);
  }
  throw new Error(`timed out waiting for ${what} (last: ${last})`);
}

export async function launch() {
  const profile = mkdtempSync(join(tmpdir(), "wordy-web-"));
  const child = spawn(
    CHROME,
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--window-size=1440,900",
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  const url = await new Promise((resolve, reject) => {
    let log = "";
    child.on("error", reject);
    child.on("exit", () => reject(new Error(`Chrome exited: ${log}`)));
    child.stderr.on("data", (chunk) => {
      log += chunk;
      const found = /DevTools listening on (\S+)/.exec(log);
      if (found) resolve(found[1]);
    });
  });
  const socket = new WebSocket(url);
  await new Promise((resolve) => socket.addEventListener("open", resolve, { once: true }));

  let nextId = 0;
  const pending = new Map();
  const sessions = new Map();
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id) {
      const { resolve, reject, method } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) reject(new Error(`${method}: ${message.error.message}`));
      else resolve(message.result);
    } else sessions.get(message.sessionId)?.(message);
  });
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++nextId;
      pending.set(id, { resolve, reject, method });
      socket.send(JSON.stringify({ id, method, params, sessionId }));
    });

  return {
    async context() {
      const { browserContextId } = await send("Target.createBrowserContext");
      return {
        page: async (address) => {
          const { targetId } = await send("Target.createTarget", {
            url: "about:blank",
            browserContextId,
          });
          const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
          const page = new Page((method, params) => send(method, params, sessionId));
          sessions.set(sessionId, (event) => page.onEvent(event));
          await page.start();
          if (address) await page.goto(address);
          return page;
        },
      };
    },
    async close() {
      child.removeAllListeners("exit");
      const exited = new Promise((resolve) => child.once("exit", resolve));
      child.kill();
      await exited;
      rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
    },
  };
}

const KEYS = {
  Enter: { code: "Enter", windowsVirtualKeyCode: 13, text: "\r" },
  Backspace: { code: "Backspace", windowsVirtualKeyCode: 8 },
  Delete: { code: "Delete", windowsVirtualKeyCode: 46 },
  Escape: { code: "Escape", windowsVirtualKeyCode: 27 },
  Tab: { code: "Tab", windowsVirtualKeyCode: 9 },
  ArrowLeft: { code: "ArrowLeft", windowsVirtualKeyCode: 37 },
  ArrowUp: { code: "ArrowUp", windowsVirtualKeyCode: 38 },
  ArrowRight: { code: "ArrowRight", windowsVirtualKeyCode: 39 },
  ArrowDown: { code: "ArrowDown", windowsVirtualKeyCode: 40 },
  Home: { code: "Home", windowsVirtualKeyCode: 36 },
  End: { code: "End", windowsVirtualKeyCode: 35 },
  ",": { code: "Comma", windowsVirtualKeyCode: 188 },
};
// macOS text commands, which synthetic key events don't trigger by themselves.
const COMMANDS = {
  "Meta+ArrowUp": "moveToBeginningOfDocument",
  "Meta+ArrowDown": "moveToEndOfDocument",
};
const MODIFIERS = { Alt: 1, Ctrl: 2, Meta: 4, Shift: 8 };

export class Page {
  constructor(send) {
    this.send = send;
    this.errors = [];
  }

  onEvent({ method, params }) {
    if (method === "Runtime.exceptionThrown") {
      const details = params.exceptionDetails;
      this.errors.push(details.exception?.description ?? details.text);
    } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
      this.errors.push(params.args.map((arg) => arg.description ?? arg.value).join(" "));
    } else if (method === "Log.entryAdded" && params.entry.level === "error") {
      this.errors.push(`${params.entry.text} ${params.entry.url ?? ""}`);
    } else if (method === "Page.javascriptDialogOpening") {
      this.errors.push(`a ${params.type} dialog opened`);
      this.send("Page.handleJavaScriptDialog", { accept: true }).catch(() => {});
    }
  }

  async start() {
    for (const domain of ["Page", "Runtime", "Log", "Network", "DOM"])
      await this.send(`${domain}.enable`);
    await this.send("Emulation.setDeviceMetricsOverride", {
      width: 1440,
      height: 900,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await this.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  }

  async look(theme, width) {
    await this.send("Emulation.setEmulatedMedia", {
      features: [{ name: "prefers-color-scheme", value: theme }],
    });
    await this.send("Emulation.setDeviceMetricsOverride", {
      width,
      height: 900,
      deviceScaleFactor: 1,
      mobile: false,
    });
  }

  async goto(url) {
    await this.send("Page.navigate", { url });
    await sleep(50);
    await poll(`load of ${url}`, () => this.eval("document.readyState === 'complete'"));
  }

  async eval(expression) {
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (exceptionDetails)
      throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }

  /** `find` is a CSS selector, optionally followed by ` >> text` to match on visible text. */
  locate(find) {
    const [selector, text] = find.split(" >> ");
    return `[...document.querySelectorAll(${JSON.stringify(selector)})].find((el) => {
      const box = el.getBoundingClientRect();
      return box.width && box.height && ${text ? `el.textContent.trim().includes(${JSON.stringify(text)})` : "true"};
    })`;
  }

  see(find, timeout) {
    return poll(`"${find}"`, () => this.eval(`!!(${this.locate(find)})`), timeout);
  }

  gone(find, timeout) {
    return poll(`"${find}" to go`, () => this.eval(`!(${this.locate(find)})`), timeout);
  }

  text(find) {
    return this.eval(`(${this.locate(find)})?.textContent`);
  }

  async hover(find) {
    await this.see(find);
    const at = await this.eval(`(() => {
      const el = ${this.locate(find)};
      el.scrollIntoView({ block: "nearest" });
      const box = el.getBoundingClientRect();
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    })()`);
    await this.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
    return at;
  }

  async click(find, { button = "left", count = 1, modifiers = 0 } = {}) {
    const at = await this.hover(find);
    for (let clickCount = 1; clickCount <= count; clickCount++) {
      const event = { ...at, button, clickCount, modifiers };
      await this.send("Input.dispatchMouseEvent", { type: "mousePressed", ...event });
      await this.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...event });
    }
  }

  async type(text) {
    for (const char of text) {
      if (char === "\n") await this.press("Enter");
      else await this.send("Input.dispatchKeyEvent", { type: "char", text: char });
    }
  }

  /** For example `press("Meta+Shift+x")`. */
  async press(chord) {
    const parts = chord.split("+");
    const key = parts.pop();
    const modifiers = parts.reduce((sum, name) => sum | MODIFIERS[name], 0);
    const known = KEYS[key] ?? {
      code: /\d/.test(key) ? `Digit${key}` : `Key${key.toUpperCase()}`,
      windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0),
      ...(modifiers & ~MODIFIERS.Shift ? {} : { text: key }),
    };
    const commands = COMMANDS[chord] ? [COMMANDS[chord]] : [];
    const event = { key, modifiers, commands, ...known };
    await this.send("Input.dispatchKeyEvent", {
      type: event.text ? "keyDown" : "rawKeyDown",
      ...event,
    });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...event, text: undefined });
  }

  async fill(find, value) {
    await this.click(find);
    await this.eval(`document.activeElement.select?.()`);
    await this.type(value);
  }

  async offline(offline) {
    await this.send("Network.emulateNetworkConditions", {
      offline,
      latency: 0,
      downloadThroughput: -1,
      uploadThroughput: -1,
    });
  }

  async screenshot(path) {
    // Chrome never finishes a screenshot of a tab in the background.
    await this.send("Page.bringToFront");
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(path, Buffer.from(data, "base64"));
  }
}

#!/usr/bin/env node
// Write and sign wordy-update.json, which installed copies of Wordy read to
// find a new version (crates/wordy-update/src/feed.rs).
//
//   UPDATE_SIGNING_KEY=<PEM> node packaging/update-manifest.mjs <version> <dir>
//
// <dir> holds the release archives; the file is written there too.
import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ARCHIVES = {
  "macos-aarch64": "Wordy-macos-arm64.zip",
  "linux-x86_64": "wordy-linux-x86_64.tar.gz",
  "windows-x86_64": "wordy-windows-x86_64.zip",
};

const [version, dir] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version ?? "") || !dir) {
  console.error("usage: update-manifest.mjs <version> <dir>");
  process.exit(2);
}
if (!process.env.UPDATE_SIGNING_KEY) {
  console.error("UPDATE_SIGNING_KEY is not set");
  process.exit(1);
}

const key = createPrivateKey(process.env.UPDATE_SIGNING_KEY);
const publicKey = createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32).toString("hex");
const expected =
  process.env.WORDY_UPDATE_PUBLIC_KEY ??
  readFileSync(new URL("../crates/wordy-update/update-key.pub", import.meta.url), "utf8").trim();
if (publicKey !== expected) {
  console.error("UPDATE_SIGNING_KEY does not match crates/wordy-update/update-key.pub: no installed copy would accept this release");
  process.exit(1);
}

const assets = {};
for (const [platform, name] of Object.entries(ARCHIVES)) {
  const bytes = readFileSync(join(dir, name));
  assets[platform] = { name, sha256: createHash("sha256").update(bytes).digest("hex"), size: bytes.length };
}
const manifest = JSON.stringify({ version, assets });
const signature = sign(null, Buffer.from(manifest), key).toString("hex");
writeFileSync(join(dir, "wordy-update.json"), JSON.stringify({ manifest, signature }) + "\n");
console.log(manifest);

// node --test scripts/release.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { STABLE_DMG, STABLE_SETUP, addWindows, archiveName, dmgName, handIdentity, manifest, minisignKeyId, onlyDeveloperId, pubkeyLooksReal, setupName, tagProblem, versions, windowsEntry } from "./release.mjs";

const files = (pkg, cargo, tauri) => ({
  pkg: JSON.stringify({ name: "ruddy", version: pkg }),
  cargo: `[package]\nname = "ruddy"\nversion = "${cargo}"\n\n[dependencies]\nserde = { version = "1" }\n`,
  tauri: JSON.stringify({ productName: "ruddy", version: tauri }),
});

test("the three files' versions are read, Cargo's from [package] only", () => {
  assert.deepEqual(versions(files("0.1.1", "0.1.1", "0.1.1")), { "package.json": "0.1.1", "Cargo.toml": "0.1.1", "tauri.conf.json": "0.1.1" });
});

test("a tag must be vX.Y.Z and match every file", () => {
  assert.equal(tagProblem("v0.1.1", versions(files("0.1.1", "0.1.1", "0.1.1"))), null);
  assert.match(tagProblem("0.1.1", versions(files("0.1.1", "0.1.1", "0.1.1"))), /not a tag/);
  assert.match(tagProblem("v0.1.1-beta", versions(files("0.1.1", "0.1.1", "0.1.1"))), /not a tag/);
  assert.match(tagProblem("v0.1.1", versions(files("0.1.1", "0.1.0", "0.1.1"))), /Cargo\.toml \(0\.1\.0\)/);
});

test("latest.json names the version, its notes and the signed archive", () => {
  const latest = manifest({ version: "0.1.1", signature: "c2lnbmF0dXJl\n", pubDate: "2026-12-10T00:00:00.000Z" });
  assert.deepEqual(latest, {
    version: "0.1.1",
    notes: "https://github.com/Rika321/ruddy-app/releases/tag/v0.1.1",
    pub_date: "2026-12-10T00:00:00.000Z",
    platforms: {
      "darwin-aarch64": {
        signature: "c2lnbmF0dXJl",
        url: "https://github.com/Rika321/ruddy-app/releases/download/v0.1.1/ruddy_0.1.1_aarch64.app.tar.gz",
      },
    },
  });
});

test("latest.json refuses what an installed copy could not use", () => {
  assert.throws(() => manifest({ version: "0.1", signature: "x" }), /MAJOR/);
  assert.throws(() => manifest({ version: "0.1.1", signature: "  " }), /signature/);
  assert.throws(() => manifest({ version: "0.1.1", signature: "x", repo: "nope" }), /owner\/name/);
});

test("asset names match what Tauri makes and what the README links", () => {
  assert.equal(dmgName("0.1.1"), "ruddy_0.1.1_aarch64.dmg");
  assert.equal(archiveName("0.1.1"), "ruddy_0.1.1_aarch64.app.tar.gz");
  assert.equal(STABLE_DMG, "ruddy_aarch64.dmg");
});

test("only a real minisign public key passes for the updater", () => {
  assert.equal(pubkeyLooksReal("UPDATER_PUBLIC_KEY"), false);
  assert.equal(pubkeyLooksReal(""), false);
  const made = Buffer.from("untrusted comment: minisign public key: 3DBE1722FCFE006B\nRWRrAP78Ihe+PZ3OgBraqV1NGZwFjuMw9O8FPaPqaq2qU6tKExfbynMc\n").toString("base64");
  assert.equal(pubkeyLooksReal(made), true);
});

test("a signature's key ID is compared with the public key's", () => {
  const id = Buffer.from("0123456789abcdef", "hex");
  const pub = Buffer.from(`untrusted comment: minisign public key\n${Buffer.concat([Buffer.from("Ed"), id, Buffer.alloc(32)]).toString("base64")}\n`).toString("base64");
  const sig = Buffer.from(`untrusted comment: signature from tauri secret key\n${Buffer.concat([Buffer.from("ED"), id, Buffer.alloc(64)]).toString("base64")}\ntrusted comment: x\nabc\n`).toString("base64");
  assert.equal(minisignKeyId(pub), "0123456789abcdef");
  assert.equal(minisignKeyId(sig), minisignKeyId(pub));
});

const listed = (...names) => `${names.map((name, i) => `  ${i + 1}) ${String(i).repeat(40)} "${name}"`).join("\n")}\n     ${names.length} valid identities found\n`;
const MINE = "Developer ID Application: Some One (ABCDE12345)";

test("a build by hand is signed with the keychain's one Developer ID", () => {
  assert.equal(onlyDeveloperId(listed(MINE)), MINE);
  assert.equal(onlyDeveloperId(listed("Apple Development: some@one.dev (XYZ)", MINE)), MINE);
  // None, or no telling which: ad hoc, as tauri.macos.conf.json has it.
  assert.equal(onlyDeveloperId(listed()), null);
  assert.equal(onlyDeveloperId(listed("Apple Development: some@one.dev (XYZ)")), null);
  assert.equal(onlyDeveloperId(listed(MINE, "Developer ID Application: Other (FGHIJ67890)")), null);
  assert.equal(onlyDeveloperId(""), null);
});

test("the keychain is not looked at in CI, for a release, or when the build says who signs", () => {
  assert.equal(handIdentity({}, () => listed(MINE)), MINE);
  const never = () => assert.fail("looked in the keychain");
  for (const env of [{ CI: "true" }, { RUDDY_RELEASE: "1" }, { APPLE_CERTIFICATE: "x" }, { APPLE_SIGNING_IDENTITY: "-" }, { APPLE_SIGNING_IDENTITY: MINE }]) {
    assert.equal(handIdentity(env, never), null);
  }
});

test("Windows joins latest.json with its installer, for the same version only", () => {
  const latest = manifest({ version: "0.1.5", signature: "mac", pubDate: "2026-12-12T00:00:00.000Z" });
  const entry = windowsEntry({ version: "0.1.5", signature: "win\n" });
  assert.deepEqual(entry, { signature: "win", url: "https://github.com/Rika321/ruddy-app/releases/download/v0.1.5/ruddy_0.1.5_x64-setup.exe" });
  const both = addWindows(latest, entry);
  assert.deepEqual(Object.keys(both.platforms), ["darwin-aarch64", "windows-x86_64"]);
  assert.equal(both.platforms["darwin-aarch64"].signature, "mac");
  assert.throws(() => addWindows(latest, windowsEntry({ version: "0.1.4", signature: "win" })), /not for 0\.1\.5/);
  assert.throws(() => windowsEntry({ version: "0.1.5", signature: " " }), /signature/);
  assert.equal(setupName("0.1.5"), "ruddy_0.1.5_x64-setup.exe");
  assert.equal(STABLE_SETUP, "ruddy_x64-setup.exe");
});

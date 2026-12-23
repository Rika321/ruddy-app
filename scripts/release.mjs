// Ruddy's releases, as Mallard makes them (docs/RELEASING.md).
//
//   node scripts/release.mjs version 0.1.1   set the version in package.json, Cargo.toml and tauri.conf.json
//   node scripts/release.mjs check v0.1.1    a tag must name the version all three files carry
//   node scripts/release.mjs build           build, sign, notarize, check, and lay out what a release holds
//   node scripts/release.mjs build-windows   build the Windows installer (not code-signed), sign it for the updater
//   node scripts/release.mjs add-windows <latest.json> <windows-x86_64.json>
//                                            add the Windows installer to a latest.json
//
// `build` signs the updater archive when TAURI_SIGNING_PRIVATE_KEY is set, and
// with RUDDY_RELEASE=1 (the release workflow) it insists on everything a release
// needs: the updater key, a Developer ID, notarization of the app and the DMG, and
// the real dictation helper. What it makes goes to src-tauri/target/release/bundle/release/.
// By hand on a Mac with one Developer ID in its keychain, `build` signs with that one;
// APPLE_SIGNING_IDENTITY=- makes it ad hoc all the same.

import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const REPO = "Rika321/ruddy-app";
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const PACKAGE = join(ROOT, "package.json");
const CARGO = join(ROOT, "src-tauri", "Cargo.toml");
const CARGO_LOCK = join(ROOT, "src-tauri", "Cargo.lock");
const TAURI = join(ROOT, "src-tauri", "tauri.conf.json");
const BUNDLE = join(ROOT, "src-tauri", "target", "release", "bundle");
const SEMVER = /^\d+\.\d+\.\d+$/;

/** The version each of the three files carries. */
export function versions(files = { pkg: readFileSync(PACKAGE, "utf8"), cargo: readFileSync(CARGO, "utf8"), tauri: readFileSync(TAURI, "utf8") }) {
  return {
    "package.json": JSON.parse(files.pkg).version,
    "Cargo.toml": /^\[package\][\s\S]*?^version = "([^"]+)"/m.exec(files.cargo)?.[1] ?? null,
    "tauri.conf.json": JSON.parse(files.tauri).version,
  };
}

/** Why a tag cannot be released, or null when it can. */
export function tagProblem(tag, found) {
  if (!/^v\d+\.\d+\.\d+$/.test(tag)) return `${tag} is not a tag of the form v1.2.3.`;
  const wrong = Object.entries(found).filter(([, version]) => `v${version}` !== tag);
  if (wrong.length) return `${tag} does not match ${wrong.map(([file, version]) => `${file} (${version})`).join(", ")}.`;
  return null;
}

/** The file installed copies read: the newest version, and where its signed archive is. */
export function manifest({ version, signature, pubDate = new Date().toISOString(), repo = REPO }) {
  if (!SEMVER.test(version)) throw new Error(`${version} is not MAJOR.MINOR.PATCH.`);
  if (!signature || !signature.trim()) throw new Error("The updater archive has no signature.");
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error(`${repo} is not owner/name.`);
  return {
    version,
    notes: `https://github.com/${repo}/releases/tag/v${version}`,
    pub_date: pubDate,
    platforms: {
      "darwin-aarch64": {
        signature: signature.trim(),
        url: `https://github.com/${repo}/releases/download/v${version}/${archiveName(version)}`,
      },
    },
  };
}

/** A minisign public key as Tauri writes it: base64 of two text lines, the second the key. */
export function pubkeyLooksReal(pubkey) {
  try {
    const text = Buffer.from(pubkey, "base64").toString("utf8");
    return text.startsWith("untrusted comment: minisign public key") && text.trim().split("\n").length === 2;
  } catch {
    return false;
  }
}

/** The 8-byte key ID inside a minisign key or signature (base64 of its text), as hex. */
export function minisignKeyId(base64Text) {
  const line = Buffer.from(base64Text.trim(), "base64").toString("utf8").trim().split("\n")[1] ?? "";
  return Buffer.from(line.trim(), "base64").subarray(2, 10).toString("hex");
}

export function archiveName(version) {
  return `ruddy_${version}_aarch64.app.tar.gz`;
}

export function dmgName(version) {
  return `ruddy_${version}_aarch64.dmg`;
}

/** The DMG under a name that stays, for the README's download link. */
export const STABLE_DMG = "ruddy_aarch64.dmg";

/** The Windows installer, as Tauri's NSIS bundle names it. Installed copies update from it too. */
export function setupName(version) {
  return `ruddy_${version}_x64-setup.exe`;
}

/** The Windows installer under a name that stays, for the download links. */
export const STABLE_SETUP = "ruddy_x64-setup.exe";

/** latest.json's entry for Windows: the installer and its updater signature. */
export function windowsEntry({ version, signature, repo = REPO }) {
  if (!SEMVER.test(version)) throw new Error(`${version} is not MAJOR.MINOR.PATCH.`);
  if (!signature || !signature.trim()) throw new Error("The Windows installer has no signature.");
  return { signature: signature.trim(), url: `https://github.com/${repo}/releases/download/v${version}/${setupName(version)}` };
}

/** `latest` with Windows in it too. The entry must be for the same version. */
export function addWindows(latest, entry) {
  if (!latest?.platforms || !latest.version) throw new Error("That latest.json has no version or platforms.");
  if (!entry.url.includes(`/v${latest.version}/`)) throw new Error(`The Windows installer is not for ${latest.version}.`);
  return { ...latest, platforms: { ...latest.platforms, "windows-x86_64": entry } };
}

/** The Developer ID in what `security find-identity -v -p codesigning` lists, or null with none, or several to pick from. */
export function onlyDeveloperId(listed) {
  const found = [...listed.matchAll(/^\s*\d+\) [0-9A-F]{40} "(Developer ID Application: [^"]+)"\s*$/gm)].map(([, name]) => name);
  return found.length === 1 ? found[0] : null;
}

/**
 * Who signs a build made by hand, when APPLE_SIGNING_IDENTITY does not say. macOS keeps what the user
 * allowed (the screen, the microphone) with the signature it was given to, and each ad hoc build has
 * its own, so an ad hoc build is refused what the one before it was allowed. CI brings its own certificate.
 */
export function handIdentity(env, list) {
  if (env.APPLE_SIGNING_IDENTITY || env.RUDDY_RELEASE === "1" || env.CI || env.APPLE_CERTIFICATE) return null;
  return onlyDeveloperId(list());
}

function setVersion(next) {
  if (!SEMVER.test(next)) throw new Error(`${next} is not MAJOR.MINOR.PATCH.`);
  const pkg = JSON.parse(readFileSync(PACKAGE, "utf8"));
  pkg.version = next;
  writeFileSync(PACKAGE, `${JSON.stringify(pkg, null, 2)}\n`);
  const lock = join(ROOT, "package-lock.json");
  if (existsSync(lock)) {
    const data = JSON.parse(readFileSync(lock, "utf8"));
    data.version = next;
    if (data.packages?.[""]) data.packages[""].version = next;
    writeFileSync(lock, `${JSON.stringify(data, null, 2)}\n`);
  }
  const cargo = readFileSync(CARGO, "utf8").replace(/^(\[package\][\s\S]*?^version = ")[^"]+(")/m, `$1${next}$2`);
  writeFileSync(CARGO, cargo);
  if (existsSync(CARGO_LOCK)) {
    writeFileSync(CARGO_LOCK, readFileSync(CARGO_LOCK, "utf8").replace(/(name = "ruddy"\nversion = ")[^"]+(")/, `$1${next}$2`));
  }
  // Text, not JSON: the file keeps its own layout.
  writeFileSync(TAURI, readFileSync(TAURI, "utf8").replace(/("version": ")[^"]+(")/, `$1${next}$2`));
  const found = versions();
  const problem = tagProblem(`v${next}`, found);
  if (problem) throw new Error(problem);
  console.log(`ruddy is now ${next} in package.json, Cargo.toml and tauri.conf.json.`);
}

function run(command, args, options = {}) {
  console.log(`$ ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { stdio: "inherit", cwd: ROOT, ...options });
  if (result.status !== 0) throw new Error(`${command} exited with ${result.status ?? result.signal}.`);
}

function read(command, args) {
  const result = spawnSync(command, args, { cwd: ROOT, encoding: "utf8" });
  return `${result.stdout ?? ""}${result.stderr ?? ""}`;
}

function must(condition, message) {
  if (!condition) throw new Error(message);
  console.log(`ok  ${message.replace(/^Expected /, "")}`);
}

/** The checks a release passes before anything is uploaded. */
function verify(app, dmg, archive, version, trusted) {
  run("codesign", ["--verify", "--deep", "--strict", "--verbose=2", app]);
  const helper = join(app, "Contents", "MacOS", "ruddy-dictate");
  must(existsSync(helper), "Expected the dictation helper in Contents/MacOS");
  must(read("file", [helper]).includes("Mach-O"), "Expected the real dictation helper, not the stand-in");
  for (const binary of ["ruddy", "ruddy-dictate"]) {
    must(
      read("codesign", ["-d", "--entitlements", "-", join(app, "Contents", "MacOS", binary)]).includes("com.apple.security.device.audio-input"),
      `Expected the microphone entitlement on ${binary}`,
    );
  }
  must(read("plutil", ["-p", join(app, "Contents", "Info.plist")]).includes("NSMicrophoneUsageDescription"), "Expected the microphone note in Info.plist");
  must(read(join(app, "Contents", "MacOS", "ruddy-cli"), ["--version"]).trim() === `ruddy-cli ${version}`, `Expected ruddy-cli to say ${version}`);
  must(!read("strings", [join(app, "Contents", "MacOS", "ruddy")]).includes("/target/release/ruddy-dictate"), "Expected no build-folder path in the app");
  if (archive) {
    // The archive is what installed copies put in place: it must be the same signed app.
    const scratch = mkdtempSync(join(tmpdir(), "ruddy-archive-"));
    try {
      run("tar", ["-xzf", archive, "-C", scratch]);
      const unpacked = join(scratch, "ruddy.app");
      must(existsSync(unpacked), "Expected ruddy.app inside the updater archive");
      run("codesign", ["--verify", "--deep", "--strict", unpacked]);
      if (trusted) run("xcrun", ["stapler", "validate", unpacked]);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  }
  if (!trusted) return;
  must(read("codesign", ["-dv", "--verbose=2", app]).includes("Authority=Developer ID Application"), "Expected a Developer ID signature");
  must(read("spctl", ["--assess", "--type", "execute", "-vv", app]).includes("source=Notarized Developer ID"), "Expected Gatekeeper to accept the app as notarized");
  run("xcrun", ["stapler", "validate", app]);
  run("xcrun", ["stapler", "validate", dmg]);
  must(
    read("spctl", ["--assess", "--type", "open", "--context", "context:primary-signature", "-vv", dmg]).includes("source=Notarized Developer ID"),
    "Expected Gatekeeper to accept the DMG as notarized",
  );
}

/** Tauri notarizes the app inside; the DMG around it is notarized here, so the download opens without a warning. */
function notarizeDmg(dmg) {
  const { APPLE_API_KEY: key, APPLE_API_ISSUER: issuer, APPLE_API_KEY_PATH: keyPath } = process.env;
  if (!key && !issuer && !keyPath) return false;
  if (!key || !issuer || !keyPath) throw new Error("APPLE_API_KEY, APPLE_API_ISSUER and APPLE_API_KEY_PATH go together.");
  const out = execFileSync("xcrun", ["notarytool", "submit", dmg, "--key", keyPath, "--key-id", key, "--issuer", issuer, "--wait", "--output-format", "json"], {
    encoding: "utf8",
  });
  const status = JSON.parse(out).status;
  if (status !== "Accepted") throw new Error(`Notarizing ${dmg} ended with ${status}.`);
  run("xcrun", ["stapler", "staple", dmg]);
  return true;
}

function build() {
  const release = process.env.RUDDY_RELEASE === "1";
  const signed = Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY);
  if (release) {
    for (const name of ["TAURI_SIGNING_PRIVATE_KEY", "APPLE_SIGNING_IDENTITY", "APPLE_API_KEY", "APPLE_API_ISSUER", "APPLE_API_KEY_PATH"]) {
      if (!process.env[name]) throw new Error(`RUDDY_RELEASE needs ${name}.`);
    }
    if (!process.env.APPLE_SIGNING_IDENTITY.startsWith("Developer ID Application:")) {
      throw new Error("APPLE_SIGNING_IDENTITY must be a Developer ID Application identity.");
    }
  }
  const pubkey = JSON.parse(readFileSync(TAURI, "utf8")).plugins?.updater?.pubkey ?? "";
  if (signed && !pubkeyLooksReal(pubkey)) {
    throw new Error("tauri.conf.json has no updater public key: paste ~/.private_keys/ruddy-updater.key.pub into plugins.updater.pubkey.");
  }
  const { version } = JSON.parse(readFileSync(PACKAGE, "utf8"));
  const problem = tagProblem(`v${version}`, versions());
  if (problem) throw new Error(problem);

  // The updater archive needs the private key, so it is asked for per build: a build
  // without the key stays an ordinary build.
  const overlay = signed ? ["--config", JSON.stringify({ bundle: { createUpdaterArtifacts: true } })] : [];
  const identity = handIdentity(process.env, () => read("security", ["find-identity", "-v", "-p", "codesigning"]));
  if (identity) console.log(`Signing with ${identity}, from the keychain. APPLE_SIGNING_IDENTITY=- makes an ad hoc build.`);
  run("npx", ["tauri", "build", "--bundles", "app,dmg", ...overlay], {
    env: { ...process.env, ...(release ? { RUDDY_REQUIRE_DICTATION: "1" } : {}), ...(identity ? { APPLE_SIGNING_IDENTITY: identity } : {}) },
  });

  const app = join(BUNDLE, "macos", "ruddy.app");
  const dmg = join(BUNDLE, "dmg", dmgName(version));
  const out = join(BUNDLE, "release");
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });

  let archive = null;
  if (signed) {
    const made = join(BUNDLE, "macos", "ruddy.app.tar.gz");
    for (const file of [made, `${made}.sig`]) if (!existsSync(file)) throw new Error(`Expected ${file}.`);
    archive = join(out, archiveName(version));
    renameSync(made, archive);
    renameSync(`${made}.sig`, `${archive}.sig`);
    // Signed with another key, the archive would be refused by every installed copy, without a word.
    if (minisignKeyId(readFileSync(`${archive}.sig`, "utf8")) !== minisignKeyId(pubkey)) {
      throw new Error("The updater key that signed this build is not the one in tauri.conf.json.");
    }
  }
  const notarized = notarizeDmg(dmg);
  if (release && !notarized) throw new Error("A release DMG must be notarized.");
  verify(app, dmg, archive, version, release);

  copyFileSync(dmg, join(out, dmgName(version)));
  copyFileSync(dmg, join(out, STABLE_DMG));
  if (archive) {
    const latest = manifest({ version, signature: readFileSync(`${archive}.sig`, "utf8") });
    writeFileSync(join(out, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
  }
  console.log(`\nReady in ${out}:\n${read("ls", ["-1", out])}`);
}

/** The Windows installer, signed for the updater: what a release holds for Windows, in bundle/release. */
function buildWindows() {
  const release = process.env.RUDDY_RELEASE === "1";
  const signed = Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY);
  if (release && !signed) throw new Error("RUDDY_RELEASE needs TAURI_SIGNING_PRIVATE_KEY.");
  const pubkey = JSON.parse(readFileSync(TAURI, "utf8")).plugins?.updater?.pubkey ?? "";
  if (signed && !pubkeyLooksReal(pubkey)) throw new Error("tauri.conf.json has no updater public key.");
  const { version } = JSON.parse(readFileSync(PACKAGE, "utf8"));
  const problem = tagProblem(`v${version}`, versions());
  if (problem) throw new Error(problem);

  const overlay = signed ? ["--config", JSON.stringify({ bundle: { createUpdaterArtifacts: true } })] : [];
  // The CLI's own script through node: on Windows `npx` is a batch file, which Node runs only through a shell.
  run(process.execPath, [join(ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js"), "build", "--bundles", "nsis", ...overlay]);

  const setup = join(BUNDLE, "nsis", setupName(version));
  must(existsSync(setup), `Expected ${setupName(version)}`);
  const cli = join(ROOT, "src-tauri", "target", "release", "ruddy-cli.exe");
  must(read(cli, ["--version"]).trim() === `ruddy-cli ${version}`, `Expected ruddy-cli to say ${version}`);
  const out = join(BUNDLE, "release");
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  copyFileSync(setup, join(out, setupName(version)));
  copyFileSync(setup, join(out, STABLE_SETUP));
  if (signed) {
    const signature = readFileSync(`${setup}.sig`, "utf8");
    if (minisignKeyId(signature) !== minisignKeyId(pubkey)) throw new Error("The updater key that signed this build is not the one in tauri.conf.json.");
    writeFileSync(join(out, "windows-x86_64.json"), `${JSON.stringify(windowsEntry({ version, signature }), null, 2)}\n`);
  }
  console.log(`\nReady in ${out}.`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [command, arg] = process.argv.slice(2);
  try {
    if (command === "version") setVersion(arg);
    else if (command === "check") {
      const problem = tagProblem(arg ?? "", versions());
      if (problem) throw new Error(problem);
      console.log(`${arg} matches package.json, Cargo.toml and tauri.conf.json.`);
    } else if (command === "build") build();
    else if (command === "build-windows") buildWindows();
    else if (command === "add-windows") {
      const [latestFile, entryFile] = [arg, process.argv[4]];
      if (!latestFile || !entryFile) throw new Error("Usage: node scripts/release.mjs add-windows <latest.json> <windows-x86_64.json>");
      const merged = addWindows(JSON.parse(readFileSync(latestFile, "utf8")), JSON.parse(readFileSync(entryFile, "utf8")));
      writeFileSync(latestFile, `${JSON.stringify(merged, null, 2)}\n`);
      console.log(`${latestFile} now has windows-x86_64.`);
    } else throw new Error("Usage: node scripts/release.mjs version <x.y.z> | check <vX.Y.Z> | build | build-windows | add-windows <latest.json> <entry.json>");
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  }
}

// Ruddy's bridge to Pi's model providers.
//
// Pi keeps its providers itself: who is signed in, which keys it has, which models each
// brings. Its command for signing in wants a terminal, so Ruddy runs this file with Node
// on Pi's own code and talks to it in JSON, one object to a line:
//
//   node bridge.mjs <pi's package folder> list
//   node bridge.mjs <pi's package folder> login <provider> <oauth|api_key>
//   node bridge.mjs <pi's package folder> logout <provider>
//
// Nothing here keeps a key or a token. What the user types goes to Pi, which stores it in
// its own auth.json, where Pi in a terminal finds it too. Checked against Pi 1.5.2.

import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const [, , folder, verb, providerId, how] = process.argv;
const say = (record) => process.stdout.write(`${JSON.stringify(record)}\n`);
const fail = (message, code = 1) => {
	say({ type: "failed", message });
	process.exit(code);
};

let pi;
try {
	pi = await import(pathToFileURL(join(folder, "dist", "index.js")).href);
} catch (error) {
	fail(`Pi’s own code could not be loaded: ${error?.message ?? error}`, 2);
}
if (typeof pi.ModelRuntime?.create !== "function") {
	fail("This version of Pi has no interface Ruddy knows for its providers.", 2);
}

// The models Pi already knows are enough to list and to sign in: nothing is fetched here.
const runtime = await pi.ModelRuntime.create({ allowModelNetwork: false, refreshOnCreate: false });

/** What a model is, as far as a list needs it. */
const brief = (model) => ({ id: model.id, name: model.name ?? model.id, context: model.contextWindow ?? null });

async function list() {
	const stored = new Set();
	try {
		for (const kept of await runtime.listCredentials()) stored.add(kept.providerId);
	} catch {
		// Pi could not read its own file. Each provider still says whether it is ready.
	}
	// What the user added in Pi's models.json: a local or custom endpoint has an address
	// and says what it speaks, or lists its models. An address alone is a proxy for a provider Pi has.
	let added = {};
	try {
		const home = process.env.PI_CODING_AGENT_DIR || join(homedir(), ".pi", "agent");
		added = JSON.parse(readFileSync(join(home, "models.json"), "utf8")).providers ?? {};
	} catch {
		// No such file, or one Pi itself would complain about.
	}
	const providers = [];
	for (const provider of runtime.getProviders()) {
		let ready;
		try {
			ready = await runtime.checkAuth(provider.id);
		} catch {
			ready = undefined;
		}
		const models = runtime.getModels(provider.id);
		const account = provider.auth?.oauth;
		const key = provider.auth?.apiKey;
		const entry = added[provider.id];
		const config = entry?.baseUrl && (entry.api || Array.isArray(entry.models)) ? entry : undefined;
		providers.push({
			id: provider.id,
			name: provider.name ?? provider.id,
			// The words Pi itself puts on the account sign-in, e.g. "Sign in with ChatGPT".
			account: account ? (account.loginLabel ?? account.name ?? "Account") : null,
			// What Pi calls the key it can keep, e.g. "Anthropic API key".
			key: key?.login ? key.name : null,
			// Set up outside Pi only: cloud credentials and the like.
			outside: !account && !key?.login ? (key?.name ?? "credentials set up outside Pi") : null,
			connected: Boolean(ready),
			how: ready?.type ?? null,
			source: ready?.source ?? null,
			// Kept in Pi's auth.json, so it can be taken out again from here.
			stored: stored.has(provider.id),
			// Added in Pi's models.json: a local or custom endpoint.
			custom: Boolean(config) && !account,
			address: typeof config?.baseUrl === "string" ? config.baseUrl : null,
			count: models.length,
			models: ready ? models.slice(0, 60).map(brief) : [],
		});
	}
	say({ type: "providers", providers });
}

async function login() {
	if (how !== "oauth" && how !== "api_key") fail("Ruddy asked for a sign-in Pi does not have.");
	if (!runtime.getProvider(providerId)) fail(`Pi has no provider called ${providerId}.`);
	const whole = new AbortController();
	const waiting = new Map();
	let next = 1;

	// Ruddy's answers: {id, value} for a question, {id, cancel: true} to skip one, {cancel: true} to stop.
	let buffer = "";
	process.stdin.setEncoding("utf8");
	process.stdin.on("data", (chunk) => {
		buffer += chunk;
		for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
			const line = buffer.slice(0, at);
			buffer = buffer.slice(at + 1);
			let answer;
			try {
				answer = JSON.parse(line);
			} catch {
				continue;
			}
			if (answer.id === undefined && answer.cancel) {
				whole.abort();
				continue;
			}
			const asked = waiting.get(answer.id);
			if (!asked) continue;
			waiting.delete(answer.id);
			if (answer.cancel) asked.reject(new Error("Login cancelled"));
			else asked.resolve(String(answer.value ?? ""));
		}
	});
	// Ruddy closing its end means the user gave up.
	process.stdin.on("end", () => whole.abort());

	const interaction = {
		signal: whole.signal,
		prompt(prompt) {
			const id = next++;
			return new Promise((resolve, reject) => {
				waiting.set(id, { resolve, reject });
				say({
					type: "prompt",
					id,
					kind: prompt.type,
					message: prompt.message,
					placeholder: prompt.placeholder ?? null,
					options: prompt.options ?? null,
				});
				// A step can end by itself, e.g. the browser coming back before a code is pasted.
				const over = () => {
					if (!waiting.delete(id)) return;
					say({ type: "prompt_over", id });
					reject(new Error("Login cancelled"));
				};
				prompt.signal?.addEventListener("abort", over, { once: true });
				whole.signal.addEventListener("abort", over, { once: true });
			});
		},
		notify(event) {
			if (event.type === "auth_url") say({ type: "auth_url", url: event.url, instructions: event.instructions ?? null });
			else if (event.type === "device_code") {
				say({ type: "device_code", code: event.userCode, url: event.verificationUri, expires: event.expiresInSeconds ?? null });
			} else if (event.type === "info") say({ type: "info", message: event.message, links: event.links ?? [] });
			else if (typeof event.message === "string") say({ type: "progress", message: event.message });
		},
	};
	const options = {
		// Pi's own id of this installation, so a sign-in from here is the same one a terminal makes.
		getDeviceId: () => pi.SettingsManager.create(process.cwd()).getOrCreateDeviceId(),
	};
	try {
		await runtime.login(providerId, how, interaction, options);
	} catch (error) {
		const message = whole.signal.aborted || error?.message === "Login cancelled" ? "cancelled" : (error?.message ?? String(error));
		fail(message);
	}
	say({ type: "kept" });
	// A provider's list of models may only be known once it is signed in. Pi fetches it now, as its own command does.
	try {
		await runtime.refresh({ providers: [providerId], signal: AbortSignal.timeout(15_000) });
	} catch {
		// Pi fetches it again when it next starts.
	}
	await runtime.settleCredentialWrites?.();
	say({ type: "done" });
}

async function logout() {
	if (!runtime.getProvider(providerId)) fail(`Pi has no provider called ${providerId}.`);
	try {
		await runtime.logout(providerId);
	} catch (error) {
		fail(error?.message ?? String(error));
	}
	say({ type: "done" });
}

if (verb === "list") await list();
else if (verb === "login") await login();
else if (verb === "logout") await logout();
else fail("Ruddy asked its bridge for something it does not do.");
process.exit(0);

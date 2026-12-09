// Ruddy's gate for Pi, loaded with `pi -e`. It asks Ruddy before a step that changes
// something, refuses such steps in a read-only run, and gives the run Ruddy's browser and the
// user's own Chrome.
const MARK = "ruddy-gate:";
const READS = new Set(["read", "grep", "find", "ls", "tool_search", "list_mcp_resources", "read_mcp_resource"]);

export default function (pi: any) {
	const mode = process.env.RUDDY_GATE_MODE ?? "off";
	const free = (process.env.RUDDY_GATE_FREE ?? "").split(",").filter(Boolean);
	for (const [given, what] of [
		[process.env.RUDDY_GATE_BROWSER, "the browser"],
		[process.env.RUDDY_GATE_CHROME, "the user's Chrome"],
	]) {
		if (!given) continue;
		try {
			const { name, config } = JSON.parse(given);
			pi.registerMcpServer(name, config);
		} catch (error) {
			console.error(`ruddy-gate: ${what} was not added: ${error}`);
		}
	}
	if (mode !== "ask" && mode !== "read") return;
	pi.on("tool_call", async (event: any, ctx: any) => {
		const tool = String(event.toolName);
		if (READS.has(tool) || free.some((prefix) => tool.startsWith(prefix))) return undefined;
		if (mode === "read") {
			return { block: true, reason: "This thread is read only in Ruddy: nothing is changed and no command is run." };
		}
		if (!ctx.hasUI) return { block: true, reason: "Ruddy could not ask the user about this step." };
		const asked = JSON.stringify({ tool, id: event.toolCallId, input: event.input });
		const answer = await ctx.ui.select(MARK + asked, ["allow", "deny"]);
		if (answer === "allow") return undefined;
		const reason = answer === "deny" ? "The user said no to this step." : "The user did not answer, so this step was not taken.";
		return { block: true, reason };
	});
}

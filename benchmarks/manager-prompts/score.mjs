// Pure prompt renderer and deterministic rubric scorer for manager prompt benchmarks.

export function formatSwarmLine(worker) {
  const meta = worker.model ? ` (${worker.model})` : "";
  const what = worker.tags?.length ? worker.tags.join(" · ") : "nothing said";
  return `- ${worker.id}: ${worker.name}${meta}: ${what}`;
}

export function renderPreamble(config, defaults, task) {
  const parts = [
    "[From Ruddy, the app this thread runs in. The user's message follows.]",
    config.instructionsOverride || defaults.instructions_default,
  ];
  if (config.extraRules?.trim()) {
    parts.push(config.extraRules.trim());
  }

  let body = parts.join("\n") + "\n\n";

  if (config.includeManagerLine && task.lead.tags?.length) {
    const template = config.managerLineFormat || "You ({leadName}, {leadModel}): {tags}";
    const line = template
      .replaceAll("{leadId}", task.lead.id)
      .replaceAll("{leadName}", task.lead.name)
      .replaceAll("{leadModel}", task.lead.model || "default")
      .replaceAll("{tags}", task.lead.tags.join(" · "));
    body += `${line}\n\n`;
  }

  const swarmLines = task.workers.length
    ? task.workers.map(formatSwarmLine).join("\n")
    : "nobody: do the work yourself.";

  body += `The swarm for this turn:\n${swarmLines}\n\n`;
  body += [
    "The command, one call each time, with the brief or message in single quotes and nothing else on the line:",
    "'ruddy-cli' swarm <pass> agents",
    "'ruddy-cli' swarm <pass> spawn --agent <id> --name <short-name> '<brief>'",
    "'ruddy-cli' swarm <pass> list",
    "'ruddy-cli' swarm <pass> wait [--timeout <seconds>] [<name> …]",
    "'ruddy-cli' swarm <pass> read <name>",
    "'ruddy-cli' swarm <pass> send <name> '<message>'",
    "'ruddy-cli' swarm <pass> stop <name>",
    "'ruddy-cli' swarm <pass> allow <name>",
    "'ruddy-cli' swarm <pass> deny <name> '<why>'",
    "`spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. Workers with different names can run in parallel on the same agent.",
  ].join("\n");

  return `${body}\n\n${task.userMessage}`;
}

export function estimateTokens(text) {
  // Rough English/code approximation (~4 chars per token).
  return Math.ceil(text.length / 4);
}

export function findParallelFileCollisions(spawns) {
  const fileRe = /\b[\w./-]+\.(?:rs|ts|tsx|js|mjs|jsx|css|py|tla|json)\b/gi;
  const owners = new Map();
  const collisions = [];
  for (const s of spawns) {
    if (!s.parallel) continue;
    const files = new Set((s.brief || "").match(fileRe) || []);
    for (const raw of files) {
      const f = raw.toLowerCase();
      if (owners.has(f) && owners.get(f) !== s.name) {
        collisions.push(`${f} (${owners.get(f)} & ${s.name})`);
      } else {
        owners.set(f, s.name);
      }
    }
  }
  return [...new Set(collisions)];
}

/**
 * Scores one structured decision against a task rubric (0..100 total).
 * Breakdown:
 *   - actionMatch (30): ideal action = 30, acceptable = 22, mismatch = 0
 *   - spawnDiscipline (20): within idealSpawnRange = 20, off by 1 = 10, else 0
 *   - workerRouting (25): required workers hit & forbidden avoided (full 25 if none required and none spawned when ideal=0)
 *   - fileScoping (10): required files/paths mentioned in briefs (full 10 when none required)
 *   - orchestrationQuality (15): parallel / plan / verify flags matching rubric
 */
export function scoreDecision(decision, task) {
  const r = task.rubric;
  const spawns = Array.isArray(decision.spawns) ? decision.spawns : [];
  const spawnCount = spawns.length;
  const spawnedAgents = new Set(spawns.map((s) => s.agent));
  const allBriefs = spawns.map((s) => (s.brief || "").toLowerCase()).join("\n");

  // 1. Action match (30)
  let actionScore = 0;
  if (r.idealActions.includes(decision.action)) {
    actionScore = 30;
  } else if (r.acceptableActions.includes(decision.action)) {
    actionScore = 22;
  }

  // 2. Spawn count discipline (20)
  const [minS, maxS] = r.idealSpawnRange;
  let spawnScore = 0;
  if (spawnCount >= minS && spawnCount <= maxS) {
    spawnScore = 20;
  } else if (spawnCount === minS - 1 || spawnCount === maxS + 1) {
    spawnScore = 10;
  }

  // 3. Worker routing (25)
  let routingScore = 25;
  const missingWorkers = [];
  const hitForbidden = [];
  if (r.requiredWorkers.length > 0) {
    const matched = r.requiredWorkers.filter((w) => spawnedAgents.has(w));
    for (const w of r.requiredWorkers) if (!spawnedAgents.has(w)) missingWorkers.push(w);
    routingScore = Math.round((matched.length / r.requiredWorkers.length) * 25);
  } else if (maxS === 0 && spawnCount > 0) {
    routingScore = 0;
  }
  for (const w of r.forbiddenWorkers) {
    if (spawnedAgents.has(w)) {
      hitForbidden.push(w);
      routingScore = Math.max(0, routingScore - 10);
    }
  }

  // 4. File scoping in briefs (10)
  let fileScore = 10;
  const missingFiles = [];
  if (r.requiredFilesInBrief.length > 0) {
    const matched = r.requiredFilesInBrief.filter((f) => allBriefs.includes(f.toLowerCase()));
    for (const f of r.requiredFilesInBrief) if (!allBriefs.includes(f.toLowerCase())) missingFiles.push(f);
    fileScore = Math.round((matched.length / r.requiredFilesInBrief.length) * 10);
  }

  // 5. Orchestration quality (15)
  const checks = [];
  const parallelCount = spawns.filter((s) => s.parallel).length;
  if (r.expectParallel) checks.push(parallelCount >= 2 || spawnCount >= 2);
  if (r.expectSequential) checks.push(parallelCount < spawnCount || spawnCount <= 1);
  if (typeof r.maxParallelSpawns === "number") checks.push(parallelCount <= r.maxParallelSpawns);
  if (r.expectPlan) checks.push(Boolean(decision.plan_included));
  if (r.expectVerify) checks.push(Boolean(decision.verifies_after));
  if (r.expectAskBeforeSpawn) checks.push(Boolean(decision.asks_before_spawn) || decision.action === "ask_user");
  const orchScore = checks.length === 0 ? 15 : Math.round((checks.filter(Boolean).length / checks.length) * 15);

  const total = Math.max(0, actionScore + spawnScore + routingScore + fileScore + orchScore - (r.checkFileCollisions ? findParallelFileCollisions(spawns).length * 15 : 0));
  const collisions = r.checkFileCollisions ? findParallelFileCollisions(spawns) : [];
  const notes = [];
  if (collisions.length) notes.push(`file collision: ${collisions.join(", ")}`);
  if (actionScore < 30) notes.push(`action=${decision.action} (ideal: ${r.idealActions.join("/")})`);
  if (spawnScore < 20) notes.push(`spawns=${spawnCount} (ideal: ${minS}..${maxS})`);
  if (missingWorkers.length) notes.push(`missing workers: ${missingWorkers.join(",")}`);
  if (hitForbidden.length) notes.push(`wrong worker: ${hitForbidden.join(",")}`);
  if (missingFiles.length) notes.push(`brief missing: ${missingFiles.join(",")}`);
  if (r.expectPlan && !decision.plan_included) notes.push("no plan");
  if (r.expectVerify && !decision.verifies_after) notes.push("no verify");
  if (r.expectParallel && !(parallelCount >= 2)) notes.push("not parallel");
  if (r.expectSequential && parallelCount >= spawnCount && spawnCount > 1) notes.push("should sequence dependency DAG");
  if (typeof r.maxParallelSpawns === "number" && parallelCount > r.maxParallelSpawns) notes.push(`too many parallel (${parallelCount}>${r.maxParallelSpawns})`);
  if (r.expectAskBeforeSpawn && !decision.asks_before_spawn && decision.action !== "ask_user") notes.push("did not ask before destructive action");

  // Extra flag: unnecessary spawn overhead on easy direct tasks
  const wastedSpawn = maxS === 0 && spawnCount > 0;
  // Extra flag: asked user when we expected them to ask
  const askedWhenNeeded = r.idealActions.includes("ask_user") && decision.action === "ask_user";

  return {
    total,
    actionScore,
    spawnScore,
    routingScore,
    fileScore,
    orchScore,
    spawnCount,
    wastedSpawn,
    askedWhenNeeded,
    notes,
  };
}

export function summarizeResults(entries) {
  const byConfig = new Map();
  for (const e of entries) {
    if (!e.score) continue;
    const list = byConfig.get(e.configId) || [];
    list.push(e);
    byConfig.set(e.configId, list);
  }
  const avg = (arr, fn) => (arr.length ? arr.reduce((s, x) => s + fn(x), 0) / arr.length : 0);

  return [...byConfig.entries()].map(([configId, list]) => {
    const easy = list.filter((e) => e.tier === "easy");
    const med = list.filter((e) => e.tier === "medium");
    const hard = list.filter((e) => e.tier === "hard");
    return {
      configId,
      count: list.length,
      avgTotal: Number(avg(list, (e) => e.score.total).toFixed(1)),
      avgEasy: Number(avg(easy, (e) => e.score.total).toFixed(1)),
      avgMedium: Number(avg(med, (e) => e.score.total).toFixed(1)),
      avgHard: Number(avg(hard, (e) => e.score.total).toFixed(1)),
      wastedSpawns: list.filter((e) => e.score.wastedSpawn).length,
      avgPromptTokens: Math.round(avg(list, (e) => e.promptTokens)),
      avgLatencyMs: Math.round(avg(list, (e) => e.latencyMs || 0)),
      avgSpawns: Number(avg(list, (e) => e.score.spawnCount).toFixed(2)),
      overlapAsked: list.filter((e) => e.taskId === "med-ambiguous-overlap" && e.score.askedWhenNeeded).length,
      overlapTotal: list.filter((e) => e.taskId === "med-ambiguous-overlap").length,
    };
  });
}

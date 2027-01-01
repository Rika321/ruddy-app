# What a manager thread is told

Everything Ruddy writes to the agent that leads a thread in manager mode, word for word, with examples.
The source is `src-tauri/src/team.rs` (the words) and `src-tauri/src/lib.rs:470–490` (where they are put).

Parts in `{braces}` are filled in. `{call}` is the command with its pass:

```
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass}
```

(On Windows, for an agent that runs PowerShell, it starts with `& `. `ruddy-cli team` remains accepted as a compatibility alias.)

---

## At a glance

| # | Message | When it arrives | Starts a turn? |
|---|---------|-----------------|----------------|
| 1 | Turn start (preamble) | Every message that starts a turn: the user's, and a report or request that wakes an idle manager | it goes in front of that message |
| 2 | Fork note | First message in a fork, after 1 | part of the user's message |
| 3 | Reports held while stopped | The user's message after they pressed Stop, after 1–2 | part of the user's message |
| 4 | Report from a worker | A worker's turn ends | yes, if the manager is idle (with 1 in front) |
| 5 | Request or question from a worker | A worker wants a step allowed, or asks something (only if Ruddy answers for the swarm) | yes if idle (with 1 in front); if working, read after the current step, without 1 |
| 6 | Swarm changed | The user changes the swarm while the manager works | no, read after the current step |
| 7 | Command replies | Each time it runs `{call} …` | no, it is the command's output |

**What is not in any of them:** a list of the workers that already exist. The swarm list names *agents* (claude, codex, agy…), not worker threads. The manager learns its workers from `list`, from its own earlier `spawn` calls in the conversation, and from reports.

---

## 1. Turn start (preamble)

Put in front of every message that starts a turn: the user's, and also a report or request from Ruddy that wakes an idle manager (4, 5). Not before a command like `/compact`, which goes as typed; the block then waits for the next message. A message read in the middle of a turn (a follow-up, a request, a swarm change) gets no block.

### Template

```
[From Ruddy, the app this thread runs in. The user's message follows.]
{instructions}

The swarm for this turn:
{one line per agent that is on}

The command, one call each time, with the brief or message in single quotes and nothing else on the line:
{call} agents
{call} spawn --agent <id> --name <short-name> '<brief>'
{call} list
{call} wait [--timeout <seconds>] [<name> …]
{call} read <name>
{call} send <name> '<message>'
{call} stop <name>
{call} answer <name> '<reply>' ['<reply 2>' …]   ← only when Ruddy answers for the swarm
{call} allow <name>                ← only when Ruddy answers for the swarm
{call} deny <name> '<why>'          ← only when Ruddy answers for the swarm
`spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. Workers with different names can run in parallel on the same agent.{answering}

{the user's message}
```

**`{instructions}`**: what the user wrote in Settings, or else:

```
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit for a part, ask the user about that part only.
You can also help workers finish the work when needed.
```

**Each swarm line**:

```
- {id}: {name}{ (model, effort, fast, full control)}: {what it does}
```

- The bracket shows only what is set. "fast" only when speed is fast; "full control" only when on.
- `{what it does}`: the "Ruddy reads" line if the user wrote one, else the tags joined with ` · `, else `nothing said`.
- If nobody is on: `nobody: do the work yourself.`

**`{answering}`**: only when Ruddy answers for the swarm (on unless the user turned it off):

```
 When one of them asks to be allowed a step, or asks a question, it reaches you from `wait`, or as a message after the step you are on. While they work, keep your own steps short: a long sleep or a loop that polls holds their requests back, and `wait` returns as soon as one asks. Allow what the brief you gave it calls for, deny what it does not, and leave alone what you are unsure of: the user sees every request too, and can answer it. Answer its questions yourself with `answer`, at once, wherever the brief, the project or what the user asked for settles them: look it up if you have to, and pick. Leave a question alone only where it turns on the user's own taste or wishes, and nothing they said tells you which. Once a worker has finished, the user no longer sees what it asked: if only they can decide, ask them here.
```

### Example A: the starter swarm, Ruddy answers (what this thread got)

```
[From Ruddy, the app this thread runs in. The user's message follows.]
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit for a part, ask the user about that part only.
You can also help workers finish the work when needed.

The swarm for this turn:
- claude: Claude Code: writes code
- codex: Codex: writes code · makes pictures
- agy: Antigravity: writes code · writes articles · writes docs · searches the web · reads long files · makes pictures

The command, one call each time, with the brief or message in single quotes and nothing else on the line:
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} agents
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} spawn --agent <id> --name <short-name> '<brief>'
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} list
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} wait [--timeout <seconds>] [<name> …]
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} read <name>
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} send <name> '<message>'
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} stop <name>
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} answer <name> '<reply>' ['<reply 2>' …]
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} allow <name>
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} deny <name> '<why>'
`spawn` returns at once: … on the same agent. When one of them asks to be allowed a step, … ask them here.

Can you write down the complete message the manager will receive?
```

### Example B: a swarm with models, own instructions, Ruddy does not answer

Settings: Claude on Opus 5.5 at max; Codex fast with full control and a "Ruddy reads" line; Antigravity off; own instructions; "Ruddy answers requests" off.

```
[From Ruddy, the app this thread runs in. The user's message follows.]
Always ask Codex for pictures first.

The swarm for this turn:
- claude: Claude Code (claude-opus-5-5, max): writes code
- codex: Codex (gpt-6.2-astra, xhigh, fast, full control): draws sprites and icons for the game

The command, one call each time, with the brief or message in single quotes and nothing else on the line:
{call} agents
{call} spawn --agent <id> --name <short-name> '<brief>'
{call} list
{call} wait [--timeout <seconds>] [<name> …]
{call} read <name>
{call} send <name> '<message>'
{call} stop <name>
`spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. Workers with different names can run in parallel on the same agent.

Make a title screen with a duck on it.
```

No `answer`/`allow`/`deny` lines and no answering paragraph.

---

## 2. Fork note

Only in the **first** message of a fork that Ruddy leads, right after the preamble and before the user's words.

### Template

```
[This thread is a fork. The conversation before this message was copied from the thread it was forked from, which goes on by itself.]
The agents asked there ({names, at most 12, then "and N more"}) work for that thread: you cannot reach them, and their reports go there. Work asked for there and not finished is being done there: leave it. Do what the user's message below asks, and ask agents only for that.
```

The sentence about agents is left out when the original thread asked nobody.

### Example

```
[This thread is a fork. The conversation before this message was copied from the thread it was forked from, which goes on by itself.]
The agents asked there (art, sfx, levels) work for that thread: you cannot reach them, and their reports go there. Work asked for there and not finished is being done there: leave it. Do what the user's message below asks, and ask agents only for that.

Try a darker palette instead.
```

---

## 3. Reports held while stopped

When the user presses Stop on the manager, workers' reports don't start a turn. They wait for the user's next message, after the preamble (and fork note), before the user's words.

### Template

```
The user stopped this thread's last turn. What the swarm reported since:

{report}

{report}

{the user's message}
```

### Example

```
The user stopped this thread's last turn. What the swarm reported since:

[Report from art, on Codex: stopped by the user after 1m 12s, 6 steps.]
Drew 3 of 6 sprites in assets/sprites/.

OK, just keep the three sprites and move on.
```

---

## 4. Report from a worker

Sent when a worker's turn ends. If the manager is idle, it starts a new turn on its own, and the turn-start block (1) goes in front of it, as for a message of the user's. If a `wait` is running, `wait` prints it instead. Several reports at once are joined with a blank line.

### Template

```
[Report from {name}, on {agent name}: {how}{ after {time}}, {N} steps{, N left running in the background}{, still asking a question}{why}.]
{the worker's last words, or "It said nothing at the end."}

[Question from {name}, on {agent name}]      ← only with a question open, and where Ruddy does not answer for the swarm
{the questions, at most 2000 characters}
Its turn is over, and its question is the user's to answer. If it still matters, ask them here, and pass on what they say with `send {name} '<message>'`.
```

- `{how}`: `finished`, `failed`, `stopped by the user`, `stopped by you`, `stopped`, `cut off`
- `still asking a question` where it asked something in passing and nobody has answered. Its question follows the report: as in 5 if Ruddy answers for the swarm, unless Ruddy was told of it before, and as above if not. The window no longer marks the worker as needing the user
- `{why}` only when cut off: `. Ruddy was closed while it worked, so its work may be unfinished`
- times read `45s` or `2m 05s`

### Examples

```
[Report from art, on Codex: finished after 2m 05s, 14 steps.]
Made assets/duck.png and assets/title-bg.png.
Files: assets/duck.png, assets/title-bg.png
```

```
[Report from tests, on Claude Code: finished after 48s, 7 steps, 1 left running in the background.]
Started the dev server on :5173; the e2e run is still going.
```

```
[Report from db, on Codex: finished after 3m 10s, 18 steps, still asking a question.]
Wrote src/db.ts for Postgres.

[Question from db, on Codex]
Which database?
- Postgres
- SQLite
Its turn is over, and its question is the user's to answer. If it still matters, ask them here, and pass on what they say with `send db '<message>'`.
```

```
[Report from docs, on Antigravity: cut off after 3m 40s, 22 steps. Ruddy was closed while it worked, so its work may be unfinished.]
It said nothing at the end.
```

---

## 5. Request or question from a worker

Only when Ruddy answers for the swarm. A worker asks to be allowed a step, or asks a question (a plan is never passed on: that is the user's). If a `wait` is running, `wait` prints it. Otherwise it comes as a message: it starts a turn if the manager is idle, or is read after the step it is on if it is working (not on DeepSeek Harness, which can't read in the middle of a turn).

Each is passed on once. What the manager leaves alone when its turn ends is left to the user, who sees every one from the start and can answer first. A question asked in passing is left to the user only while the worker works: once it is done the user is not asked, and it is for the manager to bring it up.

### Template: a step to allow

```
[Request from {name}, on {agent name}: {title}]
{detail, at most 2000 characters}
Answer with the command: `allow {name}`, or `deny {name} '<why>'`. Left alone, it waits for the user.
```

### Example

```
[Request from art, on Codex: Run a command]
npm install sharp
Answer with the command: `allow art`, or `deny art '<why>'`. Left alone, it waits for the user.
```

### Template: a question

Of either kind: one the worker waits on (Claude Code's `AskUserQuestion`, Codex's and DeepSeek Harness's own), and one Codex asks in passing while it works on. Several asked in passing and still open come as one.

```
[Question from {name}, on {agent name}]
{the questions, at most 2000 characters}
Answer with the command: `answer {name} '<reply>'` (pick an option or write your own). Left alone, it waits for the user.
```

With more than one question, the last line is:

```
Answer all {N} questions in order with: `answer {name} '<answer 1>' '<answer 2>' …`. Left alone, it waits for the user.
```

(with as many `'<answer n>'` as there are questions).

One asked in passing ends in other words, in place of `Left alone, it waits for the user.`:

| The worker | Last sentence |
|---|---|
| is at work | `Left alone, it waits for the user until {name} finishes.` |
| is done | ``Its turn is over: `answer` starts it again. If only the user can decide, ask them here.`` |

Each question:

```
{n. }{[label] }{question}{ (pick one or more, with commas between)}
- {option}: {what it means}
- {option}
```

- `{n. }` only when there is more than one; a blank line between them
- `[label]` where the agent gave the question one

### Examples

```
[Question from db, on Codex]
[Database] Which database?
- Postgres: As now
- SQLite
Answer with the command: `answer db '<reply>'` (pick an option or write your own). Left alone, it waits for the user.
```

```
[Question from db, on Codex]
1. [Database] Which database?
- Postgres: As now
- SQLite

2. What is it called?
Answer all 2 questions in order with: `answer db '<answer 1>' '<answer 2>'`. Left alone, it waits for the user.
```

Asked in passing, of a worker that is done:

```
[Question from db, on Codex]
Which database?
- Postgres
- SQLite
Answer with the command: `answer db '<reply>'` (pick an option or write your own). Its turn is over: `answer` starts it again. If only the user can decide, ask them here.
```

Reports, requests and questions can come in one message, reports first.

---

## 6. Swarm changed while it works

When the user changes the swarm (Apply now in the picker, or a message sent mid-turn that carries a swarm). It is read after the step the manager is on, and starts no turn.
On a message sent to be read now, these words go in front of the user's words instead. On DeepSeek Harness, they come at the top of whatever its next `{call} …` prints.

### Template

```
[From Ruddy: the user changed your swarm while you work. It is in force now: every hand-off from here on is checked against it.]
The swarm now:
{swarm lines, as in 1}

Your instructions now:                       ← only if they changed
{instructions}

You may answer for the swarm now:            ← only if answering was turned on
{call} answer <name> '<reply>' ['<reply 2>' …]
{call} allow <name>
{call} deny <name> '<why>'
When one of them asks … ask them here.

The user answers what the swarm asks to be allowed from now on, and its questions: leave every one to them. A worker that finishes with a question open has it in its report: if it still matters, ask the user here.   ← only if turned off

At work: {one sentence per worker whose agent changed}   ← only if any

This is no new task: go on with what you were doing.
```

Each worker's sentence, by what the user chose:

| What happens | Sentence |
|---|---|
| keeps, agent taken off | `{name} finishes what it is on, and reports; nothing more goes to it.` |
| keeps | `{name} finishes on what it started with, and reports.` |
| stopped | `{name} was stopped: its report says so.` |
| switched live (Claude Code) | `{name} goes on, on {model, effort, fast}, from its next step.` |
| restarted on new settings | `{name} starts its step again, on {model, effort, fast}, in the same conversation, and reports as usual.` |

### Example

The user takes Codex off and moves Claude to Sonnet while `art` (Codex) and `ui` (Claude) work:

```
[From Ruddy: the user changed your swarm while you work. It is in force now: every hand-off from here on is checked against it.]
The swarm now:
- claude: Claude Code (claude-sonnet-5-5, high): writes code
- agy: Antigravity: writes code · writes articles · writes docs · searches the web · reads long files · makes pictures

At work: art finishes what it is on, and reports; nothing more goes to it. ui goes on, on claude-sonnet-5-5, high, from its next step.

This is no new task: go on with what you were doing.
```

---

## 7. What each command prints

### `agents`
The swarm lines, as in 1:
```
- claude: Claude Code: writes code
- codex: Codex: writes code · makes pictures
```

### `spawn --agent <id> --name <short-name> '<brief>'`
```
art started on Codex. Its report reaches you as a message when its turn ends.
```
Errors:
```
Say which agent: --agent <id>. `agents` lists them.
“pi” is not on the swarm now. Who is:
- claude: Claude Code: writes code
Give it a short name: --name <short-name>.
The name takes letters, digits and hyphens.
“art” is taken. `send art '<message>'` carries that one on, or pick another name.
The brief is missing: what to do, in which files, and what to end with.
One brief, in single quotes.
```
(The name is lowercased, cut to letters, digits and hyphens, at most 24.)

### `list`  ← the only way to see existing workers
```
Nobody has been asked yet.
```
or one line per worker, oldest first: `{name} · {agent name} · {state}`
```
art · Codex · done in 2m 05s
ui · Claude Code · working for 1m 10s, now: Edit src/Title.tsx
sfx · Codex · waiting for an answer: Run a command
db · Codex · working for 40s, asking a question, now: Edit src/db.ts
tests · Claude Code · done in 48s, 1 left running in the background
api · Codex · done in 3m 10s, asked a question
docs · Antigravity · cut off after 3m 40s when Ruddy was closed
old · Codex · failed
moved · Claude Code · starting its step again, on claude-sonnet-5-5, high
```

### `wait [--timeout <seconds>] [<name> …]`
Waits up to 30 s by default, at most 90. It returns:
- reports, requests and/or questions (as in 4 and 5), as soon as there are any;
- `Nobody is at work, and no report is waiting.`;
- after the timeout, or as soon as the user writes or changes the swarm:
  ```
  Nothing to report yet.
  ui · Claude Code · working for 1m 40s, now: Bash npm test
  ```
- errors: `Nobody has been asked yet.` / `Nobody here goes by that name. `list` names them.`

### `read <name>`
```
ui · Claude Code · working for 1m 10s, now: Edit src/Title.tsx

Steps:
- Read src/App.tsx
- Edit src/Title.tsx

Said last:
nothing yet
```
At most the last 20 steps; earlier ones show as `(N earlier steps)`.

### `send <name> '<message>'`
```
Sent to ui. Its report reaches you when its turn ends.
```
If that worker's agent is off the swarm now:
```
art works on Codex, which is off the swarm now: nothing more goes to it. Its report still reaches you. Who is on the swarm:
- claude: Claude Code: writes code
```

### `stop <name>`
```
Stopped ui.
ui is not at work.
```

### `answer <name> '<reply>' ['<reply 2>' …]`
One reply for each question, in order. Where the worker waits, it goes on with them:
```
Answered db. It goes on.
```
Where it asked in passing, the reply goes to it as a message, in the turn it is on or as its next:
```
Answered db. Its reply was sent.
```
Otherwise:
```
db is not asking a question.
db asks 2 questions, and you gave 1 answer. Give one for each, in order: `answer db '<answer 1>' '<answer 2>'`.
The user answers what the swarm asks to be allowed. Leave this one to them.
```
A question asked in passing also takes a single reply for all of them, and gets none if the worker's agent is off the swarm now (as for `send`).
In the thread, the step then reads `Answered db: Which database? → Postgres`.

### `allow <name>` / `deny <name> '<why>'`
```
Allowed: Run a command. sfx goes on.
Denied: Run a command. sfx was told.
sfx is not asking for anything.
The user answers what the swarm asks to be allowed. Leave this one to them.
```
A denial with a reason also sends the worker `That was denied: {why}`.

On a question, `deny` skips it if the worker waits on it, and `allow` answers nothing:
```
db asks a question: `allow` does not answer it. Use `answer db '<reply>'`, or `deny db` to skip it.
db asks a question, not to be allowed a step. Answer it with `answer db '<reply>'`, or leave it for the user.   ← either, on one asked in passing
db asks a question, not to be allowed a step. Answer it with `answer db '<reply>'`, or ask the user here, if only they can decide.   ← the same, once the worker is done
```

### Errors any command can print
```
Use one of: agents, spawn --agent <id> --name <short-name> '<brief>', list, wait [--timeout <seconds>] [<name> …], read <name>, send <name> '<message>', stop <name>, answer <name> '<reply>' ['<reply 2>' …], allow <name>, deny <name> '<why>'.
Nobody here is called “x”. `list` names them.
Ruddy does not know this thread by that command any more. Use the command from the latest message.
The user stopped this thread. Do nothing more until they write again.   ← spawn, send, wait, answer, allow, deny after Stop
```

---

## For comparison: what a worker is told

Not the manager's, but it shows the other end. The worker's first message:

```
[Asked by Ruddy, for the thread “{manager thread's title}”. Other agents may be at work in this folder.]
Work on your own within the brief and settle what it leaves open yourself. Ask only where you cannot go on without an answer.
{the user's brief start for this agent, or the default}

{the brief the manager wrote}
```

The default brief start is
`Keep to the files named in the brief.\nEnd with what you changed and what you did not check.`
for every agent except Codex, which gets
`Keep to the files named in the brief.\nEnd with the list of files you made or changed.`

A worker moved to new settings gets:
```
[From Ruddy: the user moved you to {model, effort, fast}, and the step you were on was stopped for it.]
Go on where you left off.
```

---

## Gap worth deciding on

**Existing workers are not in the preamble.** A manager that starts a new turn knows its workers only if it remembers its `spawn` calls or runs `list`. A "Workers so far" section built from `list` would fix that.

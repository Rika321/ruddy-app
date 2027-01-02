# Ruddy: the full guide

The short version is the [README](../README.md). This guide covers every feature in detail, the tests, and what is not built yet.

Your projects down the side, each with its threads. Threads work as sessions do
in Claude Code: a project's home starts a new thread, and the box inside a thread
carries that thread on.

It drives the coding agents already on this Mac, Claude Code, Codex and DeepSeek
Harness, each with its own sign-in. Ruddy has no accounts or API keys of its own:
signing in from Settings runs the agent's own sign-in command, or opens the
agent's own app.

## Run

```bash
npm install
npm run tauri dev
```

You need Rust, Node, and Claude Code, Codex or DeepSeek Harness. Sign in from
Settings (⌘,), or with `claude auth login` or `codex login` in a terminal.
DeepSeek Harness is signed in inside its own app. With Google Chrome
installed too, every run gets a browser of its own.

`npm run dev` on its own opens the interface in a browser with sample data and no
agents, which is handy for design work.

## Test

```bash
npm run test:pane
npm run test:rust
```

The pane tests use Node 22.18 or newer. They simulate delayed opens, closes
and failures in the desktop window.

The end-to-end tests run short turns against the real CLIs, so they are off by
default. Claude Code's (one sends an image, a PDF and some pasted text; four
send messages while the agent works, now and queued; one has the agent read a picture; one
has it open a page in its browser and take a screenshot; one forks a thread
from a message, forks that fork, and forks the whole thread; one sends
`/context` and `/compact`, checks that no reply shows twice and that the
context is counted, counted again after compacting and with the next reply; one asks a
question on the side of an idle thread and of one in the middle of a command;
one asks for the status and the usage at a project's home, of an idle thread
and of one in the middle of a command, and renames the thread; and one that
only asks Claude Code, Codex and Pi what commands they list, which uses
nothing):

```bash
cd src-tauri && RUDDY_MODEL=haiku cargo test -- --ignored --skip codex --skip dsh --skip pi
```

Codex's (a thread that is started, resumed and branched, and asks before a
command; two that send follow-ups; one that stops a turn and checks its command
went with it; one that sends a picture and pasted text; one that has it open a
page in its browser and take a screenshot; one that has it plan, change the
plan and carry it out once approved; one that has it carry a plan out in Read
only, asking before each change; one that forks a thread from a message, forks
that fork, and forks the whole thread; one that sets a goal Codex needs several
turns for, asks it a question on the side meanwhile, stops a second goal, sends
a plain message, carries the goal on and clears it; one that shortens a
conversation, asks for its status and usage, renames it, has Codex review a
change that is not committed, stops a second review, and has it write an
`AGENTS.md`). They archive the threads they made in Codex when they are done:

```bash
cd src-tauri && RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored codex
```

DeepSeek Harness's come in two kinds. The first runs the harness on this Mac
but spends nothing and touches nothing of yours: the harness gets a home of
its own and a model that is no model, a few lines of the test file that
answer on this Mac (a thread that is started and carried on, with a picture
sent along; a thread that is forked whole, from a message, as a fork of a
fork, and while it works; a step outside the project, refused, allowed and
denied; a follow-up that waits for its turn, and Stop; the three modes on one
thread; a page opened in its browser; a conversation shortened with
`/compact`, and how full it is; a goal worked towards round after round,
stopped, left alone by a plain message, carried on, handed a message, and
cleared; a goal the agent sets itself in an ordinary turn, carried on; a plan
put up for review, not approved, approved and carried out, set aside by a
message, and stopped):

```bash
cd src-tauri && cargo test -- --ignored real_harness
```

The second uses your own DeepSeek sign-in. One test only asks the harness
what it offers. The other runs four short turns, which spend a little of your
allowance and leave two sessions in the harness's own list, because the
harness has no way to archive or remove one from outside:

```bash
cd src-tauri && cargo test -- --ignored dsh_account
```

Pi's run the Pi on this Mac, and spend nothing and touch nothing of yours
either: Pi gets a home of its own and the same kind of stand-in model (a
thread that is started and carried on, with a picture sent along, and a model
that reads none; Ask first allowed and denied, Full access and Read only on
one thread; a thread forked whole and from a message; a message sent mid-turn,
and Stop; a session Pi no longer has; its providers listed, a key kept and
dropped again; a page opened in its browser, asked for once and then always):

```bash
cd src-tauri && cargo test -- --ignored real_pi
```

One more only asks your own Pi what it has (its models, its providers), and
changes nothing:

```bash
cd src-tauri && cargo test -- --ignored pi_on_this_machine --nocapture
```

And one uses a sign-in your own Pi has: a single short turn in Ask first, on
the model you name, which spends a little of that provider's allowance. The
agent is asked to run one harmless command, is held at it, and is let go. Its
session goes to a folder of the test's own, so Pi's own list stays as it was:

```bash
cd src-tauri && RUDDY_PI_MODEL=openai-codex/gpt-6-luna cargo test -- --ignored pi_account --nocapture
```

`RUDDY_MODEL`, `RUDDY_CODEX_MODEL`, `RUDDY_DSH_MODEL` and `RUDDY_PI_MODEL` also
work for the app itself: each sets its agent's model for runs that picked none.

Codex's other tests need no Codex. They replay what Codex 0.171.0 really sent
(`src-tauri/src/codex/recorded-0.171.0.jsonl`, and
`recorded-0.171.0-browser.jsonl` for runs that were given a browser, both with
paths and account details taken out), and start runs against a stand-in for
its app-server (`src-tauri/src/codex/stand-in.sh`).

DeepSeek Harness's other tests need no harness either. They replay what
DeepSeek Harness 0.2.2-rc.5 really sent in one session
(`src-tauri/src/dsh/recorded-0.2.2-rc.5.jsonl`, with the folders renamed).
For a goal, a plan and a compaction they play what its other interface sends,
line by line, in the shapes it was seen to send them in.

Pi's other tests need no Pi. They replay what Pi 1.5.2 really sent, scene by
scene (`src-tauri/src/pi/recorded-1.5.2.jsonl`, with the folders renamed and
Pi's own long instructions cut).

The swarm's tests (`src-tauri/src/team.rs`) need no agent: a thread Ruddy leads
asks the Codex stand-in for a part, waits for its report, carries it on, is
woken by the next report and stops it, and the command is tried over its
socket and by file; a message reaches the stand-in in the middle of its turn;
and what it asks to be allowed is answered by the leading thread, once the
swarm says it may. More are off by default and run the real agents: Claude Code
leading and being asked, and Claude Code leading Codex (which spends a little
of your Codex allowance). Build `ruddy-cli` first. Each test runs by itself
because it starts its own listener for the command.

```bash
cd src-tauri && cargo build && RUDDY_MODEL=haiku cargo test -- --ignored real_claude_code_led_by_ruddy
cd src-tauri && RUDDY_MODEL=haiku RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored --exact team::tests::real_claude_code_leading_answers_what_codex_asks
```

The sign-in tests never sign anyone in or out: they run a stand-in script that
prints what Claude Code's sign-in prints. `status_on_this_machine` (off by
default) reads what the real agents report, and changes nothing.

## Layout

| Path | What it holds |
|---|---|
| `src-tauri/src/runner.rs` | One Claude Code process per turn; events in, approvals and follow-ups out. A thread on Codex is handed to `codex.rs`, one on DeepSeek Harness to `dsh.rs` |
| `src-tauri/src/codex.rs`, `src-tauri/src/codex/` | One Codex app-server process per run: the thread, its turns, steps, approvals and plans, follow-ups, Stop, and Codex's models. The folder holds its tests, what Codex really sent, and the stand-in |
| `src-tauri/src/dsh.rs`, `src-tauri/src/dsh/` | One DeepSeek Harness process per run, over the Agent Client Protocol: the session, its turns, steps and approvals, held follow-ups, Stop, the session's mode, and the harness's sign-in and models. A goal, a turn in Plan and a compaction are a run on the harness's other interface, which has its commands. The folder holds `record.rs` (the harness's own record of a session: where its turns end, what it compacted and measures by, and the copy a fork starts from), its tests and what the harness really sent |
| `src-tauri/src/attach.rs` | Files attached to a message: checked, sent beside the prompt, kept for a message that waits to start the agent's next turn |
| `src-tauri/src/pictures.rs` | Pictures a step returned: taken out of the step's result, kept as files, served to the window |
| `src-tauri/src/media.rs` | A project's pictures, videos and sound files, shown as themselves: which of the names in a reply are such files, and the scheme the window loads them through, whole or in parts |
| `src-tauri/src/browser.rs`, `src/lib/browser.ts` | The browser each run is given: fetched once, started hidden for a run, handed to Claude Code, to Codex and to DeepSeek Harness, and how its steps and approvals are worded |
| `src-tauri/src/chrome.rs` | Your own Chrome for agents: `--chrome` for Claude Code, Claude Code's Chrome server for the others, what each is told, and how its steps and approvals are worded |
| `src-tauri/src/pane.rs` | The Page tab's pages: a native view for claude.ai artifacts, another for project files and local servers, and the rules that keep each where it belongs |
| `src-tauri/src/dictation.rs`, `src-tauri/dictate/` | Dictation: a small Swift helper turns speech into text on the Mac |
| `src-tauri/src/agents.rs` | Finds the agent CLIs and asks each who is signed in; asks Claude Code for its models and modes |
| `src-tauri/src/signin.rs` | Signing an agent in and out with the agent's own command; what it prints goes to the window |
| `src-tauri/src/titlebar.rs` | A double-click on the window's top row: zoom, minimise or nothing, as System Settings says |
| `src/components/Settings.tsx`, `src/components/SettingsNav.tsx`, `src/lib/settingsPages.ts`, `src/lib/signin.ts`, `src/lib/agents.ts`, `src/settings.css` | Settings (candidate A of the Settings mocks): one page at a time, listed in the sidebar; the agents and their sign-in, the tools, the theme |
| `src-tauri/src/lib.rs` | Tauri commands; `dispatch` puts a message in the thread it was sent to and starts the agent |
| `src-tauri/src/git.rs` | The Review panel's data: the working tree's diff, unchanged lines on request, pictures before and after, folders of installed packages counted per package |
| `src-tauri/src/store.rs` | Projects and threads, saved as JSON in the app data folder |
| `src/components` | The interface: Soft A1's colours, laid out as candidate A of the layout mocks |
| `src/components/Sidebar.tsx`, `CardHead.tsx`, `Home.tsx` | The window's layout: the projects as sections that fold, with their threads (`src/sections.css`), the card's head, and a project's home |
| `src/components/Composer.tsx` | The composer (candidate A of the mocks): the plus menu, attachment cards, dictation |
| `src/components/CommandMenu.tsx`, `src/lib/commands.ts`, `src/commands.css` | The list `/` opens (candidate C of the command mocks): what it holds for each agent, what a typed word finds, and the tint a command wears |
| `src/components/RunStrip.tsx` | The strip over the composer for a thread's goal and its loop, and the card a question on the side is answered in |
| `src-tauri/src/loops.rs` | `/loop`: a message Ruddy sends again on a timer, the same for every agent |
| `src-tauri/src/side.rs` | `/btw`: a question on the side, by Claude Code's own request for one or in a copy of a Codex thread that is not kept |
| `src-tauri/src/report.rs`, `src/lib/report.ts` | `/status` and `/usage`: what the agent says of itself and of a thread, asked without a message and shown in a card over the composer |
| `src-tauri/src/export.rs` | `/export`: a thread written out as Markdown |
| `src/components/Turn.tsx`, `Markdown.tsx` | A thread, drawn one turn at a time: your message, the agent's steps, its reply as Markdown |
| `src/components/ForkMark.tsx` | Forks in a thread (candidate A of the New thread and Fork mocks): the note under a message forks were cut before, and the line where a fork's own messages begin |
| `src/lib/turns.ts` | Groups a thread's items into turns and sums up runs of steps |
| `src/components/Pictures.tsx`, `src/lib/pictures.ts`, `src/pictures.css` | The pictures steps returned (candidate A of the step pictures mocks): tiles on a step's row, and the viewer a picture opens in |
| `src/components/Media.tsx`, `src/lib/media.ts`, `src/media.css` | The media files a reply names: the strip under the reply, the names in its text that open, and the viewer with its player |
| `src/components/PagePane.tsx`, `src/lib/pages.ts`, `src/pane.css` | The Page tab (candidate A of the page pane mocks), the artifact card and the Open control in a thread |
| `src/components/ReviewPanel.tsx`, `src/lib/diff.ts`, `src/review.css` | Review (candidates A and D of the review mocks); `diff.ts` turns a diff into rows to draw |
| `src/lib/demo.ts`, `demoPictures.ts` | Sample data for the browser preview, and the drawings that stand in for pictures there |
| `src/lib/chrome.ts`, `theme.ts` | Room for the macOS window buttons, the window's focus, the View menu's sidebar item, the title-bar double-click; the light and dark switch |

## Threads

As in Claude Code, you say where each message goes. Ruddy never picks a thread
for you.

- **A project's home** (click the project's name) starts a new thread, on the
  agent whose model is picked under the box, and opens it.
- **The box inside a thread** carries that thread on, with everything the
  agent already knows from it. While the agent works, a message there is a
  follow-up (below).
- **A model of the same agent** keeps the thread and its history. For a thread
  of your own, pick the model under Ruddy and send a message to start a run with
  a swarm. Changing models keeps any swarm already on the thread.
- **A model of another agent**, picked inside a thread, starts a new thread on
  that agent: one agent never joins another's conversation.
- **New thread** sits at the top of the projects column. It, ⌘N (Thread › New
  Thread) and the thread's ⋯ menu all open the open project's home with the
  box ready to type in. The + beside a project's header in the column does the
  same for that project.

### Drafts

What you type and do not send stays where you typed it: each thread's box, and
each project's new thread, keeps its own words and cards (pastes, pictures,
files). Opening another thread shows that thread's box, and coming back brings
yours back, also after quitting Ruddy.

- **A project's new thread** with words in it gets a row at the top of its
  threads: a pencil, its first words, and Draft. Clicking it opens the project's
  home with the words in the box; × under the pointer discards it, with Undo.
- **A thread with a draft** shows a pencil in place of its time, except the one
  on screen. A folded project shows a pencil with how many drafts it holds.
- **Sending** lets the draft go. So does emptying the box, deleting the thread,
  or removing the project. A waiting message being changed in the box is not a
  draft: what you had typed comes back after it.

Drafts are written a moment after typing stops, to the app data folder
(`drafts/<thread|new>-<id>.json`, and `.cards.json` for the cards, written only
when they change). On start, drafts whose thread or project is gone are let go.
A fork being written is not kept: it is its message, put back in the box.

### The thread menu

A right-click on a thread in the column, its ⋯ (under the pointer or the focus,
in place of how long ago), or Shift+F10 on it opens its menu
(`src/components/RowMenu.tsx`; candidate C of the mocks, after Apple's
guidelines for context menus). The row is ringed, not opened. Three groups:
Rename, Pin or Unpin, Fork, Mark as Unread or Read; Open in Terminal, Copy
Session ID, Export…; Archive or Unarchive, Delete…. A thread at work starts
with Stop and has no Mark as Unread or Open in Terminal: what cannot be done
is left out, not greyed. The arrows, Home, End, a letter, ↩ and esc work as in
any menu.

- **Rename** turns the row into a field: ↩ keeps the title, esc puts it back.
- **Pinned** threads, with their forks, are listed under Pinned, above the projects.
- **Unread** is a title in bold. A turn that ends while its thread is not on
  screen leaves it unread, as in Codex and Claude Code; one you stopped or
  archived does not. Opening the thread reads it.
- **Archive** takes the thread out of the column at once, with Undo for a few
  seconds. One whose agent works asks first (Stop and Archive), is stopped, and
  its loop is held. A project's ⋯ menu then offers Show archived (N): its
  archived threads show in their place, marked, and their menu offers
  Unarchive. A message sent in an archived thread brings it back.
- **Delete…** asks with the system's alert, then forgets the thread, its
  pictures, and the attachments no other thread carries (a fork shares its
  parent's first messages). The agent's own record of the session stays.
- **Open in Terminal** writes `terminal/<thread>.command` in Ruddy's data folder
  and has Terminal run it: the agent's own command (`claude --resume`,
  `codex resume`, `pi --session`) in the project's folder, on the PATH Ruddy
  gives its agents. DeepSeek Harness has `dsh tui --resume`, but only with a
  `tui` profile, which it does not ship, so its threads have no such item.
- **Copy Session ID** shows once the agent has named its session; the id goes
  to the clipboard through `pbcopy`.
- **Several threads**: ⌘-click adds a row to what is picked (the thread on
  screen counts), ⇧-click picks the rows between. A right-click on one of them
  opens a menu titled "N threads": Pin, Mark as Unread, Archive, Delete…. Esc,
  or a plain click, lets go.
- **The menu bar's Thread menu** offers the same for the open thread, greyed
  when it cannot be done, with Mark as Unread on ⇧⌘U and Archive Thread on ⌃⌘A
  (Mail's keys). Rename Thread renames the row in place, showing the projects
  first if they are hidden. The backend is `src-tauri/src/threads.rs`; a
  thread's marks are saved as `pinned`, `archived` and `unread`, each left out
  while it is off.

### Forks

A fork is a new thread that starts with a copy of another thread's
conversation. The thread it was cut from stays as it is. The controls follow
candidate A of the New thread and Fork mocks, which follows Claude Code.

- **Fork thread**, in the thread's ⋯ menu (and Thread › Fork Thread), takes the
  whole conversation.
- **Fork from here** shows beside Copy when you point at a message you sent.
  The fork takes everything before that message, and the message waits in the
  box to send as it is or changed. A thread's first message has nothing before
  it, so it has no fork.
- **⌘⌥↩** in a thread's box sends what you typed in a fork of the whole
  thread, as "Send in a forked session" does in Claude Code.
- **A fork is a draft until its first message is sent.** The draft shows what
  it would take along, then a line, "Forked here. … stays as it is." Opening
  anything else drops it. Nothing is made before you send.
- **Where forks show.** A fork sits under the thread it was cut from in the
  projects column, a step in, on a line down from that thread's dot, as Claude
  Code nests sessions; each fork has its own state dot. Under the pointer (or
  Tab) the thread's dot turns into an arrow that folds its forks away; folded,
  the row counts them beside the fork mark, in red while one waits on you, and
  the fold is remembered (`ruddy:folded-forks`). A fork being written shows in
  the same place, in italics, marked draft. A fork of a fork sits under the
  same thread. In the fork, a line says where its own messages
  begin and links back. In the thread it came from, the message says "1 fork
  from here" and lists its forks.
- **While the agent works**, a fork never cuts into the turn under way: it
  takes everything up to the last finished turn.
- **A follow-up the agent took into a turn** is cut where that turn began,
  the only place the agent's own record can be copied up to.
- **On DeepSeek Harness** forks work the same, though Ruddy cannot ask the
  harness for one and makes the copy itself (see below). A turn you stopped is
  taken along. A turn whose process was ended in the middle (Stop pressed
  twice) is not: the fork stops before it.
- **Messages from before Ruddy noted their place** (sent before this was
  built) offer no Fork from here. Fork thread still works on such a thread.
- **A fork of a thread Ruddy leads** is led too, with a swarm and a pass of its
  own: it never reaches the agents the thread it came from asked. With its
  first message only, its agent is told that the conversation above was
  copied, that the agents asked there work for that thread, and that work
  left open there is being done there (`team::fork_note`). A fork in normal
  mode is given your words alone. The cards of those agents stay in the fork
  and read live, with a fork mark, but only the thread that asked them stops
  them or answers them. The fork's own first message starts a turn of its
  own, also where the copy ends on a turn cut short for a message.

How it is cut (`Thread::cut` in `model.rs`): each message that starts a turn
keeps a note of where the agent's own record stood (`after`): Claude Code's id
of the last entry of the turn before, Codex's id of that turn. A fork from a
message has Claude Code resume a copy up to that entry
(`--fork-session --resume-session-at`), or Codex copy the thread through that
turn (`thread/fork` with `lastTurnId`). Ruddy copies the thread's items up to
the same place, with the pictures on their steps. Checked with Claude Code
2.1.326 and Codex 0.171.0.

DeepSeek Harness can fork a session, but only its own app can ask it to: the
interface Ruddy talks to has no call for it. So Ruddy writes the copy that
fork would write (`dsh/record.rs`). The harness keeps a session as one file
of numbered events, in a folder named after the session's id. A fork is the
parent's events up to the end of a turn, then a mark that what comes before
it was inherited, under a new id, in a folder beside the parent's. The run
carries that session on like any other. The note a message keeps is the
number of the event that ended the turn before it; Ruddy reads it from the
file when a turn ends, a few milliseconds after the harness answers. For a
thread from before this was built, the next message reads it once.

The parent's file is only read. The copy shows in the DeepSeek Harness app's
own list, as every session Ruddy starts does. This is the harness's private
format (version 4, checked with DeepSeek Harness 0.2.2-rc.5). If the harness
keeps a session in another form, the fork is refused with that reason and
nothing is written. A copy the harness did not open is removed again.

## Follow-ups while it works

The box in a thread stays open while the agent works, or waits on you. A
message typed then can go two ways. The words on screen are kept few (Queue
with its key, "2 queued", "Sent"); what each means is said when it is pointed
at:

- **Send now** (↩, or the round button) hands it to the running agent. It
  shows at the end of the thread, with a dashed edge and "Sent", until the
  agent reads it, and then moves to where it was read, so the thread shows what
  the agent did before and after it.
  - Claude Code reads it when the step it is on is over, and carries on with it
    in mind. A command that is running is never cut off half way. One that is
    still running three seconds after your message is left running in the
    background instead, so that Claude Code reads the message now: a line says
    "Left a step running in the background to take your message.", the command
    gets a card when the turn ends, and Claude Code is told when it is over. When Claude
    Code is on no step, only thinking or writing its reply, the reply is cut
    short there, a line says "Cut short to take your message.", and the message
    is answered as a turn of its own. Left to itself Claude Code would finish
    the whole reply first, which is a queue by another name.
  - Codex takes it into the turn at once. Pi reads it after the step it is on.
  - DeepSeek Harness takes nothing while an ordinary turn runs, so it has no
    Send now: Queue is the box's one button there, and ↩ queues. While it
    works towards a goal, or plans, it does take one, and reads it when the
    round it is on is over.
- **Queue** (⌘↩, or the Queue button beside Stop) keeps it for later. It is not
  in the thread yet: it waits in a list over the box, "2 queued". When the turn
  ends, the oldest queued message starts the next turn, and the one after it
  waits for that turn to end, and so on. Ruddy holds the queue itself, so it
  works the same on every agent.
- **Each queued row** has Send now (hands it to the agent after all), a pencil
  and a cross. The pencil puts the message in the box to be changed: what was
  in the box steps aside and comes back afterwards, ↩ or Save puts the message
  back where it stood in the queue, Esc or Cancel leaves it as it was. While it
  is in the box it is held back, so a turn that ends meanwhile does not send it.
  The cross takes it out for good.
- **Compact now.** A command for Claude Code can only be queued while it works,
  since it reads one only where a message begins, and a long turn can keep
  `/compact` waiting a long time. Its queued row has Compact now for that:
  Claude Code ends the turn it is on and compacts. A command it was running is
  not stopped: it is left running in the background, gets a card, and Claude
  Code picks the work up again when it ends. With nothing left running, the
  thread is idle after compacting, and "continue" carries on.
- **Stop sends nothing.** What had not been read, sent now or queued, stays over
  the box as "not sent", and so does everything after a turn that failed or a
  restart of Ruddy. Each row has Send, the pencil and the cross. Nothing goes
  out again until you say so.
- A message joins the run as it is: the model, thinking and mode picked under
  the box apply from the next run.
- In a thread that is not working there is nothing to join or wait for: one
  Send, and ⌘↩ does what ↩ does.

The names inside are older than this: a message sent now and not yet read is
`queued` in the saved thread, a queued one is `held`, and `notSent` is what it
says. `Thread::settle_follow_ups` decides what starts the next turn, and
`Thread::waiting_do` is what the rows do.

## Threads on Codex

Pick a Codex model under a composer and the message starts a thread on Codex,
in the project folder, with the Codex you are signed in to. The thread's head
names Codex and the model, and the thread stays on Codex from then on.

- **Steps and replies** read as Claude Code's do: "Ran npm test", "Edited
  src/app.ts", "Searched the web for …". What Codex says while it works shows
  between its steps, and its last words are the reply.
- **Asking first.** In Read only, Codex asks before it changes a file and
  before any command that is not a plain read. In Auto it works inside the
  project and asks before going outside it or online. Allow once and Deny work
  as for Claude Code: denied, Codex is told so and carries on.
- **Always allow** on a command is Codex's own rule, not the project's. The
  button names what it covers ("Always allow npm run build"), and a line under
  it says where it is kept: in Codex's own rules, so commands that start that
  way stop asking wherever you use Codex, your terminal included. A change to
  files offers Allow once and Deny only.
- **A browser, and pictures.** A Codex run gets the same hidden browser a
  Claude Code run does, and its steps read the same: "Opened localhost:1420",
  "Took a screenshot localhost:1420", with the picture on the step's row. It
  asks before opening a page or acting on one, in Read only and in Auto, and
  **Always allow** there covers the whole browser in that project. More under
  "A browser for agents".
- **Tools of other servers** you set up in Codex yourself (`codex mcp add`)
  show as steps, with any pictures they return. When Codex asks before one, the
  thread shows it with Allow once and Deny.
- **Plan.** A message sent in Plan has Codex read and propose a plan, and
  change nothing: Ruddy runs that turn where nothing can be written. The plan
  shows as a card in the thread, as Claude Code's does, with **Approve plan**
  and **Not yet**. Codex's own turn is over by then, so no process runs while
  the card waits.
  - **Approve plan** has Codex carry the plan out in the same thread, in Auto:
    it works inside the project and asks before going outside it or online. A
    line on the card says so, because the picker says Plan and not the access.
    What it does shows under the card.
  - **Not yet** marks the card Not approved, leaves it in sight, and tells
    Codex nothing. Say what to change in the box: still in Plan, Codex gives
    the plan anew. A message sent while a plan waits counts as Not yet.
  - To have Codex ask before each change instead of working in Auto, answer
    **Not yet**, pick Read only, and send the go-ahead in your own words. It
    carries the plan out all the same, one approval at a time.
  - **Stop** while a plan waits, or closing Ruddy, leaves it Not answered.
  - The picker stays on Plan after you approve, as it does for Claude Code,
    so the next message plans again. Pick Auto to have Codex act on it.
  - A question Codex puts to you while it plans is not shown yet. It is
    answered as skipped, and Codex then asks in its reply and ends the turn
    without a plan: answer in the box, and the next turn plans.
- **A message sent now** while Codex works joins the turn at once. **A queued
  one** waits in Ruddy, and starts the next turn when this one ends (see
  "Follow-ups while it works"). **Stop** ends the turn and the command it was
  on.
- **Carrying on later** resumes Codex's own thread, and a fork asks Codex
  for a copy of it, whole or through the turn before a message. A thread you
  archived in Codex itself is brought back when you reply to it here.
- **One agent to a thread.** Inside a thread, picking a model of the other
  agent says so in the picker and in the box, and the message then starts a
  thread of its own. Stay on Codex (or Stay on Claude Code) goes back.
- **Attachments:** images and text go to Codex with the message. It does not
  read PDFs, so a message with one is refused with a note, before anything
  starts.

Ruddy talks to Codex through its app-server (`codex app-server`, in
`codex.rs`), one process for each run. `codex exec` would be simpler, but it
has no way to ask for approval or to take a follow-up. Codex calls the
app-server experimental, so Ruddy reads it loosely and passes over what it
does not know. Codex has every app name itself: Ruddy says `ruddy` and its
version, which OpenAI sees with each request. Codex keeps the threads Ruddy
starts with its other threads.

Plan is Codex's plan mode, a way of working that is said with each turn
(`collaborationMode`). It is among the things the app-server only takes from a
client that asked for its experimental interface when it said hello, so every
run asks. Codex keeps the mode with the thread, in a later process too, and
tells the agent that nothing you write ends it. So a run that does not plan
tells a thread that was left planning that it no longer does, once. A branch
starts out of plan mode by itself.

Checked with Codex 0.171.0. Through Ruddy, with short real turns: a reply,
carrying on in a new process, a branch, a command that asked first, a
follow-up during a command and one with no step left, Stop, a picture sent
along, a page opened in the browser with a screenshot of it, and a plan: made,
changed by a message sent while it waited, approved, carried out in Auto, and
a plain message answered after it; and a plan answered Not yet, then carried
out in Read only on a go-ahead, with each change asked for. By replaying what Codex sent when it was
asked directly: a file change that asked first, Deny, and a question put
before a plan. Not checked: Stop or a follow-up while Codex plans, which go
the way they do in any turn; "Always allow" on a command for real, because it writes
a rule into your own Codex setup; the approval for more access; a tool of
another server asking, which is tried only on made-up requests in the shape
the browser's really had; and anything on a model other than GPT-6-Luna.

## Threads on DeepSeek Harness

Pick a DeepSeek model under a composer and the message starts a thread on
DeepSeek Harness, in the project folder, with the harness you are signed in
to. The harness is a desktop app with a command, `dsh`, inside it. Ruddy uses
that command: the one on your PATH if you installed it with npm, or else the
one inside the app. The thread's head names DeepSeek Harness and the model,
and the thread stays there from then on.

- **Models** are the ones your DeepSeek account lists, each with the
  harness's own thinking levels: Off, Low, High and Max. The model the harness
  starts on by itself wants an API key, so it is not offered beside an
  account's models.
- **Steps and replies** read as Claude Code's do. A reply shows once it is
  whole: the harness does not hand it over word by word. A command that ran
  and failed shows as a step that did not finish.
- **Asking first** works differently here. The harness works freely inside
  what the mode allows and refuses the rest. The agent may then ask for that
  one step, with a reason of its own, and the card shows both: "DeepSeek
  Harness wants to change a file outside this project", the file, "Its
  reason: …". Allow once does that one step. Deny leaves it undone, and the
  agent is told. There is no **Always**: the harness has none.
- **Modes**: Read only, This project (the one used when none is picked), Plan
  and Full access. The mode belongs to the harness's session. A new thread
  starts in the one picked. For a thread carried on in another mode than Ruddy
  last ran it in, Ruddy sets the mode first, in a short call of its own (about
  half a second). If that call fails the run does not start, so a thread never
  runs with more access than the picker says.
- **Plan** has the agent explore and write a plan before it does anything.
  The plan comes as a card in the thread. **Approve plan** has it carried out
  in the same turn, in This project. **Not yet** ends the turn; the thread
  stays in Plan, and what you write next is planned for again. A message sent
  while the card waits is that same answer, and goes to the agent. The
  harness's plan mode holds nothing back by itself, so while it plans Ruddy
  puts it in Read only: a change it tries before the plan is approved is
  asked for. Picking another mode for the next message leaves Plan.
- **A goal** (`/goal every test passes`) is the harness's own: it works
  towards what you wrote round after round, starting each round itself, until
  the agent says it is met, and the thread stays at work all the while. A
  strip over the box shows the goal, how long it has taken and how many tokens
  its rounds have read and written, and **Clear**. **Stop** holds the goal,
  which cuts the round it is on; the strip says "Goal paused" and why, with
  **Carry on**. A plain message does not wake a goal that is held. A message
  sent while it works is read when the round is over; `/goal` with other words
  changes what it works towards, and `/goal clear`, `/goal pause` and
  `/goal resume` do what they say. A goal the harness will not go on with (it
  reported the same obstacle three rounds running, or took the 256 rounds it
  may) says why on the strip. The agent may also set itself a goal in an
  ordinary turn, when you ask it to keep going until something is true: Ruddy
  shows that goal the same way and carries it on. A goal cannot be set in
  Plan.
- **Compact** (`/compact`) is the harness's own too: it sums up the older part
  of the conversation and carries on from the summary, and the thread says
  "Conversation compacted: about 84.2k tokens of it are now a summary." It
  takes an idle thread. Sent while the agent works, it waits for the turn to
  end.
- **A follow-up** sent while the agent works is queued: it waits over the box
  until the turn ends, and then starts the next turn. The harness takes
  nothing while an ordinary turn runs, so the box offers Queue only there.
  **Stop** ends the turn, and what was waiting is kept over the box as **not
  sent**.
- **Carrying on later** resumes the harness's own session. A fork carries on
  a copy of it that Ruddy makes itself (see "Forks"). Only one program at a
  time can have a session open, and the DeepSeek Harness app keeps open every
  conversation shown in it until it quits. A run refused for that says who has
  it: the app, or another program by its process number.
- **A browser, and pictures.** A run gets the same hidden browser the other
  agents' runs do, and its steps read the same, with pictures on their rows.
  The harness has no way to ask before a tool of another server, so here the
  browser's steps never ask, in any mode. A goal's rounds and a turn in Plan
  have no browser: the interface they run on takes none with a session. There
  a step's pictures do not show either.
- **Attachments:** images and text go with the message. It does not read
  PDFs, so a message with one is refused with a note, before anything starts.
- **Signing in** happens in the DeepSeek Harness app, not in Ruddy. Settings
  has a button that opens the app, and Ruddy checks again when its window
  comes back to the front. The harness has no command that says who is signed
  in, so Ruddy asks it for its models: an account's models are listed only
  while someone is signed in. Ruddy never opens the file the harness keeps its
  sign-in in. It only looks at when that file last changed, to know when to
  ask again.

Ruddy talks to the harness through the Agent Client Protocol (`dsh --profile
acp`, in `dsh.rs`), one process for each run, started on the model that was
picked. The mode of a session that already exists is set through the
harness's other interface (`dsh --profile sdk`), with its `/permission`
command.

That other interface is the only one with the harness's commands. Sent as a
prompt on the first, `/goal` or `/compact` reaches the model as plain words,
and a plan cannot be reviewed there. So a goal, a turn in Plan and a
compaction are a run of another kind: one `dsh --profile sdk` process that is
told the command (`/goal …`, `/plan …`, `/compact`), passes on the session's
own record line by line (each reply, each step, each change to the goal), asks
before a step beyond the mode and puts a plan up for review, and says when the
command's work is over. It has no call that stops a turn: Stop holds the goal,
which cuts its round, and ends the process for a turn in Plan. Ruddy takes
four things away from the agent there that a run of its own cannot honour: a
timetable (it needs the process to stay), cards made for the harness's own
window, the tool that asks you questions (Ruddy has no card for them), and
the managing of the harness's plugins. When the agent sets itself a goal in an
ordinary turn, the harness starts the next round by itself once the prompt is
answered, where the first interface shows nothing; Ruddy ends that process
and carries the goal on in a run of the other kind. A goal that was being
worked towards when Ruddy closed comes back paused. The harness itself starts
nothing for a goal after a restart until it is told to carry on.

The harness keeps the sessions Ruddy starts with its other sessions,
so they show in the DeepSeek Harness app too. The harness only says which
models it has about a session. So Ruddy keeps one session of its own that
never gets a prompt, in its app data folder under `dsh/models`, and carries
that one on each time it asks. It shows in the harness's own list as an empty
session. The harness calls both interfaces pre-release, so Ruddy reads them
loosely and passes over what it does not know.

Checked with DeepSeek Harness 0.2.2-rc.5. Through Ruddy, on a stand-in model
and with a harness home of its own: a reply, carrying on in a new process, a
picture sent along, forks (of a whole thread, from a message, of a fork, and
beside a thread that was working), a step outside the project that was refused,
one that asked and was allowed, one that was denied, a follow-up held until
the turn ended, Stop, all three modes on one thread, a page opened in the
browser with its screenshot, a compaction, a goal (met after two rounds,
stopped, carried on, handed a message, cleared, and one the agent set itself),
and a plan (not approved, approved and carried out, set aside by a message,
stopped). On a real DeepSeek account, with
DeepSeek-V4.1-Flash and thinking off: the sign-in and the models as the
harness lists them, a reply (1.7 seconds), carrying on, a picture it named
the colour of, and a file outside the project that asked first and was
written once allowed. Not checked: any of it in Ruddy's own window, a real
sign-in or sign-out, DeepSeek-V4-Pro and the other thinking levels through
Ruddy, an API key in place of an account, the harness installed with npm, and
Windows. Forks were not run on a real account, or on a thread with pictures.
A goal, a plan and a compaction were run on the stand-in model only: not on
a DeepSeek model, which decides for itself when a goal is met and what a plan
says, and not a goal that is blocked or runs out of rounds.

## Threads on Pi

Pick one of Pi's models under a composer and the message starts a thread on
Pi, in the project folder, with the Pi you have set up. Pi is a command, `pi`.
It runs on whichever model providers you have connected to it, so the picker
lists its models under their providers. The thread's head names Pi and the
model, and the thread stays on Pi from then on.

- **Models** are those of every provider that is ready, as Pi lists them, each
  with the thinking levels Pi says it takes, out of Off, Minimal, Low, Medium,
  High, Extra high and Max. The model Pi would start on by itself comes first,
  and a new thread with none picked runs on it.
- **Providers** are Pi's own, kept in its own folder (`~/.pi/agent`), so Pi in
  a terminal and Ruddy use the same ones. Settings has a page for them (see
  Settings).
- **Steps and replies** read as Claude Code's do. A reply shows while it is
  being written, a few words at a time.
- **Asking first** is Ruddy's doing, because Pi never asks before it acts. In
  **Ask first**, the mode when none is picked, Ruddy loads a small extension
  into the run (`src-tauri/src/pi/gate.ts`). It holds each command, each file
  change and each tool Ruddy does not know to be harmless until you answer:
  Allow once, or Deny. There is no Always, except for the browser Ruddy gives
  the run: there Always covers the browser in that project, and Ruddy keeps
  it. **Read only** gives Pi its reading tools alone (read, grep, find, ls),
  and the same extension refuses anything else. **Full access** is Pi as it is
  by itself.
- **A message sent now while it works** is steered in: Pi hands it to the agent
  after the step it is on, and it then shows where the agent read it. **A
  queued one** waits in Ruddy and starts the next turn.
- **Stop** asks Pi to end the turn. A step that was waiting for your answer is
  let go first, or the turn would never end.
- **Forks** are Pi's own. A fork's first run opens the parent's session, has
  Pi copy it, all of it or up to the message, and carries the copy on. The
  parent stays as it is.
- **Pictures** you attach go with the message when the model reads pictures.
  One that does not says so before anything is sent. PDFs are refused.
- **The browser** for agents is given to the run as a server of that run
  alone. Your own Pi settings are not changed.
- **Your own Pi setup** applies as it does in a terminal: its extensions,
  skills and servers load. A project's own `.pi` files load only where you
  have told Pi to trust the folder, since a run from Ruddy cannot ask. A
  question one of your own extensions asks is let go unanswered: Ruddy has no
  place to show it yet.

A run is one `pi --mode rpc` process (`pi.rs`): JSON, one object to a line.
Ruddy picks a new session's id itself (`--session-id`) and carries a session
on with `--session`, which ends the run if Pi no longer has it. It asks what
the session is set to, sets the model and the thinking level that were picked,
and sends the prompt. When Pi says it has nothing left to do, Ruddy asks where
the session's record ends, and keeps that as the place a later fork is cut at.
With nothing waiting it then closes its end, and the process goes.

Checked against Pi 1.5.2: all of the above on the stand-in model (see Test),
including the browser on a real page; and against your own Pi, read only,
that it lists its models and providers as Pi itself does. One turn was run
on a real provider (GPT-6 Luna through a ChatGPT account, low thinking, Ask
first): the command was asked for, allowed and run, and the reply came back in
about four seconds. Not checked: a sign-in with a real account or a real key,
anything clicked in Ruddy's own window, other providers and models, and Pi
installed with npm.

## Ruddy and its swarm

Pick **Ruddy** in the model picker (the duck, first in the rail) and a model
under it, and the thread is led by Ruddy: that model does the work, and may ask
your other agents for parts of it. Each agent it asks works in a thread of its
own, in the same folder, and reports back.

- **Who is in the swarm** is yours to say. **Settings › Who does what** has a row
  per agent with what it is asked for, in your words: "writes code", "makes
  pictures". Common ones are a click away, the pencil takes your own, × takes
  one out. "Ruddy reads" under it is the list as the leading model gets it. An
  agent with nothing on its row is not asked.
- **For one message**, the **Swarm** button beside the model chip opens the same
  rows with a switch on each, a chip for the model and reasoning the agent runs
  on when asked ("Default" leaves it on its own), and **+** for every kind of
  capability in groups, or your own words. What you change goes with **This
  turn**, **This thread** or **Always** (which saves it as the usual swarm);
  Reset puts the usual swarm back. A dot on the button says this message's swarm
  differs, and the sent message keeps a line of what differed.
- **While Ruddy works** in a thread, the picker shows the swarm in force and,
  once you change something, a bar: "N changes for the next hand-offs",
  **Discard**, **Apply now**. **Apply now** puts the change in force at once:
  the very next hand-off is checked against it. **Only this message** reads
  **Only this turn** then: on, the change lasts until you write again; off, the
  thread keeps it. Under an agent you changed, each of its workers at work is
  listed ("scores is at work on Sonnet 5.5") with a choice. **Let it finish** is
  the default. An agent switched off offers **Stop it**. A new model, reasoning
  or speed offers **Switch to X** on Claude Code, which takes it from its next
  step with nothing stopped, and **Restart on X** on the other agents, which
  stops the step it is on and goes on in the same conversation; that stop is
  not reported to Ruddy. Changes to tags and texts reach no worker at work. Full
  control taken away never waits: there is no **Let it finish**, the worker is
  moved or stopped, and on Codex its "Every app" goes too. Ruddy is told in a
  message of the app's own, read after the step it is on, never cutting it
  short; a `wait` that is running returns early for it; DeepSeek Harness, which
  reads nothing mid-turn, gets it once with what its next `ruddy` command
  prints. The thread shows one quiet line: "You changed the swarm", what changed,
  and "in force now · Ruddy reads it after this step", then "Ruddy has read
  it". It starts no turn by itself. An agent switched off: its worker finishes
  and reports, a new `spawn` on it is refused with who is in the swarm now, and
  so is `send` to its worker. A swarm change sent with a message while Ruddy
  works (**Send now** or **Queue**) is in force at once too. If Ruddy's turn
  ends just before you press **Apply now**, nothing is changed and the change
  stays in the picker for your next message.
- **Ready-made swarms**, under Start from at the top of the Swarm panel: Code,
  SVG & Icons, UI & Frontend, Game maker, Animation, Movie maker, Slides & Deck,
  Writing, Research, Data & Viz, Bug Hunt & QA, Review. Each names a model and
  reasoning for the agents it asks: Opus (`opus`) on Claude Code, GPT-6.3-Astra
  (`gpt-6.3-astra`, else `gpt-6.2-astra`) on Codex, Gemini 4 Neon
  (`gemini-4-neon`, else `gemini-4-carbon`) on Antigravity, and DeepSeek-V4-Pro
  or Flash on DeepSeek Harness. The first the agent lists is given, at the
  reasoning named or the nearest lower one it takes; where it lists none, the
  agent keeps its own. Movie maker asks Claude Code at Max for the code, the
  video and the sound, Codex at Max for the pictures, with full control, and
  Antigravity for the words; DeepSeek Harness is not asked.
- **Full control**, at the foot of an agent's model menu: the agent works in its
  own Full access whatever the leading thread's mode, and a Codex agent starts
  with every app on the computer allowed, so its steps in apps never ask (its
  Apps list says "Every app", and × there takes it back). The agent's chip
  shows a red shield, and Ruddy reads "full control" on its line.
- **Advanced**, at the panel's foot, opens the words themselves: what Ruddy is
  told about handing work off, the line it reads about each agent (it follows
  the tags until you write one), and what is put before every brief written for
  an agent. Each has its own Reset.
- **Where Ruddy asked an agent**, the thread shows a card: the agent, the name
  Ruddy gave the part, the brief, and how it stands: the step it is on with
  Stop, "Done" with the pictures its steps made, or "Needs you" with the
  request, which is answered there. Open goes to the agent's own thread, which
  hangs under the leading one in the projects column and has a way back in its
  head; its first message is the brief, marked as Ruddy's.
- **A report** comes back when the agent's turn ends: one quiet line in the
  leading thread, and Ruddy carries on from it. A strip over the box counts the
  agents at work and those that need you, with Stop all. Stop on the leading
  thread stops them too.
- **Requests.** An agent Ruddy asked asks you before a step it may not take by
  itself, on its card. Switch on **Ruddy answers requests**, at the foot of the
  Swarm panel or under Settings › Who does what, and the leading model is told
  of each request too, and may allow it (once) or deny it and say why. You
  still see every request, and the first answer stands. While Ruddy may still
  answer, the card, the request in the agent's own thread and the thread's
  head say **With Ruddy**, none of your buttons is put forward, and the thread
  is not counted as waiting on you; the tray counts it apart ("1 with Ruddy").
  Once Ruddy was told and ended its turn without answering, the card says
  **Left to you** and it is yours as before. After an answer the card and the
  agent's thread say who gave it: "Allowed by Ruddy", "Denied by Ruddy" with
  the reason, or "Allowed by you". In the leading thread the request is one
  quiet line ("tests asks", with the command), and the step in which Ruddy
  answered reads as the answer ("Allowed tests: npm test"). A plan is never
  passed on: approving one stays yours. It is on unless you switch it off, and
  like the rest of the swarm it goes with This turn, This thread or Always.
- **How it works.** Nothing is added to the agents. Every message that starts a
  turn in a leading thread is given, ahead of your words, the swarm for that
  turn and the path to `ruddy-cli`, a headless helper bundled with the app.
  `ruddy-cli swarm … spawn` starts an agent on a brief in the running app and
  returns at once (the older `ruddy-cli team` subcommand remains accepted as a
  compatibility alias). The other commands include `list`, `wait`, `read`,
  `send` and `stop`. `send` reaches an agent in the middle of
  its turn as a message of yours does: Claude Code reads it after the step it
  is on, Codex at once (which can cut that step short). The agent runs the
  command in its shell like any other; its steps read "Ran ruddy spawn …". When
  an agent's turn ends its report goes to a `wait` that is running, and
  otherwise starts the leading thread's next turn, as a message of yours would.
  A request Ruddy may answer goes to a `wait` that is running too, and
  otherwise to the leading thread at once: while it works, as a message it
  reads after the step it is on (its words are never cut short for it); when
  it is idle, as one that starts its next turn. DeepSeek Harness reads nothing
  in the middle of a turn, so there a request waits for a `wait` or the turn's
  end. `allow` and `deny` answer it.
- **Asking first.** That one command is let through unasked on Claude Code and
  Codex, and only when it is nothing but that command: anything a shell would
  act on (`;`, `|`, `$`, a redirect) makes it an ordinary request. Agents asked
  by Ruddy ask you as they always do, on their card. One of the leading
  thread's own kind works in its mode; another keeps to its own way of asking,
  except under a leading thread in Full access, where it gets its own Full
  access.
- **Hand-offs.** Workers can run in parallel, including several on Codex.
  Only the leading thread can start workers.
  The model and reasoning you picked for an agent win over what Ruddy asks for.

## Pictures from steps

When a step returns a picture, the thread shows it: an image file the agent
read, or a screenshot from a tool that takes them.

- **On the row.** Small tiles sit at the right of the step's row: the newest
  three, and a count such as +2 that opens the earlier ones. A picture joins
  the row when its step ends, with a darker outline for a moment.
- **After the turn** the steps fold under "Worked for 38s", and the turn's
  pictures stay on that line. Opened, each run of steps and each step shows
  its own.
- **Click a picture** to open it over the window, with the step it came from
  and its size. ← and → go to the other pictures in the thread, Esc closes it,
  and the button at the bottom right copies it.
- **In a narrow conversation** a row keeps its newest picture and counts the
  rest.

Claude Code hands pictures back already shrunk for the model, so that is what
Ruddy shows, not the file on disk. Codex passes on what a tool returned as it
came, so a screenshot there is the browser's own picture. The exception is a
screenshot the agent gave a file name: a browser saves that one without handing
it back, so Ruddy shows the saved file. Each is kept in the app data folder under
`pictures/`, one folder per thread, and the thread itself carries only a file
name and a size (`pictures.rs`). They go when the thread or its project is
removed. A picture whose file is gone shows as a dashed tile.

Screenshots come from the browser each run is given, described next. Pictures
from any other tool the agent has show the same way, and a tool whose name says
screenshot reads "Took a screenshot". Pictures a helper agent looked at are
not shown, and threads from before this have none. An animated GIF the agent
read comes back as one still; the file itself plays under a reply that names
it, as the next section describes.

## Pictures, videos and sound in replies

A picture on a step is what the model was given, not the file: Claude Code and
DeepSeek Harness hand an animated GIF back as one still frame, and neither can
hand back a video or a sound at all. So the files themselves are shown where
the agent talks about them: under a reply, each picture, video and sound file
of the project that the reply names.

Files Claude Code delivers with `SendUserFile` also appear in the turn that
sent them. Ruddy previews supported media from the current files at their
project paths and offers a Finder card for other files. Older deliveries come
from Claude Code's local session record.

- **The strip.** A picture is drawn from the file on disk, so a GIF moves. A
  video shows a frame a little way in, with its length; a sound shows its name
  and length. A reply shows eight and counts the rest.
- **Click one** to open it over the window: the picture at its own size, or a
  player for a video or a sound, with the file's path, its size and length, and
  a button that shows it in Finder. ← and → go to the reply's other files, Space
  plays and pauses, Esc closes it.
- **Names in the text.** A name between backticks that is one of those files is
  underlined and opens it here. A link to one, or a path with a folder in it
  between backticks, opens it in its own app (below); its right-click menu has
  Play in Ruddy (View in Ruddy for a picture).
- **Which names count.** A path in the project (`out/clip.mp4`), a whole path
  that lies in the project, or just a file's name (`clip.mp4`), which is looked
  for in the project's folders; of several with that name, the one written last
  is meant. Hidden folders, `node_modules`, `target` and the like are not
  searched. Names inside a fenced code block are not looked at, and nothing
  outside a folder you added as a project is ever shown.
- **Kinds.** PNG, JPEG, GIF, WebP, AVIF, HEIC, BMP, TIFF, ICO and SVG; MP4, M4V,
  MOV and WebM; MP3, WAV, M4A, AAC, FLAC, Ogg, AIFF and CAF. A file the window
  cannot draw or play after all gets no tile.

The window asks the app which names are files (`media_find`) when a reply is
drawn, with each new turn, and when a turn ends, since the agent may have made
the file since. The files load through a scheme of their own,
`ruddymedia://localhost/<project>/<path>`, which answers a player's requests
for one part of a file at a time (`media.rs`), only to Ruddy's own interface and
never to a page in the Page tab.

Checked in a second copy of the app with a thread that names a 3 MB GIF, a PNG,
a 22 MB video and a 28 MB WAV: the four tiles, the lengths read from the files,
the video playing and jumping to 3:20, the sound playing, the viewer opened from
a tile, from a name in a table and from a link. That window was not on screen at
the time, and a window that is not on screen draws no video frames, so how a
video's frame looks in its tile and in the viewer was not seen.

## Links to files

Agents link the files they made, mostly as whole paths
(`[the clip](/Users/…/out/clip.mp4)`). A click on such a link opens the file in
the app macOS opens it with (QuickTime Player for a video here), a folder in
Finder, and an HTML page of the project in the Page tab. This works wherever the
link is: in the last reply of a turn and in what the agent writes between its
steps, while it works too.

- **What counts as a file.** A whole path, a path in the project (`out/a.mp4`,
  `./a.mp4`), `~/…`, or a `file:` URL; %-codes are read, and a line on the end
  (`main.rs:12`, `#L12`) is left off when the whole is not a file. Links to web
  and mail addresses are as before.
- **The tooltip** says what a click does, then where the file is: `Open in
  QuickTime Player`, `Open in Finder`, `Show in Page tab`, `Show in Finder`, or
  `Not found`.
- **Not there.** A link to a file that is gone is greyed with a dotted line, and
  a click does nothing.
- **Paths outside links.** Claude Code writes its paths between backticks
  (`` `build/end_eggs/part9.mp4` ``) or as plain text, not as links. Code that
  reads as a path (a `/` in it, no wildcard or shell sign, no space before its
  first `/`) and a whole path in plain text (`/Users/…`, `/Volumes/…`, `~/…`, up
  to the first space) act as links once they are found to name a file or a
  folder; the code keeps its look, in a link's colour. One that names nothing
  stays as it was written, not greyed: Ruddy cannot tell the agent meant a file.
  Nothing in a code block is touched.
- **Written from a folder inside the project.** Agents often write a path from
  the folder they work in (`build/x.mp4` for `jamming-anime/build/x.mp4`). A
  path of two parts or more that is not there from the project's folder is
  looked for by its ending, the newest first, as the files under a reply are;
  the walk leaves out hidden folders and those of packages and stops at 250,000
  entries. The tooltip shows where it was found.
- **Right-click** gives Ruddy's menu in place of WebKit's, whose items do not
  work on a path (its Open Link was refused, its Copy Link copied a wrong
  address): Open in the app, Show in Page tab for a page, Play in Ruddy for a
  video or sound of the project (View in Ruddy for a picture), Show in Finder,
  Copy path. The menu key or ⇧F10 opens it under the link.
- **Only shown, never opened.** A file that would run, install or import
  something when opened is shown in Finder instead: apps, installers, `.command`
  and other scripts that Terminal (or iTerm and the like) would run, files
  anyone may execute that have no ending, Finder aliases, `.webloc` and
  `.fileloc`, certificates, profiles. So is a file no app opens. Note what this
  Mac's own choices do: a `.wav` opens in Music, which adds it to its library,
  and a `.zip` in Archive Utility, which unpacks it.

The window asks the app what each link names (`links_about`, every link drawn in
one moment in one call, again with each turn) and, when the pointer is over a
link, which app opens it (`link_app`, asked of macOS through JavaScript for
Automation, about 0.06 s, kept for five minutes). `link_open` and `link_reveal`
open or show only paths that `links_about` found (`links.rs`).

## A browser for agents

Every run gets a browser of its own, on every agent, so an agent
can open the project's dev server or any other address, click and type on the
page, read its console, and take screenshots. The screenshots show on their
steps' rows, as above.

- **Hidden, and its own.** The browser is the Chrome on this Mac, started
  without a window and with a fresh profile for each run. It never touches your
  own Chrome, its tabs or its sign-ins, and it goes when the run ends. Each
  turn starts with a new one, so the agent opens the page again.
- **Steps say what they did:** "Opened localhost:1420", "Clicked Send", "Took a
  screenshot localhost:1420", not the names of the tools behind them. On Claude
  Code a turn's first browser step follows "Looked up tools", which is Claude
  Code finding the browser's tools.
- **Asking first.** In Ask first and Accept edits, and on Codex in Read only
  and Auto, opening a page asks, and so does acting on one: clicking, typing,
  pressing a key, choosing a file or running a script. Looking never asks:
  screenshots, reading the page, its console and its network requests. Full
  access never asks.
- **Always allow** covers the whole browser in that project, not the one
  address, and each agent has its own. Claude Code keeps the answer in the
  project's `.claude/settings.local.json`. For Codex, Ruddy keeps it itself, in
  its app data folder under `browser/allowed.json`, because what Codex would
  keep goes into your Codex settings for every project. To take an answer
  back, remove the project's line from that file.
- **Nothing lands in your project.** What the browser saves goes into a folder
  of the run's own, and goes when the run ends. That holds for a screenshot the
  agent gives a file name too: the browser saves it there without handing the
  picture back, and Ruddy shows the picture on the step from that file. To keep
  one, the agent copies it into the project, which asks like any other change
  there. The browser reads files from that folder only, so a file for a page's
  file chooser has to be copied there first.
- **Its state** is in Settings › Browser: Ready, or what stands in the way
  (getting ready, needs Node.js, needs Chrome). The line at the foot of the
  projects adds "· Browser" while it is ready.

The browser is Playwright's MCP server, `@playwright/mcp`, a Node program that
Ruddy hands to the agent as an MCP server (`browser.rs`): to Claude Code on its
command line, to Codex in the settings of the run's thread, to DeepSeek Harness
with the run's session, where its steps never ask first. It needs Node 20 or
later and Google Chrome. The first time Ruddy opens with this, it fetches the
server from npm into the app data folder under `browser/`: about 19 MB, one
pinned version, and nothing in the packages is run while they are fetched. Runs
started before that finishes go without a browser. `RUDDY_BROWSER=off` turns it
off.

Each agent is told, in a few lines sent with the run, where the browser saves
its files. Codex is also told that this browser is the thread's own, because a
Codex that has OpenAI's computer-use plugin reaches for that plugin's browser
first: tried with GPT-6-Luna and nothing said, it did so in five runs of six,
found that browser missing outside Codex's own app, and gave up. Codex takes
such a note in the place of your own standing instructions to it
(`developer_instructions` in its settings), so Ruddy reads yours first and
sends them along, ahead of its own. If Codex will not take the browser's
settings, or the browser cannot start, the run goes on without one and the
thread says so in a line.

A browser you set up in Claude Code yourself, with `claude mcp add`, works
beside this one, and its steps and pictures show the same way. So does one you
set up in Codex with `codex mcp add`, though its "always" is not Ruddy's to
keep: it asks with Allow once and Deny.

Checked with Codex 0.171.0 and GPT-6-Luna, through Ruddy with short real
turns: a page opened in Auto, which asked first and read "Codex wants to open
a page"; "Always"; a screenshot with its picture on the step; nothing left in
the project; and a later thread in Read only that opened the page without
asking. By replaying what Codex sent when it was asked directly: a click that
asked, Deny, Full access with a screenshot under a file name, and what Codex
says when it will not take the browser's settings or the browser cannot
start. Not checked on Codex: any of it in Ruddy's own window, a browser you
set up in Codex yourself, and a page's file chooser.

### Your own Chrome

Ruddy's browser is signed in to nothing, so a page that needs your sign-in
shows its login page there. For such pages every agent also gets your own
Chrome, through the Claude extension in it, and works there in a tab group of
its own. It can open a URL in that group using your signed-in Chrome profile.
To share an already-open tab and its current state, move it into that group.

- **How.** Claude Code starts with `--chrome`, its own way to the extension.
  Codex, Pi and DeepSeek Harness are given the server Claude Code starts for
  that, `claude --claude-in-chrome-mcp`, beside Ruddy's browser.
- **Which browser.** Claude Code, Codex and Pi are told that your Chrome is
  signed in and the other browser is not: they use yours when you ask for your
  browser or your Chrome, or when a page needs your sign-in, and the hidden one
  for anything else. They say which they used, and close the tabs they opened.
  DeepSeek Harness is told nothing by Ruddy: its session takes no such note.
- **Asking first.** On Claude Code, Claude Code decides which steps ask, in the
  modes that ask. On Codex and Pi every step asks but looking at the agent's
  tabs, reading a page, its console and its network requests, and closing a
  tab. There is no Always: each step that asks is asked about. Full access
  never asks in Ruddy. Claude in Chrome can still show its own site approval
  prompt in Chrome. Choose Allow there to continue.
- **DeepSeek Harness** cannot ask before such a step. It gets your Chrome in
  every mode anyway, so nothing it does there is asked about, in Read only
  too. A turn in Plan and a goal's rounds have no Chrome, as they have no
  browser: the interface they run on takes none.
- **Steps say where:** "Opened example.com in your Chrome", "Clicked in your
  Chrome".

It needs Claude Code, signed in to claude.ai rather than with an API key, and
the Claude extension in Chrome. Each time Claude Code starts with `--chrome`
it writes its native-messaging file into the settings folder of every
Chromium browser it knows, a folder for a browser that is not installed
included. `RUDDY_CHROME=off` turns your Chrome off for every agent.

Checked with Claude Code 2.1.326 and the Claude extension 1.0.109, each agent
told to open example.com, with Ruddy's browser there too: Claude Code on Haiku
and Codex on GPT-6-Luna, told to "use my browser", used your Chrome, asked as
above, said the title and closed their tabs; Pi and DeepSeek Harness, on
stand-in models, did the same, DeepSeek Harness in This project, Read only
and Full access without asking. These tests act in your Chrome, so they run only with
`RUDDY_CHROME_TEST=1`. Not checked: any of it in Ruddy's own window, a page
behind a sign-in, a screenshot from your Chrome as a picture on its step, and
Pi or DeepSeek Harness on a real model.

## Pages in the window

The right pane has Review and Page tabs, plus Side chat in supported threads.
The × at the top right closes the pane at any width. Switching tabs, threads
or projects hides the page. Reopening the same page can reuse the loaded view.

The Page tab shows the following kinds of content.

- **Claude artifacts.** When the agent publishes one, its step reads "Published
  …", the conversation gets a card, and if the thread is on screen the Page tab
  opens on it. Publishing again reloads it, at most every three seconds.
- **Project files.** A step that wrote an `.html`, `.htm` or `.svg` file gets an
  Open control. The file is shown with the styles, scripts and pictures beside
  it, and is read again when a later step edits a page in the same folder.
- **Local servers.** A link to `localhost`, `127.0.0.1` or `*.localhost` opens
  in the tab, which then has an address field that takes such addresses only.

Click an artifact or local server link in a reply, or right-click it and choose
**Open Link**, to view it in the Page tab. This works in older threads too.
Claude's sign-in stays in the tab with the × available. Hold ⌘ while clicking
to use your browser. Other web links open in your browser automatically.

The page is not part of Ruddy's interface. claude.ai refuses to be framed, so
each page is a native view of its own, laid over the tab (`pane.rs`), the way
Claude Code's desktop app does it. There are two views: one for claude.ai and
one for local pages, each with its own storage.

- **Signing in.** Artifacts are private, and Ruddy has no claude.ai session of
  its own, so the first artifact shows claude.ai's sign-in. Sign in there once;
  it is kept across restarts. Passkeys do not work in an embedded view: if
  Google asks for one, choose "Try another way". Google and Apple get a small
  window of their own for this, which closes when the artifact loads.
- **Where a page may go.** The claude.ai view stays on artifact and sign-in
  addresses; the local view on this computer. A page that goes anywhere else is
  put back and the address opens in your browser, as does any link that asks
  for a new window.
- **What a page may do.** Nothing in Ruddy. Every command is named in
  `build.rs` and granted to the interface's webview alone in
  `capabilities/default.json`; the page views match no capability, so their
  calls are refused, even for a local page that happens to be Ruddy's own dev
  address. Camera and microphone requests are denied, and files dropped on a
  page are not handed to Ruddy.
- **Project files** are served through a scheme of their own, rooted at the
  file's folder. Hidden files, and anything that resolves outside the folder,
  are refused, and only files inside a folder you added as a project open.
- **Menus.** The page sits above the interface, so it steps aside while a menu
  or dialog of Ruddy's overlaps it, and while a pane edge is dragged.
- **Stop is a menu item now.** Sharing the window with pages changes how macOS
  routes ⌘-keys: ⌘. reached the interface as a key press before and is taken as
  Cancel now, so Thread › Stop the Agent carries the shortcut. The other
  shortcuts are unchanged.

Claude Code leaves its Artifact tool off for scripted runs. Ruddy starts each
run with `CLAUDE_CODE_ARTIFACT=1`, and with `CLAUDE_CODE_ARTIFACT_AUTO_OPEN=0`
so Claude Code does not open the page in the browser as well. Checked with
Claude Code 2.1.292 in an environment with nothing else set: without the first
variable the tool is absent, with it the tool is there and a published page
comes back in the step's result with its address, title and version.

A large canvas (a Design artifact with many boards) opens zoomed far out in a
narrow pane; that is claude.ai's page, not Ruddy. The widen button gives it the
whole card.

## Settings

⌘, or the sliders button at the foot of the projects opens Settings in the
card, one page at a time. Its pages take the projects' place in the sidebar:
Agents, Who does what, Browser, Allowed apps, Phone and General, with a search
over every row and Back to threads at the top. Done, Esc or Back goes back, and
the projects return as they were. With the sidebar hidden, the pages are tabs
over the card. It follows candidate A of the Settings mocks (mockups/settings).

- **Agents.** Each agent is a row: its version, whether it is signed in and
  how, and a switch. An agent switched off stays out of the model picker, and
  new threads go to one that is on. A thread of an agent that is off says so
  above its box, as does a project's home when no agent is on. Open a row for
  the account (the email stays hidden until you ask for it), where the agent
  is installed, and Sign out.
- **Sign in** runs the agent's own command (`claude auth login`, `codex
  login`), which opens its page in your browser. Ruddy never sees a password or
  a key, and keeps none. The row waits, and updates when the command ends.
  "What Claude Code says" shows the command's own lines; when it asks for
  something, such as a code its page showed, there is a line to type it on.
- **Sign out** is the last row under an open agent, in red, and asks first. It
  is the agent's own sign-in, so your terminal is signed out too, and threads
  running on that agent stop.
- **DeepSeek Harness** is signed in and out inside its own app. Its row has
  **Open DeepSeek Harness** where the others have Sign in and Sign out, and
  lists the models your account brings. Nothing is followed while you sign
  in there: Ruddy asks again when its window comes back to the front.
- **Pi** has no one sign-in: it runs on model providers, several at once.
  Its row says what is ready and opens a page of them: every provider Pi
  knows on the left, the connected ones first, and the open one on the right
  with its models. A provider is connected with an account, on its own page in
  your browser (some show a code to type there), or with an API key. Whatever
  Pi asks for along the way shows as a field, and the answer is handed to Pi.
  A key you type goes straight to Pi, which keeps it in its own
  `~/.pi/agent/auth.json`; Ruddy keeps nothing. A key in your environment, or
  an endpoint in Pi's `models.json`, shows as connected, with where it comes
  from. **Sign out** and **Remove the key** ask first: Pi in your terminal
  loses it too, and threads running on that provider stop. All of this goes
  through Pi's own code, in a small script Ruddy runs with Node
  (`src-tauri/src/pi/bridge.mjs`), because Pi's own `pi auth login` wants a
  terminal. Where that script cannot run, the page says so and names the
  terminal command.
- **An agent that is missing** shows the command that installs it.
- **Browser, Allowed apps, Phone, General:** the browser's state, the apps
  every thread may use, the phone, then the theme (System, Light or Dark) and
  Ruddy's version and updates.
- **Updates:** Automatic updates (on unless you turn it off), and Check now.
  Ruddy asks GitHub for the newest published release 8 seconds after it starts
  and every 6 hours, downloads a newer one quietly, and checks its signature.
  **Update** then shows above the foot of the projects (a dot on the sidebar
  button while they are hidden); it restarts into the new version once no
  thread is running, and quitting installs it too. A failed check shows
  nothing. How releases are made: [RELEASING.md](RELEASING.md).

The Sign in buttons in the model picker and above a composer lead here too.
Ruddy asks the agents who is signed in when it starts, each time its window
comes to the front, and when you press Check again.

A sign-in is one process for each agent (`signin.rs`). What it prints is passed
on as plain words, so a change in the agent's wording changes nothing here: the
only thing Ruddy reads from it is a web address, for Open the page again. How
it ended is taken from the command, and the agent is then asked again who is
signed in. A sign-in ends with the window.

All three agents run threads. Codex says how it is signed in (ChatGPT, or an API
key) but not as whom, and DeepSeek Harness says neither: Ruddy tells from the
models it lists. An agent Ruddy could sign in to but not run would say
"Can't run yet" where its switch would be, with a hollow dot, so that being
signed in never reads as being ready.

## Model, thinking and mode

One chip under every composer opens the pickers: an agent's models, the
thinking level, the speed and the mode. They apply to the next message, in any
project, and each agent keeps its own picks. The models and each model's
thinking levels come from the agent itself (each is asked when Ruddy starts),
so they match your plan. Anything left on Default uses your own setting in
that agent. On a project's home, where the box sits high on the page, the
pickers open below it. Where the box is too narrow for the thinking levels beside
the models, they move to a button at the bottom of the panel.

Claude Code's modes:

| Mode | What the agent does |
|---|---|
| Ask first | Asks before changing files or running commands |
| Accept edits | Changes files without asking; still asks before commands |
| Plan | Reads and proposes a plan; you approve it in the thread before anything changes |
| Auto | Works without asking; Claude Code's safety check stops risky actions |
| Full access | Changes files and runs commands without asking. The picker turns red |

Codex's modes, under the names Codex gives them:

| Mode | What Codex does |
|---|---|
| Read only | Reads and answers; asks before it changes a file or runs any other command |
| Plan | Reads and proposes a plan; you approve it in the thread, and Codex then carries it out in Auto |
| Auto | Works inside the project; asks before going outside it or online. The one used when none is picked |
| Full access | Gives Codex unrestricted file and network access. Codex can still ask before running commands it flags as dangerous or taking steps in an app. The picker turns red |

DeepSeek Harness's modes. The names are Ruddy's: the harness calls three of
them `read-only`, `workspace-write` and `danger-full-access`, and Plan is its
plan mode, which it is put in by a command:

| Mode | What DeepSeek Harness does |
|---|---|
| Read only | Reads and answers; asks before each change |
| This project | Works inside the project; asks before each step outside it. The one used when none is picked |
| Plan | Reads and proposes a plan, asking before each change; you approve it in the thread, and the harness then carries it out in This project |
| Full access | Changes files and runs commands anywhere without asking. The picker turns red |

It has no Default model, since the one it would start on by itself wants an
API key: the first model your account lists is used until you pick one. Its
thinking levels are Off, Low, High and Max, and it has no Fast.

Read only is stricter here than the setting of that name in Codex, which
leaves the asking to the agent: tried with GPT-6-Luna, the agent said it could
not write and stopped. Here Codex itself asks. Plan is Codex's plan mode and
not one of its three access settings: Ruddy runs it where nothing can be
written. Fast is offered for a model that has Codex's Fast tier.

## Commands

Type `/` at the start of the box, or press the `/` button under it, and Ruddy
lists what can be done from there. The kinds of command are on a rail (This
thread, How it runs, the agent's own, Ruddy), the commands are beside it, and
a line under them says what the one the keys are on will do. Typing narrows
the list: a word finds a command by the start of any word of its name, by how
it is typed, and by the agent's own word for it (`/effort` finds Reasoning,
`/clear` finds New thread). ↑ and ↓ move, ↩ or Tab picks, Esc closes. The `/`
button sets aside words already in the box and gives them back after the pick.

A pick does one of three things:

- **Done at once**, by Ruddy: Stop, Status, Usage, Copy last reply, Export,
  Fork thread, New thread, Plan mode, Fast, Review panel, Settings, Hide
  sidebar. Typed whole, ↩ does it and nothing is sent.
- **Opens its choices in place**: Model, Reasoning, Access, Theme. The row
  says what is picked now. A word after the command narrows the choices
  (`/reasoning hi` and ↩), and ⌫ goes back to the list. The picker under the
  box stays, and shows the same picks.
- **Written into the box, to be sent**: Goal, Loop, Side question, Compact,
  Rename, and everything the agent lists for itself. The command is tinted
  and grey words say what goes after it. What a command does is said in the
  list only: the box writes a line under it in three cases, when the command
  cannot be sent yet (and why), for a loop (what is sent and how often), and
  when the word is no command here. Most go to the agent as a message, and
  show tinted in the thread. A loop, a side question and a new title are Ruddy's own doing
  (below).

A command that works on a thread is listed where there is none too: at a
project's home, and while a fork is being written. Its row is greyed and says
"Open a thread first", and picking it says why and sends nothing. So `/side`
or `/compact` typed there finds its command, and not only what happens to
start with the same letters.

What an agent lists comes from the agent, with its models: Claude Code's own
commands and your skills there, Codex's skills, Pi's saved prompts, skills and
extension commands, and Pi's own `/compact`, which Ruddy asks for with Pi's
`compact` request. DeepSeek Harness lists none to a client; Ruddy lists the
two of its own that a thread here can use, `/goal` and `/compact`, which the
harness runs only on its other interface. Each is written
the way its agent spells it, `/code-review` for Claude Code and `$imagegen`
for Codex, and its row names the agent. The list is asked for outside any
project, so a command a project defines for itself is not in it; typed, it
still reaches the agent.

Ruddy leaves out of an agent's list what it does itself under its own name
(Claude Code's `/model`, `/effort`, `/fast`, `/clear`, `/compact`, `/goal`,
`/context`, `/usage`, `/autocompact`), what only changes the agent's own terminal or settings
(`/color`, `/config`, `/focus` and the like), and Claude Code's `/loop`, whose
timer dies with the turn: a run in Ruddy is one process per turn.

Codex tells a client its skills and none of its own commands. Ruddy lists the
four it has a request for: `/goal`, `/compact`, `/review` and `/init`. Codex
reads none of them as a command when it comes as words in a turn, so each is
asked for by its own request (or, for `/init`, sent as the instruction Codex's
terminal sends for it), and the thread shows what you typed.

- **Goal** is the agent's own, on Claude Code, on Codex and on DeepSeek
  Harness: it keeps working until what you wrote is true, checking by itself,
  and `/goal clear` ends it early. Claude Code does it inside one turn. Codex
  and DeepSeek Harness do it turn after turn, starting each turn themselves,
  so the thread stays at work between them; a strip over the box shows the
  goal, how long and how many tokens it has taken, and Clear. Stop pauses such
  a goal and the strip says so, with Carry on and Clear; a plain message does
  not wake it. Met, it says so until you dismiss it. A goal that was running
  when Ruddy closed comes back paused: Codex would carry it on by itself the
  moment the thread was opened again, so Ruddy tells Codex it is paused before
  opening the thread. DeepSeek Harness's is told with its own `/goal` command
  ("Threads on DeepSeek Harness" says how), and cannot be set while Plan is
  picked: the row is greyed there and says so. Claude Code's goal has no strip
  yet. Pi has no Goal row.
- **Loop** is Ruddy's own, the same on every agent: `/loop 5m check the build`
  sends "check the build" now and again every five minutes. Without a time it
  is every ten minutes; a minute is the least, a week the most; `/loop stop`
  ends it. The agent gets the words, not the command. Each later sending is a
  line across the thread ("Sent again by the loop"), not a message of yours. A
  strip over the box says what is sent, how often and when next, with Send now
  and End loop. The loop counts down only while Ruddy is open and the thread
  is idle: a sending that falls due while the agent works goes out when it is
  done, and a loop started while the agent works waits for that turn to end.
  Closing Ruddy, Stop, or a run that fails pauses it, and the strip says which,
  with Carry on.
- **Side question** asks the thread's agent something while its work goes on.
  It is listed under the agent's own word for it, `/btw` on Claude Code and
  `/side` on Codex, and either word works on both. The answer comes in a card
  over the box, and neither
  it nor the question joins the thread, here or in the agent's own record.
  Claude Code has a request for it, which a run answers between its steps; an
  idle thread is asked in a process started for the question. Codex answers in
  a copy of the thread that it does not keep, which may read and nothing else.
  DeepSeek Harness and Pi cannot be asked yet, and have no row.
- **Compact** (`/compact`, and `/compaction` finds it) is the agent's own, on
  all four agents; Ruddy never compacts by itself. On Claude Code the thread says "Conversation
  compacted: 7.5k tokens, down from 27.1k." Claude Code sends the replies it
  kept once more after that; Ruddy has them already and shows each once. On
  Codex it is a request, not a message: Codex sums the conversation up in a
  turn of its own, and the thread says "Conversation compacted, down from
  245k tokens." (Codex's last count before it). On Pi it is Pi's own
  `compact` request; words after `/compact` tell it what to keep, and the
  thread says "Conversation compacted, down from 4.4k tokens." On DeepSeek
  Harness it is the harness's own command, and the thread says how much became
  a summary. When an agent compacts by itself in a long thread, the thread
  says so the same way: Claude Code, Codex and Pi as it happens, DeepSeek
  Harness at the end of the turn, from its record of the session (over ACP it
  says nothing of it).
- **Auto-compact** (`/autocompact`, Claude Code only, as in Claude's app):
  alone it opens the Context card; with a size (`400k`, `1m`) or `auto` it goes
  to Claude Code, which saves it for the model in its own settings (every
  Claude Code session on that model follows it, Claude's app too) and replies
  "Auto-compact window for Opus 5.5 set to 400k tokens". Mid-turn it waits for
  the turn to end, as Claude Code's other commands do.
- **Status** (`/status`, and `/info` and `/mcp` find it) opens a
  card over the box. No message is sent, no model is called, and nothing joins
  the thread. First comes what Ruddy knows: the thread, the agent and its
  version, the model, level and mode the next message goes with, the folder.
  Then what the agent says of itself. Claude Code gives the rows of its own
  status screen (session, sign-in, account, MCP servers) and how full the
  context is, with what fills it; a run that is at work answers between its
  steps, and an idle thread is asked in a process that carries the session on
  and is given no message. Codex says who is signed in and on which plan, and
  how full the thread is, which it reports after each reply and Ruddy keeps
  with the thread; a thread that has had no reply since Ruddy began keeping
  count says so. DeepSeek Harness's part is its version, what it is signed in
  with, the session, the goal if the thread has one, and how full the context
  is, which it reports after each reply and Ruddy keeps the same way. At a
  project's home the card is about the agent picked there. Pi's part is how
  full the context is, which it says with each reply. All of it is the count
  the ring in the box shows (see "How full the context is").
- **Usage** (`/usage`, and `/cost`, `/stats` and `/limits` find it) is the same
  kind of card: what the thread has used (tokens; on Claude Code also what
  they would cost at API prices, and the lines changed), and how much of the
  plan is used, window by window, each with a bar and when it starts again.
  The numbers are the agent's own count. Claude Code and Codex only.
- **Rename** (`/rename New title`) gives the thread another title. Claude
  Code's and Codex's own records take the name too, so the thread is found by
  it in their own lists. If the agent does not take it, Ruddy's title stands.
- **Copy last reply** (`/copy`) copies the agent's last reply as Markdown, and
  **Export** (`/export`) saves the thread as a Markdown file where you pick:
  each message under who said it, the agent's steps as a list. Both are
  Ruddy's own, the same on every agent, and a line over the box says what was
  done. After an export the line names the file: a click on it opens it in
  the app the Mac opens Markdown with (its name is the tooltip), and the
  folder button shows it in Finder. Ruddy opens only the files it exported
  since it started, and only while they are still Markdown files where they
  were saved. That line stays until it is closed, a message is sent or
  another thread is opened; the others go after six seconds.
- **Review** and **Init** on Codex are Codex's own. `/review` has its reviewer
  look at what is not committed, and `/review` with words after it at what
  the words say. `/init` has it write an `AGENTS.md`. On Claude Code the same
  jobs are its `/code-review`, `/security-review` and `/init`.
- **While the agent works**, Stop comes first. Claude Code reads a command only
  as a turn's first message, and a follow-up would reach it as plain words, so
  its commands are greyed, say "After this turn", and ↩ does not send one.
  Settings, Ruddy's own actions, Loop, a side question, Status and Usage work
  as ever. Codex's goal and skills and Pi's commands can be sent mid-turn; its
  `/compact`, `/review` and `/init` wait for the turn to end, and say so, as
  do DeepSeek Harness's and Pi's `/compact`. A goal for DeepSeek Harness sent
  mid-turn waits for the turn to end and is set then.
- **Not a command**: a slash and a word Ruddy does not know is sent as you
  wrote it, and the box says so first. A path (`/Users/…`) is never taken for
  one, and a command counts only at the very start of a message.

In the box the tint is a layer over the text area, set in the same type on the
same lines, so each letter sits on its own; the text area keeps the cursor and
the selection.

## How full the context is

Candidate A of the context mocks (canvas row "Context window"). Every agent's
thread says how full its context is, measured the way the agent's own window
measures it, and kept with the thread (`src-tauri/src/context.rs`,
`src/lib/context.ts`, `src/components/ContextMeter.tsx`).

- **The ring** sits beside the mic once the agent has said how full the
  thread is; nothing is drawn before that. Below 75% it is the ring alone, in
  the text colour. From 75% the percentage is written beside it and it turns
  amber; from 90% it is red, and one line under the box says when the agent
  compacts by itself, with **Compact now**. Pointed at, it says the
  percentage, the tokens ("812k of 1M tokens") and where the agent compacts.
  In a narrow box the number gives way first, then the model's name shortens.
  Compacted and not counted again yet, the ring is an empty dashed circle.
- **The card** (the ring pressed, or `/context`) floats over the thread
  from the box's right edge, like the model's panel, so nothing under it
  moves; a click elsewhere or Esc closes it. It has a bar of what fills the context (Claude Code names its parts, asked
  when the card opens, at no cost; the other agents give one number), the free
  space and what the agent keeps free to compact in, one line of what is in
  use (when the agent compacts is that line's tooltip, and what compacting
  does is the button's), **Compact now** (every agent; it waits while the
  agent works) and **New thread**. On Claude Code it also has Claude's choice
  of **Auto-compact window**: Auto (the window Claude Code picks for the model)
  or 1M to 200k; a size the thread already holds within 50k of cannot be
  picked, and picking one sends `/autocompact` with it. The bar is a meter for screen
  readers, and the ring is a button named with its value.
- **How each agent counts.** Claude Code: all that the last request read
  (input and cache tokens, as its own status line counts them), with every
  reply; it compacts at its window less its 33k buffer. The window is the one
  Claude Code names, asked at the end of every turn at no cost: the model's,
  or a smaller one set with `/autocompact` or picked by Claude Code itself on
  "auto" (2.1.334 picks 400k for 1M models on some accounts, so 367k; the
  thread then says so once, as Claude's app does). The model's window from a
  run's start or result never widens it. After a compaction Claude Code is asked how full it is once
  the run is over, and the thread's notice says what it is down to in that
  measure. Codex: `thread/tokenUsage/updated` after each reply; it compacts at
  90% of the model's whole window (the window it reports is 95% of that).
  After a compaction the count comes with Codex's next reply.
  DeepSeek Harness: `usage_update` after each reply; it compacts at 80% of the
  window, or sooner when what a reply may write and 65,536 more would not fit
  above that: 727,040 of 1,048,576 on its DeepSeek models, which may write
  256,000. Ruddy reads the window and what a reply may write from the
  harness's record at the end of each turn (`dsh/record.rs`). After `/compact`
  the count comes with the next reply. Pi: each reply's usage, and
  `get_session_stats` at the end of a turn, which is what its own footer
  shows; it compacts when `compaction.reserveTokens` (16,384) are left, read
  as Pi reads it: the model's own entry under `compaction.modelOverrides`
  first, and the project's `.pi/settings.json` only when Pi trusts the project
  (its `trust.json`, or `defaultProjectTrust: "always"`; a run of Ruddy's has
  no one Pi could ask). After a compaction the count comes with the next reply.
- **Older threads** get a count when Ruddy starts, from the agents' own
  records: Claude Code's session file (or Claude Code asked, at no cost, where
  a compaction came last or the model's window is not known yet), Codex's
  rollout (always read, since it is newer than a saved count when a run was
  cut short), Pi's session file and its list of models. DeepSeek Harness keeps
  nothing Ruddy reads, so its threads count from their next reply.

Not built: a count on the sidebar's threads. Not checked: a real model
compacting on Pi or DeepSeek Harness (their stand-ins were), a real Codex run
with the new note.

## Attachments and dictation

The composer follows candidate A of the composer mocks.

- **Attach** with the plus button, ⌘U, paste, or by dropping files anywhere on
  the window. Images, PDFs and text files go to the agent with the message.
  Images are shrunk to 2,000 pixels on the long side (Claude scales larger ones
  down anyway) and redrawn as PNG or JPEG when Claude would not take them as they
  are. Videos, audio and other files are refused with a note.
- **Long pastes** (over 20 lines or 2,000 characters) become a card tagged
  PASTED that shows their first lines, as in Claude's chat, instead of filling the
  box. ⌘⇧V (Edit › Paste as Text) pastes as text however long; the first card says
  so, with "Put it in the box" to undo it. A paste over 512 KB is refused when it
  is pasted. Click a card, or press Return on it, to open the whole text: before
  sending it can be edited there, moved into the box as text, or removed (Delete
  on a card removes it too). Text files open the same way, named instead of tagged.
- **After sending**, a paste stays on its card above the message and opens to the
  whole text with Copy. Copy message gives the pastes and then the words. A thread
  started with only a paste is named after the paste's first words, and Fork from
  here puts the message back in the box with its pastes and files.
- **Screenshot** opens macOS's own picker: drag over an area, or press Space and
  pick a window.
- **A file in this project** adds `@path` to the message for the agent to read,
  instead of attaching a copy.
- **Stop** a run from the composer too: while the agent works on the open
  thread, Stop sits beside Send (or press ⌘.).
- **Dictate** with the mic or ⌘⇧Space. On Mac, the recorder shows the language it
  listens for as a little mochi beside the clock; click it to pick **中文 + English**
  for both languages in the same sentence, 中文（普通话） for Mandarin, English (US),
  or System language (the default). Switching keeps what was heard and listens on in
  the new language. Ruddy remembers the choice for both the button and the shortcut,
  and the mic's tooltip names it.
  In bilingual mode the Mandarin model previews the sentence. When you stop,
  Ruddy checks the English passages against a second local model using word
  timings and confidence scores. Short names and technical terms may need edits.
  The words appear in the box as you speak,
  dimmed until they settle. Stop (or ⌘⇧Space) keeps them, ✕ or Esc drops them,
  and Enter or Send stops and sends. Listening ends by itself after five minutes.

Attachments reach Claude Code inline with the prompt: images and PDFs as content
blocks, text inside an `<attachment>` tag. Each sent message's files are kept in
the app data folder (`attachments/<message id>.json`), so a follow-up that waits
for the agent's next turn still has them, and the window can read a paste back
(`message_attachments`). The thread itself keeps only a text's first four lines,
for its card.

Speech becomes text on this Mac, through macOS's own speech models (macOS 26 or
later; the first use may download the model for your language). The helper is
compiled from the Swift files in `src-tauri/dictate/` during the Rust build, with the
Swift compiler from Xcode or its command line tools. Without it Ruddy still
builds, and the mic says dictation is missing.

In a packaged app (`npm run tauri build`) the helper sits beside Ruddy in
`Contents/MacOS`: `build.rs` copies it to `src-tauri/binaries/`, and
`tauri.macos.conf.json` has the bundler take it from there and sign it. The app
carries the microphone note macOS shows (`src-tauri/Info.plist`) and the
entitlement the hardened runtime needs for the mic (`src-tauri/Entitlements.plist`).

During `npm run tauri dev`, macOS asks for the microphone on behalf of the app
that started the dev server (your terminal, or Claude), not Ruddy.

## Review

Review shows what has changed in the project folder since the last commit. It
follows candidate A of the review mocks, with D as its wide view.

- **Every changed file in one scroll.** Each file's header stays at the top while
  you read it: New, Edited, Deleted or Renamed, its folder, and the lines added
  and removed. "N files" opens a list to jump to one; Fold all folds them all.
  Files with more than 400 changed lines start folded.
- **Lines.** Changed words are marked inside a changed line, and code is coloured
  by its language. Unchanged lines between changes are folded: click to show
  them, 200 at a time. A new file longer than 16 lines shows its first 12.
- **Pictures** show as pictures, before and after for an edited one. An SVG
  switches between Picture and Source.
- **The wide review** (⤢, or Side by side in a narrow panel) covers the whole
  card: the files on the left, one column or side by side on the right. Esc or
  Conversation goes back; a draft in the composer stays.
- **Comments.** Hover a line and press + to comment on it. Comments collect in a
  tray, and Send posts them to the open thread as one message, with the file,
  the line and the line's text for each. From a project's home, they start a
  new thread.
- **A file's menu** has Show in Finder, Copy path, and Ask about this file, which
  puts `@path` in the composer.
- **Installed packages fold into one row.** New files in a folder of installed
  packages that git doesn't ignore (`node_modules`, `.pnpm-store`, `.tox`, or a
  Python virtual environment: `.venv`, or any folder holding a `pyvenv.cfg`) are
  not listed one by one. Each such folder is one dashed row after your own files,
  "Packages .venv/ · 153 new files · 8 packages", and the count bar links to it.
  Opened, it has a line per package with its version, files and lines (a Python
  package's RECORD says which files are its, so a `bin/` script or a `.so` counts
  under the right package). A package's files are read only when you open it,
  then show as one-line rows that open as cards. Past 5,000 new files in one
  folder Ruddy stops counting and says so. The Review tab counts your own files
  only. Mocked as "Review with many new files", candidate A
  (`#artboard-ManyFilesA` on the mocks canvas).
- **Nothing is left out without saying so.** Up to 500 of your own new files are
  listed; past that the list ends with "1,300 more new files in pelican/frames
  aren't shown" and Show 500 more. New files are read up to 12 MB in all, so a
  refresh stays quick; past that a new file says it wasn't read.

Wrap and the layout are remembered. The panel refreshes while agents work, at
most about once a second, and when the window comes back to the front.

## Window

The window follows candidate A of the layout mocks: the projects down the left,
and one card beside them holding the conversation and the right pane. There is
no bar across the top. On macOS the close, minimise and zoom buttons sit at the
top of the projects column, and you drag the window by that row or by the
card's head.

- **The sidebar button** (`src/App.tsx`, `.side-toggle`) comes right after the
  window buttons and stays in that spot whether the projects show or not, as
  Apple's guidelines ask of a toolbar's leading edge (candidate B of the
  top-left corner mocks). View › Hide Sidebar does the same, with ⌘B, the key
  Claude, T3 Code and VS Code use; ⌃⌘S, Mail's and Notes' key, works too. The
  menu item reads Show Sidebar while the projects are hidden, and the button's
  tooltip names the key. In full screen it moves to the window's edge.
- **The projects column** (`src/components/Sidebar.tsx`) starts with the pixel
  duck and the name, after the sidebar button; a narrow column keeps only the
  duck. Every project follows as a section, as Claude Code groups sessions by
  folder (candidate B of the fold mocks): a header with an arrow, the
  project's name, a count of the threads waiting on you or three dots while
  one works, then its threads, with their state and how long ago they were
  active. Sending a message to a thread, worker, or fork moves its group to
  the top. Past five, a row with "N more", and a badge for those of them
  waiting on you, shows the rest; "Tuck away" hides them again.
- **Folding.** A click on a header (or Enter on it) folds the project or opens
  it again; any number can be open at once, and the folds are remembered
  (`ruddy:folded-projects` in the window's storage). A folded header says how
  many threads it holds. The thread on screen still shows under its folded
  header. Under the pointer, or with the header focused, + (New thread there,
  box ready) and ⋯ show beside it; ⋯, or a right-click on the header, opens
  New thread, Fold others (as Claude Code's "Collapse others") and Fold all
  (Open all once every project is folded). A project with no threads has no
  arrow, and a click on it opens its home. The threads slide shut and open
  (none with reduced motion).
- **At its foot**, one line names the agents that are ready (and the browser,
  beside a single agent), or says what the first one needs: "sign in", in red.
  It opens Settings, as does the sliders
  button beside it. Then light or dark (Ruddy follows the system until you
  pick).
- **The card's head** (`src/components/CardHead.tsx`) shows the open thread's
  title, its agent and model, its state, and Stop while it runs; then Review
  with the number of changed files. On a project's home, ⋯ opens a menu with
  the project's folder and Remove from Ruddy.
- **A project's home** (`src/components/Home.tsx`): the duck asks what's next,
  the composer sits under it, and the threads waiting on you are listed below,
  each with Open.

⌘[ and ⌘] go back and forward between the places you visited, as before; they
have no buttons now.

Drag the edge between the projects and the conversation, or Review's left
edge, to make either wider or narrower; double-click an edge for the usual
width. Each edge also takes the arrow keys once Tab reaches it. The
conversation always keeps at least 400 pixels beside Review (`src/lib/panels.ts`
has the limits, which `styles.css` repeats). Esc, or the window losing focus,
calls a drag off and puts the width back.

Drag the projects' edge under half their narrowest width (100 pixels) and they
close, as Claude's sidebar does: they go while you drag, come back if you drag
back out, and close when you let go, keeping the width they had before that
drag. With the projects hidden, the card's left edge brings them back the same
way: drag it out past 100 pixels and they follow the pointer, or click it to
open them as they were (⌘B and the sidebar button still work). The right pane
(Review or Page) does the same under 160 pixels, half of its 320, and comes
back from the card's right edge; on a narrow window, where it lies over the
conversation, closing it that way is not remembered, as with its button. Both
strips start under the card's head, which still drags the window, and leave the
window's outer 4 pixels to macOS for resizing it; the right one is 8 pixels
wide, so the conversation's scrollbar stays free. All of it lives in
`ResizeHandle.tsx` (`showing`, `EdgeStrip`).

The in-app duck and the desktop icons share the pixel grid and palette in
`src/assets/duck.json`. After editing the duck, run `npm run icons` to refresh
`app-icon.png` and the desktop assets in `src-tauri/icons`.

Hiding the projects and Review, and their widths, are remembered. With the
projects hidden, the head starts after the window buttons and the sidebar
button, and so does a widened Review or page. As the conversation narrows, the
head drops the model, then the agent, then the words beside dots and icons. On
narrow windows Review slides over the conversation.

Everything in the top row sits on one line, 34 pixels from the window's top:
the window buttons (`trafficLightPosition` y 36 in `tauri.conf.json`; Tauri
puts their middle at y − 2), the sidebar button, the duck, the card's head and
the right pane's head. From macOS 26 the window buttons are 14 pixels across
and end 80 pixels from the left (72 before), and the room left for them in
`styles.css` follows that. In a background window macOS greys the window
buttons, and the duck and the sidebar button fade with them: `chrome.ts` sets
`data-focus` from the window's own focus, so clicking into a page in the Page
tab does not count.

Double-clicking where you drag the window (the projects' top row, the card's
head, the gaps around the card) does what System Settings › Desktop & Dock says
a title bar does: zoom, minimise, or nothing. Fill zooms too; for this window
both fill the screen, and a second double-click puts it back. Tauri's own drag
script always zooms, so `chrome.ts` takes the double-click first, by the same
rules as that script (not on buttons or fields, not if the second click moved),
and `titlebar.rs` reads `AppleActionOnDoubleClick` each time, so a change in
System Settings counts at once.

## Not built yet

- Titles written by a model.
- Compacting from the list on Pi (it has a way).
- For commands: a strip for Claude Code's goal; a goal on Pi; a side question
  and Usage on DeepSeek Harness and Pi (the harness has neither, and no plan
  limits to report), and the agent's part of Status on Pi; a loop that goes on
  while Ruddy is closed, and one that keeps its attachments (only the first
  sending has them); a review of a branch or of one commit; undoing a turn; the commands a project
  defines for itself in the list; DeepSeek Harness's skills, which it lists
  to no client, and its `/feedback` and its own export, which only its own
  window has; keys for the list's rail (it takes the mouse only).
- For the thread menu: Move to another project; Open in a new window; picking
  several threads with the keyboard alone (⇧ and the arrows); Undo by ⌘Z (the
  line's Undo button does it).
- For forks: Claude Code's "Rewind to here" and editing a sent message; its
  `/fork` command; a fork on another agent than its thread's; keeping a fork
  draft while you look at another thread.
- Worktrees: a fork copies the conversation but shares the project's files,
  and the Review panel shows the whole working tree rather than one thread's changes.
- Review by turn or by thread, which needs a snapshot of the files at each
  turn; and marking files a running thread is still changing.
- Opening a changed file in your editor from Review (the app may only reveal
  files in Finder for now).
- Watching an agent's browser: each run's browser is hidden, and it is not the
  page the Page tab shows.
- Keeping an agent's browser open between turns: a follow-up starts with an
  empty one, and an agent that acts on the page straight away loses a step or
  two finding that out before it opens the page again.
- Browsing in the Page tab: it shows artifacts and local pages only, one at a
  time, with no back and forward, no tabs and no device sizes.
- A way to sign out of claude.ai in the Page tab, or to clear what its pages stored.
- Opening an artifact link on the board it names: a canvas loads its overview.
- Pages for threads that ran before Ruddy kept them: their steps still read
  "Used Artifact", though the links in their replies open in the tab.
- Telling a page that failed from one that is slow: a page still loading after
  25 seconds is called failed, because the load error itself does not reach Ruddy.
- Pictures for threads that ran before Ruddy kept them (Claude Code's own
  transcript still has them), and small thumbnails: a tile loads the whole picture.
- For media in replies: files named only in a step (a command's output, a file
  a step read), the files of a turn that is still running, a video's or a
  sound's own picture for the Review panel, and files outside the project.
- Commit and Create PR.
- On Pi: PDFs; a plan mode (Pi's own is an extension); "Always" for anything
  but the browser; the questions your own extensions put to you; what the
  agent thinks while it works; a form for local and custom endpoints (they are
  written in Pi's `models.json`, which the page shows); keys from your shell
  when Ruddy is opened from the Dock and not from a terminal, since an app
  opened that way does not get the shell's variables; more than the first 60
  models on a provider's page (the picker has them all); Pi's own mark and
  the providers' (letters stand in).
- On Codex: PDFs; its Ultrafast speed; the pictures Codex makes itself; the
  questions and forms Codex or another server can put to you, which are
  answered as skipped, in Plan too, where Codex asks the most; "always" for a
  tool of a server you set up in Codex yourself; and what its helper agents
  do, beyond the step that starts one.
- For a plan of Codex's: choosing the access it is carried out with (it is
  Auto), and a plan that still waits after Ruddy was closed.
- Taking back an "always" for the browser from Settings: Claude Code's is a
  line in the project's `.claude/settings.local.json`, Codex's a line in
  Ruddy's `browser/allowed.json`.
- On DeepSeek Harness: PDFs; the questions it can put to you (Ruddy has no
  card for them, so the agent asks in its reply); the browser, and pictures
  from steps, in a goal's rounds and in Plan; "Keep planning" with a note of
  your own on a plan's card (write the note as a message); a goal with a file
  attached; a title passed on to the harness; a fork cut inside a turn that
  never ended; asking before a step of the browser; replies that appear
  word by word; and telling a stored API key from no sign-in at all, which
  Settings shows as a sign-in it could not check.
- For Ruddy's swarm: asking you before each hand-off, and moving a part to
  another agent once it has started; letting its command through unasked on
  DeepSeek Harness and Pi (a leading thread there shows the usual request for
  it); a setting for how many work at once and for what asked agents may do
  without asking (they keep their own way of asking, or get Full access under
  a leading thread in it; the same agent as the leading one works as it does); remembering a pick from a card; a swarm in a
  fork; folders of their own for the agents (they share the project's, so the
  brief has to keep them apart); and a leading thread on Codex, DeepSeek
  Harness or Pi has not been run for real. Codex in Read only cannot reach the
  app from inside its sandbox and has to ask to run the command outside. Where
  Ruddy answers requests: a leading thread hears of one only after the step it
  is on (a long one holds it back), and on DeepSeek Harness only when it waits
  or its turn ends; a question an agent asks
  (not a request to be allowed a step) is not passed on; "always" is yours
  alone to give; a denied agent's own step still says the user denied it, and
  the reason follows as a message; and DeepSeek Harness and Pi have not been
  run as the agent whose request is answered.
- Other agents, such as Gemini CLI.
- Other ways to sign in than the agent's usual one: Anthropic Console or single
  sign-on for Claude Code, a code on another device or an API key for Codex.
- Turning dropped audio files into text.

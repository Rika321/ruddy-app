<p align="center">
  <img src="app-icon.png" width="96" alt="Ruddy's pixel duck" />
</p>

<h1 align="center">Ruddy</h1>

<p align="center">
  One desktop app for the coding agents already on your Mac:<br />
  <b>Claude Code</b>, <b>Codex</b>, <b>DeepSeek Harness</b> and <b>Pi</b>, organized by project.
</p>

<p align="center">
  <img src="docs/images/hero.png" alt="Ruddy: a manager thread handing work to Claude Code, Codex and DeepSeek Harness, light and dark" />
</p>

## Why Ruddy

- **Projects first.** Your folders sit down the side, each with its threads. Click a project and ask, and a new thread starts.
- **Every agent, one box.** Pick Claude Code, Codex, DeepSeek Harness or Pi from the same model picker. Each thread shows which agent it runs on.
- **No new accounts.** Ruddy uses each agent's own sign-in. It never stores a password or an API key.
- **Stay in control.** Choose a mode such as *Ask first*, *Read only* or *Full access*, approve commands where they happen, and send or queue follow-ups while the agent works.
- **Review what changed.** See every changed file in one scroll, or open the wide side-by-side view.
- **Let agents work as a team.** Pick **Ruddy** as the model and it splits the job, hands parts to your other agents and collects their results.

## Quick start

### 1. Download

**[Download Ruddy for Mac](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_0.1.0_aarch64.dmg)** (Apple Silicon, `.dmg`). Open it and drag **ruddy** into Applications.

> [!NOTE]
> Ruddy isn't notarized by Apple yet, so macOS blocks it the first time. Open **System Settings › Privacy & Security** and click **Open Anyway**. If macOS says the app is damaged, run this once:
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/ruddy.app
> ```

### 2. Add an agent

Ruddy drives agents you already have. Install at least one and sign in:

| Agent | Install | Sign in |
|---|---|---|
| Claude Code | `claude` CLI | `claude auth login` |
| Codex | `codex` CLI | `codex login` |
| DeepSeek Harness | the desktop app (Ruddy uses its `dsh` command) | inside its own app |
| Pi | `pi` CLI | add providers in Pi, or in **Settings › Pi › Providers** |

You can also sign in from Ruddy's **Settings** (⌘,).

### Or build from source

You need [Rust](https://rustup.rs) and Node 22+.

```bash
git clone https://github.com/Rika321/ruddy-app.git
cd ruddy-app
npm install
npm run tauri dev     # run it
npm run tauri build   # or make your own .dmg in src-tauri/target/release/bundle/dmg
```

> [!TIP]
> If Google Chrome is installed, every agent run gets a hidden browser of its own. Agents can use it to open your dev server, click around and take screenshots.

## Example: your first thread

1. **Add a project.** Click **+** next to *Projects* and choose a folder, for example `~/code/my-app`.
2. **Ask.** On the project's home, type a task and press **↩**:

   ```text
   The send button's arrow disappears in dark mode. Find out why and fix it.
   ```

3. **Pick an agent and a mode.** The chip under the box opens the model picker. *Ask first* means the agent asks before it runs a command or changes a file.
4. **Watch it work.** Steps appear as they happen (*Read src/composer.css*, *Ran npm test*). When it asks, click **Allow once**, **Always** or **Deny**.
5. **Follow up anytime.** **↩** hands a message to the running agent now. **⌘↩** queues it for the next turn.
6. **Review.** Click **Review** to see every file the agent changed, and comment on lines to send notes back.

<p align="center">
  <img src="docs/images/home.png" width="49%" alt="A project's home: 'What's next in duck-dash?' with tasks waiting on you" />
  <img src="docs/images/dark.png" width="49%" alt="A Claude Code thread in dark mode, with screenshots on its steps" />
</p>

## Example: a team of agents

Pick **Ruddy** (the duck) in the model picker, then a model to lead. Describe the whole job:

```text
Make a first playable of Duck Dash, a pixel-art endless runner.
Claude Code builds the game loop, Codex draws the sprites,
and DeepSeek Harness writes tests for the scoring.
```

The lead model splits the job, starts a worker thread for each part, and shows each worker as a card. You can open any worker, answer its questions from the card, or click **Stop all**. Choose who does what in **Settings › Who does what**, or start from a ready-made team (*Code*, *Game maker*, *Movie maker*, *Research*, *Review*).

<p align="center">
  <img src="docs/images/team.png" alt="A manager thread with three worker cards: loop on Claude Code, art on Codex, tests on DeepSeek Harness waiting for approval" />
</p>

## A closer look

<table>
  <tr>
    <td width="50%"><img src="docs/images/models.png" alt="Model picker" /><br /><b>Model picker.</b> Every agent's models, reasoning level, speed and mode in one place.</td>
    <td width="50%"><img src="docs/images/commands.png" alt="Slash commands" /><br /><b>Commands.</b> Type <code>/</code> for <code>/goal</code>, <code>/loop</code>, <code>/btw</code>, <code>/compact</code>, <code>/context</code> and more.</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/review.png" alt="Wide review, side by side" /><br /><b>Review.</b> Changed files in one scroll, side by side, with comments you can send to the thread.</td>
    <td width="50%"><img src="docs/images/settings.png" alt="Settings with agents and sign-in" /><br /><b>Settings.</b> Turn agents on or off, check sign-ins, and choose who does what.</td>
  </tr>
</table>

More to explore: **forks** (*Fork from here* on any message you sent), **pictures from steps**, **attachments and dictation**, a **Page** tab for artifacts and local pages, **Side chat**, and a **phone remote** for Claude Code and Codex threads.

## Keyboard shortcuts

| Keys | Does |
|---|---|
| ⌘N | New thread |
| ↩ / ⌘↩ | Send now / queue for the next turn |
| ⌘⌥↩ | Send in a fork |
| ⌘. | Stop the agent |
| / | Commands |
| ⌘U | Attach files |
| ⌘⇧Space | Dictate |
| ⌘B | Show or hide the sidebar |
| ⌘[ / ⌘] | Back / forward |
| ⌘, | Settings |

## Development

```bash
npm run dev          # the interface in a browser with sample data, no agents needed
npm run tauri dev    # the desktop app
npm run test:pane    # window pane tests (Node 22.18+)
npm run test:rust    # Rust tests
```

The screenshots in this README come from `npm run dev` with its built-in sample data.

Tests that run real agents are off by default, and some use your agent's allowance. See the [full guide](docs/guide.md#test) for how to run them.

| Folder | What's in it |
|---|---|
| `src/` | The React interface |
| `src-tauri/src/` | The Rust backend: one runner per agent (`runner.rs`, `codex.rs`, `dsh.rs`, `pi.rs`), review, pictures, the team command |
| `src-tauri/dictate/` | The on-device dictation helper (Swift) |
| `docs/guide.md` | The full guide: every feature in detail, end-to-end tests, and what's not built yet |

## Status

Ruddy is an early prototype (v0.1.0) for macOS. Some features are still missing, for example Commit and Create PR from Review, and a worktree per thread. See [Not built yet](docs/guide.md#not-built-yet) for the full list.

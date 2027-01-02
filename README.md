<p align="center">
  <b>English</b> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <img src="docs/images/banner.png" width="820" alt="Ruddy: all your agents, one pond for craft. An ADE made for makers: movies, games, design, music, 3D, stories, apps and websites. Just the CLIs, no MCP, no skills, 6 MB." />
</p>

<p align="center">
  <a href="https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg"><img src="docs/images/download.png" height="58" alt="Download for Mac" /></a>
  &nbsp;
  <a href="https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_x64-setup.exe"><img src="docs/images/download-windows.png" height="58" alt="Download for Windows" /></a>
  &nbsp;
  <a href="https://ruddy-ai.com"><img src="docs/images/website.png" height="58" alt="ruddy-ai.com" /></a>
</p>

<p align="center">
  Run all your agents in one pond. A tiny <b>ADE</b> where <b>Claude Code · Codex · Antigravity · Grok Build · DeepSeek Harness · Pi</b> team up on apps, movies, games, and more—for Mac and Windows.
</p>

## How it works

<img src="docs/images/how-it-works.png" alt="You ask Ruddy; Ruddy runs Claude Code, Codex, Antigravity, DeepSeek Harness or Pi; they work in your project folder" />

<img src="docs/images/film.gif" alt="Ask, swarm, approve, done: Claude leads, Codex draws the storyboard, Claude Code renders dev-movie.mp4" />

Pick **Ruddy** with **Opus 5.5** as the lead, then ask:

```text
Make a 60-second dev movie about how Ruddy works.
```

<img src="docs/images/team-five.png" alt="How the manager and its workers talk: Ruddy spawns Antigravity for the script, Codex for the frames and Claude Code for the voice, each reports back, Ruddy spawns the render, Claude Code asks to run a command, Ruddy allows it, the movie comes back to you" />

### Featherweight, fully customizable orchestration

<img src="docs/images/orchestration.png" alt="Featherweight, fully yours: 6 MB, plain text and ruddy-cli, no MCP, skills, hooks, plugins or Ruddy account. Shape your swarm: any lead, workers, 12 presets. Open system prompts for all projects, one project or a kind of work. Runs claude, codex, agy, grok, dsh and pi" />

<p align="center">6 MB of plain text and <code>ruddy-cli</code> shell commands—driving your 6 agent CLIs with your own rules, presets, and prompts.</p>

<details>
<summary><b>What's customizable under the hood</b></summary>

- **Zero orchestration setup:** 6 MB desktop app using plain text and `ruddy-cli` across Claude Code (`claude`), Codex (`codex`), Antigravity (`agy`), Grok Build (`grok`), DeepSeek Harness (`dsh`), and Pi (`pi`)—your own sign-ins, no MCP, skills, hooks, plugins, or Ruddy account needed to orchestrate.
- **Your crew & presets:** Pick any lead (agent and model, with pinned favorites or starred setups), tune worker models, reasoning, and capabilities, and start from 12 built-in presets, **Assemble**, or your own.
- **Open system prompts:** Edit manager and worker prompts for every project, one project, or a kind of work—in-app, in your editor, or drafted by an agent with diff review. Read the full assembled prompt in Settings; swarm commands stay locked and shown in full.

</details>

## <img src="docs/images/icons/download.png" height="32" align="top" alt="" /> Get started

1. **[Download the DMG](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg)** (Apple Silicon) and drag **ruddy** into Applications, or run the **[Windows installer](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_x64-setup.exe)** (x64; SmartScreen: More info › Run anyway). It updates itself.
2. **Sign in to an agent:** `claude auth login`, `codex login`, `agy login`, `grok login`, the DeepSeek Harness app, or a provider in `pi`.
3. **Add a project** with **+**, type a task, press **↩**.

## <img src="docs/images/icons/photo.png" height="32" align="top" alt="" /> Screenshots

<img src="docs/images/hero.png" alt="Ruddy: a game jam thread, Pond Quest, where Ruddy on Opus 5.5 leads twelve workers on Claude Code, Codex, Antigravity, Pi and DeepSeek Harness; one asks to run a command; light and dark" />

<details>
<summary><b>More:</b> projects, model picker, commands, review, dark mode, settings</summary>
<br />
<table>
  <tr>
    <td width="50%"><img src="docs/images/home.png" alt="Project home" /><br /><b>Projects first.</b> Ask on a project's home to start a thread.</td>
    <td width="50%"><img src="docs/images/models.png" alt="Model picker" /><br /><b>One picker.</b> Every agent's models, reasoning and mode.</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/commands.png" alt="Slash commands" /><br /><b>Commands.</b> <code>/goal</code>, <code>/loop</code>, <code>/btw</code>, <code>/compact</code> and more.</td>
    <td width="50%"><img src="docs/images/review.png" alt="Side-by-side review" /><br /><b>Review.</b> Every change, side by side.</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/dark.png" alt="Dark mode with step screenshots" /><br /><b>Light and dark.</b> Screenshots on the steps that took them.</td>
    <td width="50%"><img src="docs/images/settings.png" alt="Settings" /><br /><b>Settings.</b> Sign-ins, and who does what in a swarm.</td>
  </tr>
</table>

Also: a custom system prompt editor with agent-assisted drafts, swarm presets & Assemble, a browsers panel, a multi-agent plan usage popover, voice dictation (with BYOK cloud providers in Settings › Voice), Antigravity phone handoff, a media lightbox, passage quoting, forks, follow-ups while working, attachments, a page pane, and side chat.
</details>

## <img src="docs/images/icons/key.png" height="32" align="top" alt="" /> Shortcuts

`⌘N` new thread · `↩` send now · `⌘↩` queue · `⌘.` stop · `/` commands · `⌘B` sidebar · `⌘,` settings

## <img src="docs/images/icons/tools.png" height="32" align="top" alt="" /> Build from source

Needs [Rust](https://rustup.rs) and Node 22+.

```bash
npm install
npm run tauri dev     # run the app
npm run dev           # the interface only, with sample data
npm run tauri build   # make your own .dmg or .exe
```

Every feature in detail: [docs/guide.md](docs/guide.md). Releases: [docs/RELEASING.md](docs/RELEASING.md).

## <img src="docs/images/icons/scroll.png" height="32" align="top" alt="" /> License

[MIT](LICENSE)

<p align="center">
  <img src="docs/images/goodbye.png" width="260" alt="The duck and its five ducklings asleep on a lily pad" /><br />
  <sub>Early prototype for macOS and Windows. See what's <a href="docs/guide.md#not-built-yet">not built yet</a>. Screenshots use sample data.</sub>
</p>

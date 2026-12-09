<p align="center">
  <img src="app-icon.png" width="96" alt="Ruddy's pixel duck" />
</p>

<h1 align="center">Ruddy</h1>

<p align="center">
  All your coding agents in one Mac app, organized by project.<br />
  <b>Claude Code · Codex · DeepSeek Harness · Pi</b><br />
  Just their CLIs: no MCP servers, no skills, no plugins. A 4 MB download.
</p>

<p align="center">
  <a href="https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg"><b>Download for Mac</b></a>
  ·
  <a href="docs/guide.md">Full guide</a>
</p>

<p align="center">
  <img src="docs/images/hero.png" alt="Ruddy: a dev-movie thread led by Claude, with Codex and Claude Code workers, in light and dark" />
</p>

## How it works

<img src="docs/images/how-it-works.png" alt="You ask Ruddy; Ruddy runs Claude Code, Codex, DeepSeek Harness or Pi; they work in your project folder" />

Ruddy runs the agent CLIs you already have (`claude`, `codex`, `pi`, DeepSeek Harness), with their own sign-in. **Nothing else to set up: no MCP servers, no skills, no plugins, no API keys.** Even a manager thread hands work to other agents with a plain command, `ruddy-cli team`. The app itself is a light native Tauri app, a 4 MB download.

## Get started

1. **[Download the DMG](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg)** (Apple Silicon) and drag **ruddy** into Applications.
2. **Sign in to an agent:** `claude auth login`, `codex login`, the DeepSeek Harness app, or a provider in `pi`.
3. **Add a project** with **+**, type a task, press **↩**.

From v0.1.1 on, Ruddy updates itself: **Update** appears above the sidebar's foot when a new version is ready.

<details>
<summary>macOS won't open Ruddy?</summary>

Ruddy isn't notarized yet. Open **System Settings › Privacy & Security** and click **Open Anyway**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/ruddy.app
```

</details>

## Example: make a dev movie

Pick **Ruddy** in the model picker with **Opus 5.5** as the lead, then ask:

```text
Make a 60-second dev movie about how Ruddy works.
```

<img src="docs/images/dev-movie-team.png" alt="Claude (Ruddy, Opus 5.5) orchestrates: Codex draws frames, Claude Code records the voice and renders dev-movie.mp4" />

Claude writes the script and hands out the parts. Codex draws the storyboard, and Claude Code records the voice-over and renders the MP4. You approve their commands right from the cards.

<img src="docs/images/storyboard.png" alt="The six storyboard frames Codex drew: title, projects, agents, team, review, download" />

## Features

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
    <td width="50%"><img src="docs/images/settings.png" alt="Settings" /><br /><b>Settings.</b> Sign-ins, and who does what on a team.</td>
  </tr>
</table>

Also: forks, follow-ups while the agent works, attachments, dictation, a page pane, side chat and a phone remote.

## Shortcuts

`⌘N` new thread · `↩` send now · `⌘↩` queue · `⌘.` stop · `/` commands · `⌘B` sidebar · `⌘,` settings

## Build from source

Needs [Rust](https://rustup.rs) and Node 22+.

```bash
npm install
npm run tauri dev     # run the app
npm run dev           # the interface only, with sample data
npm run tauri build   # make your own .dmg
```

Tests and every feature in detail: [docs/guide.md](docs/guide.md). Making a release: [docs/RELEASING.md](docs/RELEASING.md).

## License

[MIT](LICENSE)

<sub>Early prototype (v0.1.0), macOS only. See what's <a href="docs/guide.md#not-built-yet">not built yet</a>. Screenshots use sample data.</sub>

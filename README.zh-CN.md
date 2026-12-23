<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b>
</p>

<p align="center">
  <img src="docs/images/zh-CN/banner.png" width="820" alt="Ruddy：所有 Agent，同游一方创作小池。为创作者打造的 ADE：电影、游戏、设计、音乐、3D、故事、应用和网站。只要 CLI，不用 MCP，不用 Skills，6 MB。" />
</p>

<p align="center">
  <a href="https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg"><img src="docs/images/zh-CN/download.png" height="58" alt="下载 Mac 版" /></a>
  &nbsp;
  <a href="https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_x64-setup.exe"><img src="docs/images/zh-CN/download-windows.png" height="58" alt="下载 Windows 版" /></a>
  &nbsp;
  <a href="https://ruddy-ai.com"><img src="docs/images/website.png" height="58" alt="ruddy-ai.com" /></a>
</p>

<p align="center">
  为创作而生的 ADE（Agent 开发环境）：<b>Claude Code · Codex · Antigravity · DeepSeek Harness · Pi</b>，装进一个 Mac 和 Windows 都能用的应用。
</p>

## 工作原理

<img src="docs/images/zh-CN/how-it-works.png" alt="你向 Ruddy 提问；Ruddy 调用 Claude Code、Codex、Antigravity、DeepSeek Harness 或 Pi；它们在你的项目文件夹里干活" />

<img src="docs/images/zh-CN/film.gif" alt="提问、Swarm 协作、批准、完成：Claude 主导，Codex 画分镜，Claude Code 渲染 dev-movie.mp4" />

在模型选择器里选 **Ruddy**，主导模型选 **Opus 5.5**，然后输入：

```text
做一部 60 秒的开发短片，讲讲 Ruddy 是怎么工作的。
```

<img src="docs/images/zh-CN/team-five.png" alt="主导和帮手如何来回：Ruddy 给 Antigravity 派写脚本、给 Codex 派画分镜、给 Claude Code 派配音，各自汇报；再派渲染，Claude Code 请示运行命令，Ruddy 批准，短片交回给你" />

<img src="docs/images/zh-CN/agents.png" alt="不用 MCP，不用 Skills，只要你的 CLI：claude、codex、agy、dsh、pi" />

Ruddy 直接运行你已经装好的 Agent CLI，沿用它们各自的登录。不用配置 MCP 服务器、Skills、插件或 API 密钥。

## <img src="docs/images/icons/download.png" height="32" align="top" alt="" /> 快速开始

1. **[下载 DMG](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg)**（Apple 芯片），把 **ruddy** 拖进“应用程序”；或运行 **[Windows 安装程序](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_x64-setup.exe)**（x64；SmartScreen 提示时点“更多信息 › 仍要运行”）。之后它会自动更新。
2. **登录一个 Agent：** `claude auth login`、`codex login`、`agy login`、DeepSeek Harness 应用，或在 `pi` 里选一个模型提供商。
3. 点 **+** **添加项目**，输入任务，按 **↩**。

## <img src="docs/images/icons/photo.png" height="32" align="top" alt="" /> 截图

<img src="docs/images/hero.png" alt="Ruddy：游戏开发对话 Pond Quest，Ruddy（Opus 5.5）带着 12 个帮手，分布在 Claude Code、Codex、Antigravity、Pi 和 DeepSeek Harness 上；其中一个请示运行命令；浅色与深色" />

<details>
<summary><b>更多：</b>项目、模型选择器、命令、审阅、深色模式、设置</summary>
<br />
<table>
  <tr>
    <td width="50%"><img src="docs/images/home.png" alt="项目主页" /><br /><b>项目优先。</b>在项目主页提问，就开启一段对话。</td>
    <td width="50%"><img src="docs/images/models.png" alt="模型选择器" /><br /><b>一个选择器。</b>所有 Agent 的模型、推理强度和模式。</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/commands.png" alt="斜杠命令" /><br /><b>命令。</b><code>/goal</code>、<code>/loop</code>、<code>/btw</code>、<code>/compact</code> 等。</td>
    <td width="50%"><img src="docs/images/review.png" alt="左右对照审阅" /><br /><b>审阅。</b>每处改动，左右对照。</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/dark.png" alt="深色模式与步骤截图" /><br /><b>浅色与深色。</b>截图就显示在拍下它的那一步。</td>
    <td width="50%"><img src="docs/images/settings.png" alt="设置" /><br /><b>设置。</b>各 Agent 的登录，以及 Swarm 里谁做什么。</td>
  </tr>
</table>

还有：分叉对话、Agent 工作时追加消息、附件、语音输入、页面面板、侧边聊天和手机遥控。
</details>

## <img src="docs/images/icons/key.png" height="32" align="top" alt="" /> 快捷键

`⌘N` 新对话 · `↩` 立即发送 · `⌘↩` 排队发送 · `⌘.` 停止 · `/` 命令 · `⌘B` 侧边栏 · `⌘,` 设置

## <img src="docs/images/icons/tools.png" height="32" align="top" alt="" /> 从源码构建

需要 [Rust](https://rustup.rs) 和 Node 22+。

```bash
npm install
npm run tauri dev     # 运行应用
npm run dev           # 只运行界面，使用示例数据
npm run tauri build   # 打包你自己的 .dmg 或 .exe
```

全部功能详解：[docs/guide.md](docs/guide.md)（英文）。发布流程：[docs/RELEASING.md](docs/RELEASING.md)（英文）。

## <img src="docs/images/icons/scroll.png" height="32" align="top" alt="" /> 许可证

[MIT](LICENSE)

<p align="center">
  <img src="docs/images/goodbye.png" width="260" alt="大鸭子和五只小鸭在荷叶上睡着了" /><br />
  <sub>早期原型，支持 macOS 和 Windows。<a href="docs/guide.md#not-built-yet">尚未完成的功能</a>（英文）。截图使用示例数据。</sub>
</p>

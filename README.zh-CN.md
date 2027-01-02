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
  <a href="https://ruddy-ai.com/zh/"><img src="docs/images/website.png" height="58" alt="ruddy-ai.com" /></a>
</p>

<p align="center">
  在一个小池塘里，调动你所有的 Agent。小巧的 <b>ADE</b>，让 <b>Claude Code · Codex · Antigravity · Grok Build · DeepSeek Harness · Pi</b> 组队帮你做应用、电影、游戏、PPT——支持 Mac 和 Windows。
</p>

## 工作原理

<img src="docs/images/zh-CN/how-it-works.png" alt="你向 Ruddy 提问；Ruddy 调用 Claude Code、Codex、Antigravity、DeepSeek Harness 或 Pi；它们在你的项目文件夹里干活" />

<img src="docs/images/zh-CN/film.gif" alt="提问、Swarm 协作、批准、完成：Claude 主导，Codex 画分镜，Claude Code 渲染 dev-movie.mp4" />

在模型选择器里选 **Ruddy**，主导模型选 **Opus 5.5**，然后输入：

```text
做一部 60 秒的开发短片，讲讲 Ruddy 是怎么工作的。
```

<img src="docs/images/zh-CN/team-five.png" alt="主导和帮手如何来回：Ruddy 给 Antigravity 派写脚本、给 Codex 派画分镜、给 Claude Code 派配音，各自汇报；再派渲染，Claude Code 请示运行命令，Ruddy 批准，短片交回给你" />

### 轻量，且完全可定制的编排

<img src="docs/images/zh-CN/orchestration.png" alt="轻量，全由你定：6 MB，纯文本加 ruddy-cli，不用 MCP、Skills、Hooks、插件或 Ruddy 账号。定制 Swarm：任选主导、帮手、12 套预设。系统提示词开放，可按全部项目、单个项目或某类工作修改。驱动 claude、codex、agy、grok、dsh 和 pi" />

<p align="center">6 MB 桌面应用，仅凭纯文本和 <code>ruddy-cli</code> 命令行驱动你的 6 款 Agent CLI——阵容、预设与提示词全归你定。</p>

<details>
<summary><b>展开查看全部可定制项</b></summary>

- **编排零配置：** 6 MB 桌面应用，以纯文本加 `ruddy-cli` 驱动 Claude Code（`claude`）、Codex（`codex`）、Antigravity（`agy`）、Grok Build（`grok`）、DeepSeek Harness（`dsh`）与 Pi（`pi`）；沿用各自登录，编排本身无需 MCP、Skills、Hooks、插件或 Ruddy 账号。
- **阵容与预设：** 任选主导（任意 Agent 与模型，可置顶常用或收藏搭配），细调帮手模型、推理强度与能力标签；支持 12 套内置预设、**Assemble** 自动推荐或从零自建。
- **提示词全敞开：** 按全部项目、单个项目或工作类型修改主导与帮手系统提示词，支持应用内编辑、外部编辑器或 Agent 起草加 diff 审阅；在「设置」里可读完整拼装提示词，底层调度命令保持锁定但全文可见。

</details>

## <img src="docs/images/icons/download.png" height="32" align="top" alt="" /> 快速开始

1. **[下载 DMG](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_aarch64.dmg)**（Apple 芯片），把 **ruddy** 拖进“应用程序”；或运行 **[Windows 安装程序](https://github.com/Rika321/ruddy-app/releases/latest/download/ruddy_x64-setup.exe)**（x64；SmartScreen 提示时点“更多信息 › 仍要运行”）。之后它会自动更新。
2. **登录一个 Agent：** `claude auth login`、`codex login`、`agy login`、`grok login`、DeepSeek Harness 应用，或在 `pi` 里选一个模型提供商。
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

还有：支持 Agent 辅助起草的自定义系统提示词编辑器、Swarm 预设与自动组队（Assemble）、浏览器面板、多 Agent 套餐用量浮窗、语音听写（支持在「设置 › 语音」中自带云端 API 密钥）、Antigravity 手机接力、媒体灯箱、段落引用、分叉对话、工作时追加消息、附件、页面面板和侧边聊天。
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

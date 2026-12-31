# Ruddy Multi-Agent Usage & Token Plan Quota — Feature Plan

> 目标：让用户在 Ruddy 里**一眼、瞬间**查到所有已接入 Agent（Claude Code / Codex / Antigravity / DeepSeek Harness / Pi）的 **Token Plan 套餐额度（5h / Weekly / 余额 / 重置倒计时 / 消耗节奏）** 与 **本地 Token 消耗概览**，避免在单 Agent 对话或多人 Swarm 并行中途突然撞上限流墙。

---

## 1. 现状诊断（Ruddy Today）

Ruddy 后端其实已经打通了主流 Agent 的单点查询协议，但前端入口**割裂、慢、且无法横向对比**：

| Agent | 后端现有能力（代码位置） | 目前前端可见入口 | 痛点 |
|---|---|---|---|
| **Claude Code** | `report.rs` → `runner::ask` 发 `get_usage`（5h / 7d / 分模型限额 / Extra usage） | 仅线程内 `/usage` 卡片 | 无活跃线程时要冷启动 `claude -p`（1.5–3s）；Settings 里看不到；无法与其他 Agent 对比 |
| **Codex** | `codex.rs:4168` → `account/read` + `account/rateLimits/read`（5h / 7d / Credits） | 仅线程内 `/usage` 卡片 | 每次单独起一次 `codex app-server`；Settings 里看不到 |
| **Antigravity** | `agy.rs:560` → `agy usage`（按模型家族 `Gemini` / `Claude & GPT` 返回 5h & Weekly 剩余%） | `/usage` 卡片 + `Settings › Agents › 展开 Antigravity` (`<AgyUsage />`) | **语义不一致**：Settings 显示「剩余%」，`/usage` 卡片显示「已用%」；且藏在折叠行里 |
| **DeepSeek Harness** | `dsh.rs` 仅记录单线程 `Thread::tokens`，无套餐限额接口 | 仅 `/status` 显示上下文 | 缺少按天 / 按周的本地 Token 统计汇总 |
| **Pi** | `pi.rs` 多 Provider（OpenRouter / OpenAI Codex / Anthropic / Ollama），无统一套餐限额 | `/usage` 仅显示当前线程 Token | 缺少多 Provider 余额/本地消耗汇总 |

**核心问题**：Ruddy 的核心场景是 **Multi-Agent + Swarm 调度**。用户在选择 Manager 或组装 Swarm 前，最需要回答的是：**「现在谁还有额度？Claude 5 小时窗是不是快满了？要不要切 Codex 或 Antigravity？」**——现有单线程 `/usage` 一次只能查一个、还要等几秒，完全不够快。

---

## 2. 行业标杆调研（各大平台怎么支持）

| 平台 / 工具 | 入口与交互形态 | 数据获取机制 | 值得 Ruddy 借鉴的亮点 |
|---|---|---|---|
| **CodexBar**（macOS 菜单栏标杆） | 菜单栏常驻微缩双条 / 告警红点 + 点击展开多 Agent 浮卡 | 本地免密复用：Claude OAuth (`/api/oauth/usage`) / Keychain、Codex `wham/usage` / CLI、Antigravity `agy usage`、本地 JSONL 日志 | **① Used / Left 一键切换**；**② Pace 节奏刻度线**（对比已过时间 vs 已用额度）；**③ 多 Agent 聚合总览**；**④ 可选菜单栏常驻** |
| **Codex Desktop App** | 侧边栏左下角账号旁环形/微缩额度条 + 浮卡 + `Settings › Usage` | `codex app-server` 的 `account/rateLimits/read` | **不离开当前对话即可 1-click 速查**；与 Ruddy 左下角 `.side-foot` 高度契合 |
| **Claude Code / claude.ai** | CLI `/usage` + statusline + `claude.ai` `Settings › Usage` | `GET https://api.anthropic.com/api/oauth/usage`（极快 ~200ms，但有频控）或 CLI `get_usage` | 清晰区分 **5-hour session**、**Weekly**、**分模型限额（Opus/Sonnet）** 与 **Extra usage 月度消费** |
| **Cursor / Windsurf** | **决策点内嵌**：模型选择器 / 输入框旁状态提示 + 接近阈值柔和预警 | 账号订阅池（Fast/Slow 或 Flow 步数） | **在选模型/发任务前就提醒**，而不是等撞墙报错；与 Ruddy 的 `ContextRing`（<75% 安静，≥75% 琥珀，≥90% 红）理念完全一致 |
| **Raycast / 命令面板 HUD 模式** | 全局快捷键呼出居中面板，支持筛选、快速复制与跳转 | 聚合多数据源 | 键盘党友好，跨 Agent 横向比较视野最宽（需避开 Ruddy 已占用的 `⌘U` / `⌘⇧U`，建议使用 `⌘⌥U`） |
| **`ccusage` / OpenCode / Zed** | 终端 / 面板汇总本地会话消耗（日 / 周 / 项目 / API 等价费用） | 解析本地会话日志 / 本地 Store | 为 **API Key / BYOK（Pi / DeepSeek Harness）** 等无套餐限额的 Agent 提供真实账单价值（需补齐按天账本与价格表） |

---

## 3. 设计原则

1. **瞬间可见（0ms 感知延迟）**：采用 **SWR（Stale-While-Revalidate）缓存 + 流式并发刷新**。打开面板立即展示上次缓存（标注 `Updated 2m ago`），同时后台多线程并行向各 Agent 拉取，谁先返回谁先刷新，绝不让慢的 Agent 卡住快的。
2. **口径统一，可自由切换**：所有 Agent 统一为一套数据模型（支持 **已用% `Used`** 与 **剩余% `Left`** 一键切换，彻底修复目前 Antigravity 在 Settings 与 `/usage` 相反的问题），统一颜色阈值（`<75%` 绿 / `75–89%` 琥珀 / `≥90%` 红）。
3. **Pace 节奏感（不只是进度条）**：对 Weekly / 5h 窗口在进度条上叠加一根**时间进度刻度线（Pace tick）**，一眼看出当前消耗是「轻松有余（under pace）」还是「偏快要省着用（ahead of pace）」。
4. **诚实区分「套餐限额」与「本地用量」**：订阅型 Agent（Claude / Codex / Antigravity）重点展示官方滚动窗口限额与重置倒计时；API Key / DeepSeek Harness / Pi 诚实标注无套餐限额，并直接用 Ruddy 本地 `Store` 中的 `Thread::tokens` 给出今日 / 7 日 Token 汇总。
5. **不碰用户密码、不烧 Token**：延续 Ruddy `agents.rs` 的零托管原则，纯只读复用各 CLI 已有登录态；查询本身绝不触发任何 LLM 推理或消耗 Token；严格做冷却防抖（防 Anthropic OAuth `429`）。

---

## 4. 四种交互方案对比（已在 Mockup 中全部可交互实现）

交互原型文件：[mockups/agent-usage/index.html](file:///Users/hequ/Desktop/project/ruddy-app/mockups/agent-usage/index.html)（支持切换 A / B / C / D、浅/深色、Used/Left 口径、以及「健康 / 临近上限 / 混合认证 / 流式刷新与异常」四种状态）。

| 方案 | 交互形态 | 触发路径 | 优点 | 缺点 / 代价 |
|---|---|---|---|---|
| **A · 侧边栏底部浮卡**<br>*(推荐主方案)* | 延续 `BrowsersLine` / `.side-agents` 视觉语言：左下角紧凑 Usage 入口（平时安静，超阈值变琥珀/红），点击向上弹出聚合浮卡 | 左下角点击 / `⌘⌥U` | ① **零页面跳转**，不打断当前对话；② 与 Ruddy 现有左下角 `BrowsersLine` 和 Agent 头像条完全一致；③ 一屏扫完所有 Agent | 浮卡宽度有限（~420px），不适合放长周期历史图表或复杂配置 |
| **B · 全局快捷面板 HUD** | 类似 Raycast 的居中模态浮层，双 Tab：**Plan Quotas（多列对比 + 智能切换建议）** + **Local Spend（`ccusage` 风格本地账单）** | 顶栏胶囊 / `⌘⌥U` / `/usage all` | ① 横向对比视野最宽、信息密度最高；② 天然承载「本地 Token 统计」与「换 Agent 建议」；③ 键盘党最爽 | 遮挡主对话区域，偏重弹窗感；不如常驻微标有「余光感知」 |
| **C · 决策点内嵌**<br>*(推荐黄金搭档)* | ① **ModelPicker** 左侧 Agent 轨带微缩进度环 + **Swarm 面板**每个 Worker 行模型胶囊旁直接显示实时额度胶囊；② **Composer** 紧邻 `ContextRing` 放一个安静的 Plan 指示器 | 选模型 / 配 Swarm / 发消息时自然看到 | ① **在决策瞬间防呆**——组 Swarm 时不会把重活派给只剩 9% 的 Agent；② 遵循 `ContextRing`「没事安静、快满显形」哲学 | 入口分散在 Picker/Composer 中，需要一个统一的「查看全部」落脚点 |
| **D · Settings › Usage 仪表盘 + 菜单栏伴侣** | `SettingsNav` 新增独立 `Usage` 页（替代隐藏的 `<AgyUsage />`），含自然语言 Pace 预测、刷新策略/告警阈值配置，+ 可选 macOS 菜单栏 CodexBar 风格小图标 | `Settings › Usage` / macOS 菜单栏 | ① 最适合展示完整细节、节奏预测与刷新设置；② 菜单栏模式让用户切到 IDE/浏览器时也能余光盯额度 | 进 Settings 查看需要离开当前线程，不够「顺手一瞥」；菜单栏需要额外 Tauri tray 适配 |

### 推荐组合路线与快捷键说明
> **最佳体验 = 方案 A（主入口：左下角 1-click 聚合浮卡 + `⌘⌥U`） + 方案 C 的轻量精华（Team/Swarm 选人行微缩额度胶囊） + 方案 D 的 Settings 统一收口（替代仅限 Antigravity 的 `<AgyUsage />`）。**
>
> **快捷键冲突注意**：Ruddy 现有快捷键中 `⌘U` 已用于「Files and images」（`Composer.tsx:1149`），`⌘⇧U` 已用于「Mark as Unread」。正式落地时建议使用 **`⌘⌥U`**（目前空闲）；原型中也专门标出了该冲突供对比。
>
> 你可以先在交互 Mockup 里把 A / B / C / D 四个方案全部点一遍，决定要单选某一个，还是采用「A + C」或「B + C」的组合。

---

## 5. 后端与数据架构规划（Rust `src-tauri` + Frontend `src`）

### 5.1 统一数据结构（新增 `src-tauri/src/usage.rs` & `src/lib/usage.ts`）

```ts
export interface QuotaWindow {
  id: string;                 // "five_hour" | "weekly" | "weekly_opus" | "gemini_5h" ...
  label: string;              // "5-hour window" | "This week" | "Gemini · 5h"
  group?: string;             // Antigravity family: "Gemini" | "Claude & GPT"
  usedPercent: number;        // 统一归一化到 0..100（前端按 Used/Left 切换展示）
  resetsAt: number | null;    // epoch ms
  windowMins: number | null;  // 300 (5h) | 10080 (7d)，用于前端计算 Pace 刻度线位置！
}

export interface ExtraCredits {
  label: string;              // "Extra usage" | "Credits" | "OpenRouter credits"
  used?: number;
  limit?: number;
  balance?: number;
  unlimited?: boolean;
  currency?: string;          // "USD" | "credits"
}

export interface LocalSpend {
  todayTokens: number;
  weekTokens: number;
  todayThreads: number;
  estimatedUsdWeek?: number;
}

export interface AgentUsageSnapshot {
  agentId: string;            // "claude" | "codex" | "agy" | "dsh" | "pi"
  status: "ok" | "loading" | "no_plan" | "signed_out" | "not_installed" | "error";
  planLabel: string | null;   // "Claude Max" | "ChatGPT Pro" | "Google AI Ultra" | "API key"
  source: "oauth" | "rpc" | "cli" | "local" | "cache";
  windows: QuotaWindow[];
  credits?: ExtraCredits | null;
  local?: LocalSpend;
  fetchedAt: number | null;   // epoch ms（用于 "Updated 2m ago"）
  error?: string | null;
}
```

### 5.2 各 Agent 极速采集策略（兼顾速度与稳定性）

| Agent | 快速路径（Fast Path） | 兜底路径（Fallback） | 缓存 TTL / 冷却 |
|---|---|---|---|
| **Claude Code** | 优先复用已有活跃会话的 `runner::ask(get_usage)`；若无活跃会话，可选直连 `GET https://api.anthropic.com/api/oauth/usage`（复用本机 Keychain `"Claude Code-credentials"` / `~/.claude/.credentials.json` OAuth token + 规范 `User-Agent`，耗时 ~200ms，不冷启动 CLI） | 任意鉴权/429 异常自动回退到现有 `runner::ask(..., get_usage)` | 最低 90s 冷却（防止 Anthropic OAuth 429） |
| **Codex** | 若已有常驻 `codex app-server` 复用连接发 `account/rateLimits/read`；否则短连接 `codex::account()`（后续可按需加 `~/.codex/auth.json` 直连 `wham/usage`） | `codex::account(&cwd)`（已在 `codex.rs:4168` 实现） | 60s 冷却 |
| **Antigravity** | 现有 `agy::agy_usage()` 执行 `agy usage`（0.5–1.5s），补充统一 `100 - left` 归一化与 `windowMins` | 失败保留上次缓存并标注 stale | 60s 冷却 |
| **DeepSeek Harness** | 本地聚合 `dsh` 线程的 `Thread::tokens`（注意：现有 `Thread::tokens` 仅存单线程累计值；若需 Today / 7d / 30d 与美元估算，需补充按天增量账本 `~/.ruddy/usage-ledger.jsonl` 与模型价格表） | — | 实时（内存聚合） |
| **Pi** | 本地聚合 `pi` 线程 `Thread::tokens`（同上，按天趋势需增量账本）+ 列出已连 Provider；二期可选支持 OpenRouter `/api/v1/credits` 查询 | — | 实时 / 120s |

### 5.3 并发流式推送（复用 `agents::status` 范式）

- 新增 Tauri 命令：
  - `usage_cached()` → **0ms 同步返回**内存/磁盘缓存的 `Record<string, AgentUsageSnapshot>` + 本地 `LocalSpend` 统计。
  - `usage_refresh(agent_ids?: string[], force?: boolean)` → 使用类似 `agents.rs` 中 `as_they_come` 的多线程并行拉取，每收到一个 Agent 的结果立刻通过 Tauri event `usage-updated` 推送给前端，避免木桶效应。
- **自动刷新时机**：
  1. 启动后延迟 2s 静默拉取一次（不阻塞首屏）。
  2. 某个 Agent 的 Thread 回合结束时，若该 Agent 距上次刷新超过冷却时间（≥90s），静默刷新该 Agent。
  3. 窗口重新获得焦点且缓存超过 5 分钟时按需刷新。
  4. 用户点击浮卡/面板内的 **Refresh**（支持全量或单 Agent 重试）。

### 5.4 Pace（节奏刻度线）计算公式

对任一具备 `resetsAt` 与 `windowMins`（如 300 分钟或 10080 分钟）的窗口：

$$\text{elapsedRatio} = \text{clamp}\left(1 - \frac{\text{resetsAt} - \text{now}}{\text{windowMins} \times 60000},\ 0,\ 1\right)$$

- 在进度条的 `elapsedRatio * 100%` 位置画一根细垂直刻度线。
- `usedRatio - elapsedRatio`:
  - `≤ +0.08` → **On pace / Under pace**（绿色/中性）
  - `+0.08 ~ +0.25` → **Ahead of pace**（琥珀色提示）
  - `> +0.25` 或 `usedPercent ≥ 90%` → **Running hot / Near limit**（红色提示）

---

## 6. 建议分期实施计划

- **Phase 1（核心闭环，2–3 天）**：
  - 后端新增 `src-tauri/src/usage.rs`：统一结构 + SWR 磁盘/内存缓存 + 多线程并发流式刷新（复用 Claude `get_usage`、Codex `account/rateLimits/read`、Antigravity `agy usage` + 本地 `Store` Token 聚合）。
  - 前端落地你最终选定的交互方案（如 **A 侧边栏浮卡** 或 **B 快捷 HUD**），统一 Used/Left 切换与 Pace 刻度线；Settings 里升级 `<AgyUsage />` 为全 Agent 通用展示。
- **Phase 2（速度与决策点增强，1–2 天）**：
  - Claude Code 增加可选 OAuth Fast Path（~200ms），无活跃线程不再冷启动 CLI。
  - 在 `ModelPicker` / `TeamPanel`（Swarm 选人界面）嵌入轻量额度微标（方案 C 精华），在组队前直接看到各 Agent 余量。
  - 保留并升级 `/usage`（输入 `/usage` 查当前 Agent，`/usage all` 打开聚合视图）。
- **Phase 3（可选进阶）**：
  - macOS 菜单栏 CodexBar 风格伴侣图标（Tauri `tray-icon`）+ 临近限额系统通知。
  - Pi 常见 Provider（OpenRouter 等）余额直查与本地费用估算。

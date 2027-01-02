# Ruddy 隐藏浏览器面板改版方案

> 目标：在侧边栏 **Browsers** 里一键把 agent 打开的页面放到你自己的浏览器，也能复制地址；单个和全部都支持。顺手把这块面板做得更稳、更现代，仍是 Soft A1 的样子。
>
> 交互原型：[mockups/browsers-panel/index.html](../mockups/browsers-panel/index.html)。可切 A / B / C / 现在的样子、五种场景、侧边栏 / Settings、深浅色、窄侧栏。
>
> 只是设计，`src/` 和 `src-tauri/` 没有改动。

**结论：选 A（行内三键），并在侧边栏那一行上加一个直开键。** 需要你定的有三件事，见[第 9 节](#9-要你定的三件事)。

---

## 1. 现在的问题

| # | 问题 | 依据 |
|---|---|---|
| 1 | 看得到地址，打不开 | `BrowserRow` 只有 Close 一个动作 |
| 2 | 复制不了，悬停提示里的也不是完整地址 | 前端只拿到 `address`：去掉了 `http(s)://`，还截到 200 字（`open.rs:333`） |
| 3 | 悬停时布局会跳 | `.hb-mem` 至少 52px，悬停时 `display: none`，换成 28px 的关闭键，还少一道 11px 的间距；名字列变宽 35px |
| 4 | 行会在鼠标下换位 | 后端按「状态 + 最后使用时间」排序（`open.rs:343`）。agent 走一步，这一行就移走，可能点到别人的 Close |
| 5 | 等你确认的行看不到地址 | `Waiting for you` 把地址整个替换掉了，而这正是最想打开看的页面 |
| 6 | 颜色用错 | 「等你」用的是 `--bad` 红。`tokens.css` 规定等你用赤陶色 `--need-*`，红色只给出错和不可撤销的操作 |
| 7 | 同一浏览器的其他标签页不显示 | `keeper.cjs` 的 `openPages()` 知道，没有写进状态文件 |
| 8 | 键盘进不去 | 浮层打开后焦点留在那一行。同级的 `UsagePopover` 会移入并还原 |

### 对任务说明的两处更正

- **`file://` 很少见。** 固定的 Playwright MCP 0.0.86 在 `browser_navigate` 里直接拒绝 `file:`（`Access to "file:" protocol is blocked`），Ruddy 也没有传 `--allow-unrestricted-file-access`。只可能经 `browser_run_code_unsafe` 之类的路径出现。设计照样覆盖，但不为它增加界面。
- **`held: "text"` 目前到不了。** Settings 提供的时间最短 1 小时，而 `due()` 满 1 小时就返回 `Hour`，`keeper.cjs:255` 遇到 `hour` 不再检查表单。所以「typed text」这个状态现在不会显示，填了一半的表单也不会让浏览器多留。原型里画了它，但它属于另一个问题，本方案不改。

### 一个会影响体验的现状

**回合结束约 10 秒后，浏览器就自动关了**（`OVER = 10_000`，`Why::Over`；设为 Never 时除外）。也就是说，agent 刚说完「做好了」，你想打开看时，这一行可能已经消失。本方案做了两点缓解：

- 已关闭的行在退场时仍可 Open / Copy。
- 鼠标停在列表里时，它不会消失。

要彻底解决，需要「最近关闭」，见第 9 节。

---

## 2. 别家怎么做

| 产品 | 做法 | 借什么 | 核实 |
|---|---|---|---|
| [VS Code Ports](https://code.visualstudio.com/docs/debugtest/port-forwarding) | 悬停地址，出现复制、在浏览器打开、编辑器内预览 | 行内动作，顺序是地址 → 动作 | 官方文档 |
| [OrbStack 菜单栏](https://docs.orbstack.dev/menu-bar) | 每个容器可在浏览器打开，可复制 ID、镜像、域名 | 「打开」和「复制地址」是一对 | 官方文档 |
| [Docker Desktop](https://docs.docker.com/desktop/use-desktop/container/) | 在浏览器打开容器端口；多选框批量删除（[4.9](https://www.docker.com/blog/new-extensions-and-container-interface-enhancements-in-docker-desktop-4-9/)） | B 的勾选 | 官方文档。能否批量打开端口未确认 |
| [Linear](https://linear.app/docs/select-issues) | 悬停出勾选框，选中后底部出操作条 | B 的操作条 | 官方文档 |
| [Raycast](https://manual.raycast.com/action-panel) | 第一个动作是主动作（↩），第二个是 ⌘↩；打开链接后收起窗口 | 只有一个主动作，其余退后 | 官方文档 |
| [Apple HIG · Popovers](https://developer.apple.com/design/human-interface-guidelines/popovers) | 点外面就关；尺寸变化要平滑；不要用浮层弹警告 | 点外面关闭。批量确认放在标题行里，不另弹窗 | 官方文档 |
| [Chromium](https://chromium.googlesource.com/chromium/src/+/ae160bfabf93b51da1877351da1abd0677b41db8/chrome/browser/ui/bookmarks/bookmark_utils_desktop.cc) / [Firefox](https://support.mozilla.org/questions/1210958) | 一次打开很多页前先问，默认门槛都是 15 | 批量打开要有门槛 | 源码（非最新版本）/ 支持论坛 |
| Arc | ⌘⇧C 复制当前地址 | 复制后原地反馈 | 只找到[用户帖](https://support.mozilla.org/en-US/questions/1449674) |
| [Cursor](https://cursor.com/docs/agent/tools/browser) | agent 的浏览器是编辑器里的面板 | 仅作对照 | 没找到「在外部浏览器打开 / 复制地址」的说明 |

共同点：**打开是主动作，复制紧挨着它，危险动作放最后；批量动作放在列表外面。**

---

## 3. 三个候选

| | A · 行内三键 ★ | B · 勾选 + 操作条 | C · 按页面分组 |
|---|---|---|---|
| 结构 | 一行一个浏览器，右侧固定三格：Open、Copy、Close | 每行前有勾选框，底部操作条作用于选中项；没选就是全部 | 一组一个地址，下面列出在这页上的浏览器 |
| 打开全部 | 1 下 | 1 下 | 1 下 |
| 打开一个 | 1 下 | 1 下 | 1 下 |
| 复制一个 | 1 下 | 2 下 | 1 下 |
| 关闭一个 | 1 下 | 2 下 | 1 下 |
| 挑 3 个打开 | 3 下 | 4 下 | 3 下 |
| 重复地址 | 批量时去重，列表照常显示 | 同 A | 天然合并 |
| 多标签页 | `+2` 展开 | `+2` 展开 | 每个标签页自成一组 |
| 优点 | 和现在的列表最像，学习成本为零；Settings 直接复用 | 关多个最方便 | 最接近「我要看哪些页面」 |
| 代价 | 任意子集要逐个点 | 多一列勾选框；通常只有 2–5 行，多选很少用到 | agent 一换页就跳组；状态和关闭退到第二层；改动最大 |

### 推荐 A

1. 你要的是「一键」。A 的单个和全部都是一下，不用先选。
2. 多选的价值随行数增长。每个浏览器占 200–400 MB，列表通常很短；要批量关闭，已经有 `Close N unused`。
3. C 的分组键是会变的地址，和「行不在鼠标下移动」冲突。
4. 组件结构不变，侧边栏和 Settings 继续共用 `Rows`。

从另外两个方案里拿来两点：C 的去重用于批量动作；B 的「没选就是全部」不需要，A 本来如此。

### 侧边栏直开键

`[ 4 browsers ●●●● 979 MB │ ↗ ]`

同一个框里放两个并排的按钮：宽的打开列表，窄的直接打开全部页面。这是字面意义上的一键。

- 两个按钮是兄弟节点，不互相嵌套。
- 超过门槛时不直接打开，而是展开浮层并停在确认状态。
- 没有可开的页面时禁用，提示 `No page to open`。
- 侧边栏窄于 240px 时先收起内存数字；圆点放不下时整颗换行隐藏，等你的那颗排最前。

代价是误触会一次开出几个标签页，所以做成了原型里可开关的选项。

---

## 4. 布局与样式（A）

```
┌────────────────────────────────────────────────┐
│ Browsers  4 · 979 MB     [↗ Open 4 pages] ⧉ Copy│  标题行 42
├────────────────────────────────────────────────┤
│ ▣  scores                       ↗      214 MB  │  平时
│    localhost:5173/scores  +2⌄                  │
│ ▣  Per-project resume window    ↗   ⧉   ✕      │  悬停 / 键盘焦点
│    localhost:1420/settings                     │
├────────────────────────────────────────────────┤
│ ◷ 4 hours                      [Close 2 unused]│  底栏 42
└────────────────────────────────────────────────┘
```

| 项 | 规格 |
|---|---|
| 浮层 | 宽 446px，和 Usage 一致；`--r-18`、2px `--line`、`--pop-shadow`；最高到窗口顶部 56px 处 |
| 行 | 网格 `32px / 1fr / 104px`，行高 52px，间距 11px，圆角 13px |
| 右格 | 固定 104px = 3 × 32 + 2 × 4。内存、三个键、Keep / Close、`Closing` 都叠在这一格 |
| Open | 始终可见，位置不变 |
| Copy、Close | 悬停或键盘焦点时出现在内存的位置，只改 `opacity` |
| 主按钮 | `Open N pages` 用芥末黄 `--primary`，全面板唯一一个实心主色 |
| 地址 | 域名完整、用 `--text-1`；路径用单段自然尾部省略（避免中段硬切把单词腰斩或在省略号后留出空白断层）；完整地址在 `title` |
| 文件 | 文件图标 + `上级目录/文件名` |
| 等你 | 圆点 `--need-dot`，文字 `--need-words`，地址保留 |
| 更多标签页 | `+2` 小胶囊，就地展开，每个标签页有自己的 Open / Copy |

**不跳的判定标准**：行、名字列、副标题、右格的位置和尺寸在平时、悬停、确认三种状态下逐像素相同。原型已用脚本量过：A 和 B 相同，现在的样子会动。

### Settings › Browser

`Rows` 不变。它在 Settings 里没有浮层的标题行，所以在列表上方加一条：

```
Browser                            [Close unused browsers]   ← 不动
┌──────────────────────────────────────────────────────┐
│ Browser for agents   4 browsers open · 979 MB  Ready │
│ Close unused after   [1 hour|2 hours|4 hours|…]      │
│ Open now                  [↗ Open 4 pages]  ⧉ Copy   │  ← 新增
│ （同一套行）                                          │
└──────────────────────────────────────────────────────┘
```

打开和关闭两个批量动作一个在列表头、一个在页头，不挨着。现有 `Browser for agents` 行的开关（`<Switch>`）照旧保留。

---

## 5. 动作规则

### 5.1 「打开」是什么意思

在系统默认浏览器里**重新加载同一个地址**，不是把 agent 的那个标签页搬过来。

- 隐藏 Chrome 用的是 `--isolated` 临时配置，登录状态、填过的文字、页面内状态都不会带过去。
- 反过来，你的浏览器会用**你自己的**登录状态打开它。
- agent 的浏览器不受影响，打开后仍在列表里。
- `Opened` 表示系统接受了请求，不保证页面能加载。例如开发服务器已经停了，你会在浏览器里看到连接失败。

按钮文案沿用 `PagePane` 已有的 `Open in your browser` 和 `Copy address`。

### 5.2 哪些地址能开

| 地址 | 显示 | Open | Copy | 计入批量 |
|---|---|---|---|---|
| `http:` `https:` | 域名 + 路径 | ✓ | ✓ | ✓ |
| `file:` | 文件图标 + 短路径 | ✓ 先过安全检查 | ✓ | ✓ |
| `null`、`about:blank` | `No page yet` | — | — | — |
| `data:`、`blob:` | `Inline page` | — | — | — |
| `chrome-error:` | `Page did not load` | — | — | — |

不能开的行不放禁用按钮，只留 Close，位置不变。

`file:` 走 `links.rs` 已有的 `app_for`：普通文件用它的默认应用打开（不一定是浏览器），会运行的文件只在 Finder 里显示。

### 5.3 批量

- **范围**：每个浏览器当前所在的那一页。其他标签页在 `+N` 里单独打开，否则数字会让人意外。
- **去重**：按规范化后的完整 URL（`new URL(url).href`），保留查询参数和 `#`，因为前端路由常靠它们区分页面。不能按 `address` 去重，它丢了协议，还可能被截断。
- **数字**：按钮上写的是去重后真正会打开的页数，所以 10 个浏览器可能是 `Open 6 pages`。
- **排除**：正在关闭和已经关闭的。
- **顺序**：和列表一致。
- **复制全部**：一行一个完整 URL，和「打开全部」同一组、同一顺序。
- **只有 1 页时**：不显示批量打开按钮（行内已有常显的 `↗`），但**保留标题行的 `Copy`**，避免单浏览器静止态下整个面板看不到任何复制入口（与同级 `UsagePopover` 常显 `Copy summary` 一致）。0 页时两者都不显示。

### 5.4 门槛

**超过 8 页先问。** 标题行原地换成 `Open 12 pages?  Cancel  [Open 12]`，焦点落在 Cancel。

Chromium 和 Firefox 的门槛是 15。8 是我的判断：那两处是用户自己整理的书签，这里是 agent 打开的，你未必知道有多少。复制全部不设门槛，它没有副作用。

### 5.5 哪些要确认

| 动作 | 确认 |
|---|---|
| Open、Copy、Copy 全部 | 不问 |
| Open 全部，超过 8 页 | 标题行里问 |
| Close，一般的行 | 不问，agent 需要时会重开 |
| Close，等你确认的行 | 行内 `Keep / Close`，副标题换成 `It asks you about this page` |
| Close N unused | 不问，不会包含等你的行 |

### 5.6 反馈

全部在原地，不用 toast。

| 情况 | 反馈 | 时长 |
|---|---|---|
| 单个打开 / 复制 | 图标变 ✓ | 1.4 s |
| 全部打开 | `Opened 4` | 1.4 s |
| 部分失败 | `Opened 3 of 4`，图标变 !；失败行的副标题写原因 | 4 s / 6 s |
| 全部复制 | `Copied` | 1.4 s |
| 复制或关闭失败 | 底栏红字 `Could not copy` | 6 s |

- 会变的文字按最长的一种预留宽度，按钮不伸缩。
- 不用 toast 的原因：Page 标签页是盖在窗口上的原生视图，只会给 `menu`、`dialog`、`listbox` 让位（`PagePane.tsx:58`），toast 可能被挡住。

---

## 6. 状态

| 状态 | 圆点 | 副标题 | 右格 |
|---|---|---|---|
| `step`、`used` | 绿 | 地址 | 内存 ⇄ 三键 |
| `waiting` | 赤陶 | 地址 · **Waiting for you** | 内存 ⇄ 三键 |
| `waiting`，点了 Close | 赤陶 | It asks you about this page | Keep / Close，行底淡红 |
| `unused` | 灰 | 地址 · 6 min | 内存 ⇄ 三键 |
| `unused` + `download` | 绿 | 地址 · downloading | 内存 ⇄ 三键 |
| `unused` + `text` | 灰 | 地址 · typed text · 38 min | 同上（现在到不了） |
| `closing` | 灰 | 地址 | Closing |
| `closing`，正在走一步 | 绿 | 地址 · after this step | Closing |
| `gone` | 无 | Closed | `351 MB freed` ⇄ Open、Copy |
| 打开失败 | 原样 | 红字原因 | 原样 |
| 内存未知 | 原样 | 原样 | 平时只有 Open |
| 线程已删除 | 原样 | 原样 | 通用火花图标，名字 `A thread that is gone` |

### 顺序

等你的 → 在用的 → 闲置的（最近用过的在前）。

现在是「闲置最久的在最前」，适合找该关的；加了打开之后，更常找的是正在用的。关闭闲置的已有批量按钮。

**冻结**：鼠标在列表里，或键盘焦点在列表里时，行不换位，新来的接在末尾。离开后再重排。

### 退场

关闭后显示 1.8 秒 `351 MB freed`，然后移除。鼠标在列表里时先不移除，避免下面的行顶上来。

最后一行消失后，浮层和侧边栏那一行一起消失，焦点交给下一个侧边栏控件。

---

## 7. 键盘与无障碍

| 键 | 作用 |
|---|---|
| `↩` / `Space` | 按下当前按钮 |
| `Tab` | 标题行 → 各行的 Open、Copy、Close → 底栏 |
| `↑` `↓` | 上一行 / 下一行的同一个按钮 |
| `Home` `End` | 第一行 / 最后一行 |
| `⌘C` | 焦点在某一行、且没有选中文字时，复制该行地址 |
| `Esc` | 一次退一步：确认 → 时间选择 → 关闭浮层 |

- **不加全局快捷键**，避免和现有的冲突。
- 浮层 `role="dialog"`；打开时焦点移入，关闭时还给那一行，做法同 `UsagePopover`。
- 列表用 `ul / li` 加真正的按钮，不用 `listbox`：每行有多个动作，`listbox` 表达不了。
- 每个按钮的名字带上对象：`Open localhost:5173/scores in your browser`、`Close the browser of scores`。
- 结果经一个常驻的 `role="status"` 播报。它放在侧边栏那一行旁边，浮层没开时用直开键也能听到。
- 行内显示条件用 `:has(:focus-visible)`，不用 `:focus-within`，否则鼠标点过之后按钮会一直留着。
- 焦点不丢：Keep 之后回到原来的 Close；关闭一行后移到下一行的 Close，没有下一行就往上。
- 时间选择用方向键只移动、不生效，按 `↩` 才生效：选短了会立刻关掉浏览器。
- 点击区至少 32 × 28px；`+2` 看起来 17px 高，实际可点 25px。
- 状态不只靠颜色：等你、下载、闲置都有文字。「在用」靠圆点加 `title`，和现在一样。
- `prefers-reduced-motion` 时去掉所有过渡；没有悬停的设备上三个键始终显示。

---

## 8. 数据与实现

### 8.1 原则

- `address` 只用来显示，新增的 `url` 只用来操作，两者不互相推导。
- **`url` 有值 = 能开也能复制。** 判断只在后端做一次。
- **不放宽 `openExternal`。** 回复里的链接也走它（`openLink` → `openExternal`），放行 `file:` 等于让任何一条回复都能打开本机文件。Tauri 的 opener 权限本来也只有 `http`、`https`、`mailto`、`tel`；而且它吞掉错误，做不到如实反馈。
- **批量打开在后端循环。** 第一个页面一打开，Ruddy 就退到后台，前端定时器会被压住（`PagePane.tsx` 已有这条注释）。

### 8.2 后端

**`keeper.cjs`**（第二阶段）

```js
/** 当前页的引用。地址会在两步之间变，例如前端路由。 */
let at = null;
const live = () => (at && !at.isClosed() ? at.url() : openPages()[0] ?? url);

// started.on("disconnected") 里随 browser = context = null 一起清零：
at = null;

// answer() 里，url 更新之后：
at = context?.pages().find((page) => page.url() === url) ?? at;

// tell() 里：url 改用 short(live())，并加上其余标签页
tabs: openPages().filter((one) => one !== live() && /^(https?|file):/.test(one)).slice(0, 20),

// data: 和 blob: 可能有几 MB，又打不开，只留个头
const short = (one) => (/^(data|blob):/.test(one ?? "") ? one.slice(0, 64) : one);
```

**`open.rs`**

```rust
struct Told {
    // …
    tabs: Vec<String>,      // 整个结构已是 #[serde(default)]，旧 keeper 不写也能读
}

pub struct Row {
    // …
    pub address: Option<String>,   // 不变
    /// 完整地址。只有能在用户浏览器里打开时才有。
    pub url: Option<String>,
    /// 同一浏览器里的其他页面。
    pub tabs: Vec<Tab>,
}

pub struct Tab { pub url: String, pub address: String }

/// http、https、file，且不超过 16 KB。原样返回，绝不截断：截过的地址会打开别的页面。
fn openable(url: &str) -> Option<String>

/// 在用户的浏览器里打开这些页面，逐个说明结果。
#[tauri::command(async)]
pub fn open_pages(app: AppHandle, urls: Vec<String>) -> Vec<PageOpened>

pub struct PageOpened { pub url: String, pub how: Option<&'static str>, pub error: Option<String> }
// how: "browser" | "app" | "finder"
```

`open_pages` 的规则：

| 协议 | 做法 |
|---|---|
| `http`、`https` | `sys::open_url`，macOS 上用 `/usr/bin/open`，能拿到退出状态 |
| `file` | `tauri::Url::parse` → `to_file_path()`（复用 Tauri 重导出，不额外加 `url` 依赖）→ `RealPath::real_path()` 规范化 → `links.rs` 的 `app_for`（需改成 `pub(crate)`）→ 打开，或在 Finder 显示 |
| 其他 | 返回错误，不打开 |

- `app_for` 只接受 `is_known` 的路径，且按 `PathBuf` 精确匹配。`look()` 列出 `file:` 行时与 `open_pages()` 打开前都必须先走 `RealPath::real_path()` 再调用 `links::remember(&real)` / `app_for(&real)`，避免 macOS 上 `/var` ↔ `/private/var` 等符号链接导致误拒；同时**只有列表里出现过的文件**才能打开，不必另造一套授权。
- 传地址而不是 id：你点的是看到的那个地址，即使 agent 在这一瞬间换了页。
- 单次最多 50 个，按顺序打开；一个失败不影响其余。

**接线**：`lib.rs` 的 `generate_handler!`、`build.rs` 的命令表、`capabilities/default.json` 的 `allow-open-pages`。漏掉后两处，命令会被拒绝。

### 8.3 前端

| 文件 | 改动 |
|---|---|
| `lib/types.ts` | `OpenBrowser` 加 `url: string \| null`、`tabs: { url: string; address: string }[]`；新增 `PageOpened` |
| `lib/api.ts` | 新增 `openPages(urls): Promise<PageOpened[]>`；`openExternal` 不动 |
| `lib/browsers.ts` | 新增 `pagesOf(open)`（去重后的批量列表）、`arrange(listed, order, held)`（排序与冻结）、`splitAddress()`；`Browsers` 加 `openPages`、`failed` |
| `lib/demoBrowsers.ts` | 补 `url`、`tabs`，加 `about:blank`、重复、长地址、失败的样例 |
| `components/Browsers.tsx` | `BrowsersLine` 改为一个框两个按钮；`BrowserRow` 改为固定右格；新增 `BrowsersHead`，浮层和 Settings 共用；`BrowsersList` 补上焦点移入与还原 |
| `components/CopyButton.tsx` | 复用 `copy()`；组件本身可加 `className` |
| `browsers.css` | 按第 4 节重写；`.hb-dot.ask` 改用 `--need-*`；宽度改为 446px |
| `ui.css` | 不用改，`.hb-line` 仍是外框的类名 |

排序放前端：冻结只有前端知道，后端顺序和它的测试（`open/tests.rs`）就不用改。

### 8.4 安全与隐私

- 完整地址可能带令牌，例如 `?token=…`。它只发给主窗口（`capabilities` 里 `webviews: ["main"]`），不写日志，不进新文件。`<pid>.json` 里本来就有完整地址。
- 显示时去掉 `user:pass@`，复制和打开保留原样。
- agent 能决定地址，所以协议用白名单，`file:` 必须过 `app_for`。

### 8.5 测试

- Rust：`openable` 覆盖 http / https / file / about / data / 超长；`url` 不截断、`address` 照旧截断；没有 `tabs` 的旧状态文件仍可读；`open_pages` 拒绝没列出过的文件和其他协议。
- 前端：去重（查询参数不同、`#` 不同、末尾斜杠、大小写域名）；冻结；少于 2 页；门槛 8 / 9。
- 浏览器里：三种状态下量右格和名字列，必须完全相同。
- 跑 Rust 全套时带上 `-- --skip dictation`。

### 8.6 分期

| 阶段 | 内容 | 依赖 |
|---|---|---|
| 1 | `url`、`open_pages`、A 的行和标题行、侧边栏直开键、Settings、配色、冻结、键盘 | 不改 `keeper.cjs`，它已经在写完整 `url` |
| 2 | 实时地址与 `+N` 标签页 | 改 `keeper.cjs`，下一次运行起生效 |
| 3 | 最近关闭（如果要） | 见第 9 节 |

阶段 1 有一个已知误差：`url` 是 agent 上一步结束时的地址，页面若在两步之间自己换了路由，会旧一点。阶段 2 解决。

---

## 9. 要你定的三件事

1. **侧边栏直开键要不要？** 建议要，它才是字面上的「一键」。不要的话，打开全部就是两下：先开列表，再点 `Open N pages`。
2. **门槛 8 页合适吗？** 想和 Chromium、Firefox 一致就用 15。
3. **要不要「最近关闭」？** 浏览器在回合结束约 10 秒后自动关，想看成果时常常已经没了。可以在列表底部留最近 5 个地址，只放内存里，退出即清。建议先上阶段 1，用几天再定。

---

## 10. 没有验证的

- 原型只在 Chromium 里测过，没有在 Tauri 的 WKWebView 或 Windows 上跑。
- 默认浏览器连续收到多个打开请求时，标签页的先后顺序、是否同一个窗口，没有实测。
- 第 8 节的代码是设计草图，没有编译。
- 没有用读屏软件实际听过。
- 原型没有演示两处：最后一行消失后焦点交给下一个侧边栏控件；地址里的 `user:pass@` 在显示时去掉。

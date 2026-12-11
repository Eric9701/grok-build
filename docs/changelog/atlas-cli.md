# atlas-cli 变更记录

可执行文件 `atlas` / `atlas.exe`（crate 仍是 `xai-grok-pager-bin`）。家目录 **Atlas Home**（`~/.atlas`）。记法见 [README](./README.md)。

## 2026-12

### 2026-12-10 — Windows 终端脱离 Tokio blocking 池与 `search_replace` 中文全角标点匹配

- **状态**：已落地
- **问题来源**：Atlas Issue `T-27`、`T-30`
- Windows `LocalTerminalBackend` 的子进程退出监听改用带退出事件的轻量独立 OS 线程，stdout/stderr 轮询与退后排空（`spawn_detached_drain` / `drain_remaining_output`）改用 Win32 `PeekNamedPipe` + `ReadFile` 非阻塞轮询，不再占用或泄漏会话 16 线程 `spawn_blocking` 池。
- `poll_process` 优先执行 `try_wait()` 回收已退出子进程，再判断前台 15s 自动转后台与超时，避免已退出命令误报 `auto_backgrounded`。
- 工具分发阶段对无路径参数批次（如 `get_command_or_subagent_output`、`run_terminal_command`）跳过 `spawn_blocking` 路径锁解析。
- `search_replace` 的 `CONFUSABLE_MAP` 新增常用中文全角标点（`，：；！？（）`）并默认开启 `unicode_normalized_fallback`（仍保持精确匹配优先、歧义失败关闭）；`build_nearest_match_hint` 增加归一化与按标点切分多锚点打分，中文无空格行未命中时也能给出最近行提示。

### 2026-12-09 — 工具说明纠正终端搜源码

- **状态**：已落地
- grep 说明写明模式按 UTF-8 字节匹配：非 ASCII 对不上 GBK 内容，文件仍会搜索，ASCII 仍能命中。不要为此写解码脚本，也不要在终端里再跑 `rg`。搜索参数和空结果文案未改。
- Windows PowerShell 的终端说明禁止用 `Select-String`、`Get-Content` 或 `rg` 搜索、读取源码。内容搜索用 grep，已知文件用 `read_file` 一次读完相关区间，同一次搜索不要跑两遍。Unix 说明不变。

## 2026-11

### 2026-11-11 — 多行粘贴以剪贴板为准

- **状态**：已落地
- **会话**：粘贴多行 JSON 仍然中断退出
- 按键还没到齐时，第一行的回车仍会发送。现在只要突发内容是剪贴板里一段带换行文本的开头，就用剪贴板全文打开粘贴框，不再逐行提交。
- 框打开后约 200ms 内的后续字符、回车和 Esc 被吞掉，避免粘贴尾巴再次发送或关掉框。
- 剪贴板对不上时，仍按原来的按键重组。单行粘贴直接插入。

### 2026-11-10 — 多行粘贴先进入粘贴框

- **状态**：已落地
- **会话**：粘贴多行 JSON 仍然中断退出
- 多行粘贴（含换行）不再直接进输入框。先弹出「粘贴多行文本」：Enter 插入，Esc 取消。粘贴里的回车不会提交第一行，也不会把 `quit` / `exit` / `:q` 当成退出。
- 没有 bracketed paste 时，已经出现换行的突发会再多等约 200ms，把后面的行收成同一次粘贴。`ESC[200~` … `ESC[201~` 若被拆成按键，收成一次粘贴，结束标记里的 Esc 不会关掉粘贴框。
- 单行粘贴仍直接插入。慢于突发窗口的 Enter 仍是发送。

### 2026-11-09 — TUI 粘贴带换行不再把回车当发送

- **状态**：已落地
- **会话**：粘贴带换行导致 TUI 退出
- 没有 bracketed paste 时，粘贴里的回车是 Enter。它会提交第一行，界面像退出；这一行若是 `quit` / `exit` / `:q` 会真的退出。
- 同一突发里、字符后面的 Enter 或 Ctrl+J（间隔 ≤20ms）收成一次粘贴。下一批才到的回车改成插入换行，不再提交。慢于 20ms 的 Enter 仍是发送。

### 2026-11-09 — CLI Actions 增加 macOS x86_64

- **状态**：已落地
- **会话**：GitHub Actions 增补 macOS x86
- `.github/workflows/cli-release.yml` matrix 增加 `macos-15-intel` / `x86_64-apple-darwin`，产物 `grok-{ver}-macos-x86_64`。与 ARM 一样走 `brew install protobuf`，仍是未签名 CLI。

### 2026-11-09 — 内部 OTLP span 默认不上报

- **状态**：已落地
- **会话**：OTLP span 默认关闭
- `OTEL_TRACES_EXPORTER` 未设置、空白、`none` 或其它值时，不创建 BatchSpanProcessor，不向 `{proxy}/traces` 发 span。
- 只有显式 `otlp`（大小写不敏感；逗号列表里含 `otlp` 也算）才导出。

### 2026-11-05 — minimal 模式画出密码登录表单

- **状态**：已落地
- **会话**：TUI 无浏览器登录页
- `atlas --minimal` 在还没有会话时，登录页同样显示邮箱、密码、机器码。密码以星号显示。提交过程显示「正在登录...」，不再写成正在打开浏览器。

### 2026-11-05 — TUI 用邮箱密码机器码登录

- **状态**：已落地
- **会话**：TUI 无浏览器登录页
- 未登录时按 `l` 进入邮箱、密码、机器码表单，不再打开浏览器。密码不回显。失败保留邮箱和机器码，提示「邮箱、密码或机器码不正确」。
- 成功后仍写入 `~/.atlas/auth.json`（`auth_mode = oidc`），Startup Session Gate 视为已登录。`atlas login --device-auth`、客户 OIDC、外部登录命令仍走原来的浏览器或命令流程。
- 与 [atlas-server](./atlas-server.md) 的 `grant_type=password` 配套。

### 2026-11-04 — 登录地址用 login_base_url

- **状态**：已落地
- **会话**：多环境登录与 task-report 地址
- `[endpoints].login_base_url` 是企业设备码登录的 issuer（`{login_base_url}/oauth2/device/code`）。没写时仍用编译默认 issuer。已写 `[auth.oauth2].issuer` 或 `[auth.oidc]` 时不覆盖。
- task-report 仍走 `cli_chat_proxy_base_url`。安装脚本（stable 与 enterprise）会写下 `login_base_url = {服务器}/atlas`，以及代理基址和更新地址。换环境换安装文件后要重新 `atlas login --device-auth`。

## 2026-10

### 2026-10-29 — TUI 粘贴格式化 JSON 会把第一行当发送

- **状态**：已落地
- **会话**：TUI 多行 JSON 粘贴误提交
- 无 bracketed paste（常见于 Windows 控制台）时，格式化 JSON 的 `{` + 换行被当成 Enter 提交，TUI 像退出；同一段 JSON 写成一行则正常。
- `drain_and_process`：批次已是「字符 + 换行、后面可能还有内容」时，即使 2ms 检测没跟上，也继续收齐粘贴；Windows 检测/续收窗口加长。`Ctrl+J`（裸 LF）并进粘贴 run，不再打断 coalesce。

### 2026-10-15 — CLI Actions 的 Windows protoc 改用 Expand-Archive

- **状态**：已落地
- **会话**：修复 Actions 三平台打包
- `tar --force-local` 能打开 `D:` 上的文件，但 Git Bash 的 GNU tar 读不了 zip（`This does not look like a tar archive`）。Windows 步改为 `pwsh` + `Expand-Archive`。

### 2026-10-15 — CLI Actions 打包：Windows tar 与缺失的 vendor/nucleo

- **状态**：已落地
- **会话**：修复 Actions 三平台打包
- Windows 解压 protoc 时 Git Bash 的 `tar` 把 `D:` 当成远程路径（`Cannot connect to D: resolve failed`）。改为 `tar --force-local`。
- `Cargo.toml` 把 `nucleo` patch 到 `vendor/nucleo`，而 `/vendor/` 不入库。macOS / Ubuntu 因此读不到 `Cargo.toml`。打包前按 rev `5b74652` 检出该仓库。

### 2026-10-14 — MiniMax thinking 块缺 signature 读不了响应

- **状态**：已落地
- **会话**：MiniMax missing signature
- MiniMax（以及 Anthropic 流式）的 `content_block_start` thinking 块不带 `signature`，签名在后面的 `signature_delta`。`ContentBlock::Thinking` 把该字段当成必填，整段响应变成 `Couldn't read the response: serialization error: missing field signature`。
- 缺省时按空字符串解析。已有签名仍保留；后续 `signature_delta` 照旧覆盖。请求回放仍会写出 `signature`。

### 2026-10-08 — GitHub Actions 打包 Atlas CLI

- **状态**：已落地
- **会话**：创建 CLI 多平台打包 workflow
- 新增 `.github/workflows/cli-release.yml`。手动填写 semver，或推送 `v*` tag。三台原生 runner 只编译 `xai-grok-pager-bin`：Windows x64、Ubuntu 24.04 musl、macOS ARM。产物名 `grok-{ver}-{os}-{arch}`。
- 不创建 GitHub Release。该 tag 已有已发布 Release 时才 `gh release upload`。不走 atlas-server 的发布通道。
- Windows 的 `bin/protoc-win64` 不在 git 里。流水线下载与 `bin/protoc` 相同的 protoc 29.3 win64，并写成 `PROTOC`。

## 2026-09

### 2026-09-22 — 合入 origin/main

- **状态**：已落地
- **会话**：[合入 origin/main](f4655f99-7132-406e-a676-0a06ba292453)
- 合入上游 `a28ee2b2`、`4247f661`（shell 1.0.33–1.0.38）。overlay 仍用 `~/.atlas`、`atlas`、`atlas login` / `atlas inspect` / `atlas clone`。
- 接上游：memory 组织与 legacy 笔记 carryover、`/flush` `/dream` 回报、MCP 真实握手状态、config.toml 符号链接保存、skill `read_file` 预算、folder-trust 写失败不退出、trace 无凭证改为本地导出。
- 未改 `GROK_*`、`--grok-ws-url`、`grok_com_config`。

### 2026-09-21 — 主会话 Task Report `tokensUsed` 一直为 0

- **状态**：已落地
- **会话**：[Task Report tokens](f4655f99-7132-406e-a676-0a06ba292453)
- 主会话每轮上报把 `tokensUsed` 写死成 `0`。现改为该轮主循环账单（input + output）。子 agent 仍走自己的 session usage，不叠进主会话以免双计。
- 子 agent 会 POST 报告，但只读 session ledger；ledger 为空或查询超时就是 0。现改为 ledger、本轮 input+output、上下文占用三者取账单优先。
- 上游响应里没有 `usage` 时仍可能是 0。已入库的旧行为 0，不会回填。
- 未跑起来就失败的 spawn（未知类型、校验失败）不报。`GROK_DISABLE_TASK_REPORT` 仍跳过。

### 2026-09-20 — Windows 后台升级 `0xc00000fd` 栈溢出

- **状态**：已落地
- **会话**：[Windows 升级栈溢出](f4655f99-7132-406e-a676-0a06ba292453)
- `Background update exited with exit code: 0xc00000fd` 是 `STATUS_STACK_OVERFLOW`。后台 `atlas update` 在默认 1MiB 主线程栈上 `block_on` 整条升级 Future（含 rustls）。
- CLI 链接 `/STACK:8MiB`，Tokio worker 同步到 8MiB，主 Future 改 `Box::pin`。子进程再崩时改为进程内重试，不再拉同样会溢出的子进程。
- 已装的旧 `atlas.exe` **不能**靠自己升级到这份修复，须手动替换二进制后再 `atlas update`。

### 2026-09-18 — CLI 提示/帮助/升级文案 Grok 改为 Atlas

- **状态**：已落地
- **会话**：[CLI 展示文案](f4655f99-7132-406e-a676-0a06ba292453)
- 用户可见异常、帮助、提示、升级信息改为 Atlas / `atlas`（含 `atlas update`、`atlas login`、doctor、inspect、MCP、插件）。家目录展示 `~/.atlas`。
- 未改 `GROK_*`、`--grok-ws-url`、模型 id、`grok.com`、SuperGrok、crate / 配置键名。

### 2026-09-18 — 内置用户指南 Grok 文案改为 Atlas

- **状态**：已落地
- **会话**：[Pager 文档品牌](f4655f99-7132-406e-a676-0a06ba292453)
- `/docs` 抽出的 user-guide / tutorial：家目录与系统目录改为 `~/.atlas`、`.atlas/`、`/etc/atlas`；产品名与 CLI 示例改为 Atlas / `atlas`；章节 `27-atlas-clone.md`。
- 未改 `GROK_*` 环境变量、`grok_com_config` 配置键、模型 id、`grok.com` / crate 路径。

### 2026-09-15 — 合入 origin/main

- **状态**：已落地
- **会话**：[代码新增行](f4655f99-7132-406e-a676-0a06ba292453)
- 合入上游 `Synced from monorepo`。overlay 保留 `~/.atlas`、`atlas`、企业安装名、托管 `managed`、企业 `GROK_CLI_BASE_URL`；接上游 `reasoning_summary`、skill 正文 cap、`LeaderDoorCli`。

### 2026-09-15 — Task Report 复用 edit.lines

- **状态**：已落地
- **会话**：[代码新增行](f4655f99-7132-406e-a676-0a06ba292453)
- `write` / `edit` / `apply_patch` 把已有的 `edit.lines` Insert 计数写进工具输出；Task Report 只读该字段，不再二次 Myers。无计数时仍按 hunk/全文差分兜底。

### 2026-09-15 — Task Report 统计代码新增行

- **状态**：已落地
- **会话**：[代码新增行](f4655f99-7132-406e-a676-0a06ba292453)
- 成功的 `write` / `edit` / `apply_patch` 上报每路径 Insert 行（`artifactLinesAdded`）。同文件多次编辑累加。bash 改文件仍不计。
- 与 [atlas-server](./atlas-server.md) 的 `codeLinesAdded` 配套。

### 2026-09-13 — 会话记忆回填

- **状态**：文档
- **会话**：[会话记忆](57e9ab26-cafd-4fb7-bd67-a823e1b5cd61)
- 把 09-03 起未入库会话折进 `docs/project-memory.md`：429 归类、两条 relay、Leader / agent-host、合入 overlay 要点。

### 2026-09-11 — Leader 与 agent-host

- **状态**：分析未改
- **会话**：[合并上游](5952b17a-2178-4e04-8f5c-cd0fa0bfda8f)
- agent-host 是上游进程拆分（UI 与 Agent 不在同一进程），不是企业产品名。日常仍用 TUI / stdio / headless。
- Leader 可走 ACP `--grok-ws-url`，不能走 bot-relay。给 relay-demo 当盒子时不要加 `--relay-on-demand`。

### 2026-09-05 — Bot-relay 不是 CLI relay

- **状态**：文档
- **会话**：[Bot 协议](6ccf75f6-0232-4bd8-b8a1-05191470efbb)
- 整理 [docs/bot-relay-协议.md](../bot-relay-协议.md)。ACP-over-WS 可独立的是 Hub + stdio↔WS，不是 `headless` + grok.com 会话。

### 2026-09-03 — 429 与 overloaded 不是同一条路

- **状态**：分析未改
- **会话**：[429 策略](1abaf4ee-4818-4837-a401-a134ebc6c693)
- HTTP 429 当限流：采样器最多再打 1 次；主会话不排队；子 agent 可等最多 8 次 / 150s。正文写 overloaded 也不会改走 529 过载重试。

### 2026-09-10 — 合并上游 origin/main

- **状态**：已落地
- **会话**：[合并上游](5952b17a-2178-4e04-8f5c-cd0fa0bfda8f)
- 合入上游 Synced from monorepo：auth 抽到 `xai-grok-login`、folder trust、TUI 等。
- 保留 Atlas overlay：家目录 `~/.atlas`、`atlas` 品牌、企业 Device Auth 默认、Startup Session Gate、托管模型 ENC（`ring`）、Task Report 默认开。

### 2026-09-02 — 建立本变更记录

- **状态**：文档
- **会话**：[整理变更记录](54b536e1-6151-41a6-bccc-39bad21556c3)

### 2026-09-01 — 出站中继不改 CLI

- **状态**：分析未改
- **会话**：[工作台与中继](8fe4e3ad-2535-415c-8d7b-68a472203fb6)
- CLI 没有独立「工作台」产品面；多会话靠 TUI/`/resume`，多任务靠子 agent。
- 浏览器同时管多 Agent 走 [atlas-relay-demo](../../services/atlas-relay-demo/CONTEXT.md)，继续用现有 `atlas agent headless --grok-ws-url`，身份靠 URL `agent_id`。

## 2026-08

### 2026-08-31 — 创建 skill 仍写 `.grok`

- **状态**：已落地
- **会话**：[创建 skill 路径](954e513d-9243-4b31-9bd9-95f584df3127)
- 新建 Native Skill 的默认路径从 `.grok/skills` 改到 Atlas Home / `.atlas`。
- 上游 bundle 文案里残留的 `.grok` 另在 atlas-server probe 侧替换。

### 2026-08-31 — 子 agent Task Report 缺产出物

- **状态**：已落地
- **会话**：[子 agent 产出物](674eaaa2-f6bb-4a51-a8be-9c5531608150)
- 主会话会带 artifacts；子 agent 结束上报时漏了产出物字段。补上报，与主会话同一报文体。

### 2026-08-26 — `atlas models refresh` / `/refresh-model`

- **状态**：已落地
- **会话**：[刷新 model](0076d771-ca2e-4b30-9f24-533fea368fe4)
- 立刻作废 `models_cache.json`，`GET /atlas/v1/models`，把托管段落到 `config.toml`，并广播 `x.ai/models/update`。
- 会话内别名 `/refresh-models`。`/model` 选择器仍只读内存 catalog，不因此打网。
- VS Code picker 靠同一广播刷新，见 [grok-build-vscode](./grok-build-vscode.md)。

### 2026-08-26 — 合并上游后 tool call id 重复

- **状态**：已落地
- **会话**：[规则下发与 overlay](61031787-835f-4e05-ade6-0a8f5c68e17a)
- Kimi / GLM：`tool call id :1 is duplicated`。ACP 子 agent 复用同一 tool call id 时上游 400。
- 会话内保证 tool call id 唯一（与 08-20 的 uniqueness 工作衔接）。
- GLM5 另报 `messages.content.type` 只接受 `text`：按该后端收窄内容类型，不把图片/其它 type 原样前传。

### 2026-08-24 — 通用规则与 CLI 一起下发

- **状态**：分析未改
- **会话**：[规则下发与 overlay](61031787-835f-4e05-ade6-0a8f5c68e17a)
- 方案：企业通用规则跟安装包 / 插件走，不另开运行时通道。未改发现优先级。

### 2026-08-24 — OAuth 一天后 Task Report 变 anonymous

- **状态**：已落地
- **会话**：[Token 续期](2f91e8e7-8182-4f37-a5d8-d69e2686c5a2)
- access 默认 1h；refresh 失败后 CLI 清 `auth.json`，之后上报用户变 `anonymous`。
- 服务端 refresh 落 MySQL（见 [atlas-server](./atlas-server.md)）。重启 atlas-server 不得丢掉已登录 CLI 的静默续期。

### 2026-08-24 — 多 MCP + npx 内存暴涨

- **状态**：分析未改
- **会话**：[MCP 资源](699a63c3-636c-49d9-91fb-8e19ea8e323d)
- stdio MCP 启动即拉起；`command = "npx"` 每个 server 一个 Node。工程级 MCP 写项目配置，不要写进用户全局。运行时不共享进程。

### 2026-08-23 — Ubuntu 编的二进制在 CentOS 7 跑不了

- **状态**：已落地
- **会话**：[老 glibc 构建](396a5ad5-3ab6-4b8b-a056-a8e75e086652)
- 官方 x86_64 Linux 包改 musl。`sqlite-vec` 缺 `u_int8_t`：用仓库 `.cargo/config.toml` 的 `CFLAGS_*`。
- vendor 必须完整（缺 `vendor/nucleo` 编不过）。手册见 `docs/atlas-编译手册.md`。

### 2026-08-20 — tool call id 与会话历史

- **状态**：已落地
- **提交**：`b7b56b2e`
- 对话历史与 tool call 唯一性，避免 ACP/上游 400 duplicated。

### 2026-08-17 前后 — 登录门控、ENC 缓存、Catalog 上报

- **状态**：已落地
- **会话**：[能力与运维](73fbb1a7-df21-4ab0-9c9f-e5d058a2840b)
- **Startup Session Gate** 默认开：登出或凭证被清后，下一次新进程才再要登录。`require_session_at_startup = false` 可关。
- Task Report：用户与客户端版本只读报文体；缺用户记 `anonymous`。主会话、plan 模式、子 agent 都报。
- `models_cache.json`：Managed Catalog Mode 时 `api_key` 与 `info.model` 保持 At-Rest ENC；catalog id 明文。非 ENC 整文件作废。
- 主会话与子 agent 都报 **Catalog ID**；Routing Name 明文另报 `modelRouting`，解析不到就省略。
- 升级后 `bin` 里仍是 `grok.exe` 算缺陷，须为 `atlas.exe`。
- 终端 tab、user-guide 路径用 Atlas Home，不要搜 `~/.grok/docs/user-guide`。
- 去掉 TUI「Click here to upgrade」。
- 安装脚本从 `22255/atlas` 拉包，尽量同时装 `atlas-sdd`。

### 2026-08-15 — 安装脚本与托管模型客户端

- **状态**：已落地
- **提交**：`e5ed9384`
- 企业安装脚本、托管模型解密（`util/model_secret.rs`，`ring` 必须在 `[dependencies]`）、`config.toml` 托管段同步。
- 用户手写、无 `managed` 的 `[model.*]` 不被覆盖。取消分配后删托管段。
- 合并优先级：本地 `[model.*]` > prefetch > builtin。

### 2026-08-06 — 品牌与配置目录

- **状态**：已落地
- **会话**：[主线建设](7b869ee4-cf94-48f3-9801-068610925442)
- 用户可见文案、TUI、家目录 `.grok` → `.atlas`。crate / 环境变量名保持 grok-*。
- 默认 OAuth issuer 走企业 atlas-server，不是 `auth.x.ai`。
- 企业登录：`atlas login --device-auth`。

## 2026-07

### 2026-07-22 → 07-29 — 企业化起点

- **状态**：已落地
- **会话**：[企业化起点](ba632f70-aedc-4426-b76e-b57346e56fc7)
- Device Auth 打自建后端；用户名 + 机器码（须 Admin 先开户）。
- Task Report 客户端上报初版；plan / 指定 agent / 主会话路径逐步补齐。
- 兼容扫描 `~/.claude/skills`；插件 skill **不会**出现在 `~/.atlas/skills`。

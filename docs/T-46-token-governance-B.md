# T-46 B 批实施与核验

## 开关

仅对启动 CLI 的进程设置环境变量，重启该进程生效。没有改用户配置文件。旧版 CLI 会忽略这些开关。

| 环境变量 | 默认值 | 选项 |
|---|---|---|
| `GROK_USAGE_TRACE` | `summary` | `off` 关闭新统计，`summary` 只写汇总，`sampled_detail` 抽取约 1/16 的逻辑调用并保留整组重试，`detail` 记录全部可见尝试 |
| `GROK_EDIT_FAILURE_GUARD` | `observe` | `off` 关闭，`observe` 只记日志，`warn` 从第二次未命中增加提示，`enforce` 还会从第三次起跳过同版本同参数的重复匹配 |

如遇误拦，先退回 `observe`。保护只用于当前请求中非旧版的 `search_replace`。授权、路径锁和文件读取继续执行。键包含路径、内容、替换参数和匹配模式。超过 8 MiB 的文件不进入保护。按最近 32 个已完成的模型步骤保留最多 128 个键。跳过返回明确的未执行错误，不会写入文件，也不会直接终止本轮推理。

## 查看用量

在 Agent 会话目录查看 `inference_summary.json`。桌面端导出的会话诊断包使用 `agent/` 前缀。

- `usage.json` 继续沿用原有口径。新统计按采样尝试记录，两份文件不能相加。主流程、子任务、标题、摘要、压缩等可按 `byPurpose` 查看。直接子任务写进父会话的观测文件，归属保留在 `byOwner`。两种分组是同一批数据的不同视图。
- `logicalCalls` 是观测到的首次尝试数，`attempts` 包括重试。收到响应头记为 `confirmedSent`，进入传输后未收到响应头记为 `unknownDelivery`。代理内部的重发不可见。失败或取消后已收到的用量仍保留。
- `recentPrompts` 最多保留 128 个可关联的根请求。缺少可靠父指针的调用只进入可确认的分组。首次标题、双阶段压缩等调用可能没有根请求。没有追溯补齐老会话。
- `cacheReadRatio` 为有效缓存读取量除以对应统一输入量，`cacheCoverage` 为上述有效样本的输入量除以已知输入量。分母为零返回空值。缺报和异常不参与命中率分母，明确回传 0 参与。Messages 的普通输入、读取缓存、创建缓存合并为统一输入。各指标都不能直接推算真实收费。
- 时间使用毫秒。汇总中的各阶段耗时是样本总和，求平均值时除以对应的 `Samples` 数。没有观测到的阶段不得用整组请求数作分母。
- 详细模式下查看 `inference_trace.jsonl`，约 8 MiB 轮转，保留当前段与两个历史段。按 `logicalCallId` 分组、`attemptNo` 排序。请求指纹只在同进程同 Agent 内有比较意义。新统计不保存请求内容、文件路径、凭据或工具输出。
- `transportVisibility=partial` 表示可见范围有限。写入采用有界队列。队列溢出或写入失败在后续成功写入时标注 `droppedEvents` 和 `incomplete`。进程被强杀可能丢失末尾事件。去重保留最近 512 个尝试 ID，不做跨文件的历史重放。

## 诊断包

先看 `agent/manifest.json`。文件级 `complete` 表示导出是否完整，不保证上游计量完整。核对 `observed` 的旧账本调用数、主流程尝试数、子任务尝试数和时间范围。未绑定、未生成、超预算、读取失败或疑似写入中会单独标明。超过上限的 JSON 对象整份跳过，JSONL 仅保留可解析的完整记录。

`agent/agent_generations.json` 最多保留 64 条观测到的绑定变化。重新连接同一 Agent 不新增连续相同的记录。清空后重新绑定同一 ID 仍可能有历史重叠。该文件不能证明重叠部分的金额或 Token 归属，导出时只取当前绑定的统计，不猜测历史目录，不叠加历史快照。

## 本地回归

在 grok-build 根目录执行。ACP 脚本使用临时工作区和本地 HTTP 服务。

```powershell
cargo test --locked --offline -p xai-grok-sampler --lib
cargo test --locked --offline -p xai-grok-tools --lib search_replace
cargo build --locked --offline -p xai-grok-pager-bin --bin xai-grok-pager
python crates/codegen/xai-grok-shell/tests/token_controls_acp.py target/debug/xai-grok-pager.exe
```

在 grok-app 的桌面 Rust 测试中运行 `support_bundle` 和 `agent_binding_reconnect`。Windows 按仓库现有流程嵌入测试 manifest。

合成样本 F 将首轮 32 次主调用、第二轮 47 次主调用和晚到的 13 次子调用汇总为 92 次。该结果只验证归属算法。历史包没有这 13 次调用的独立证据。仍需用真实渠道核验缓存透传，并在受控环境验证多层子任务、并发授权与进程异常退出。

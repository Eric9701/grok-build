# T-46 C 批实施说明

对照 [总方案](T-46-token-governance.md) 第 6、7 节及 [B 批](T-46-token-governance-B.md)。本批改动集中在 CLI。首次部署建议沿用默认值，先用测试会话核对命中原因，再逐项放开。所有开关均为 CLI 进程环境变量，启动新进程后生效。

## 配置与回滚

| 变量 | 默认值 | 可选行为 |
|---|---|---|
| `GROK_ROOT_INPUT_BUDGET` | `observe` | `notify` 在下一次主采样前展示越档提示，`off` 关闭根预算归集 |
| `GROK_PROGRESS_GUARD` | `observe` | `warn` 追加一次纠偏，`enforce` 还允许暂停可确认的重复编辑失败，`off` 关闭 |
| `GROK_TASK_POLL_BACKOFF` | `observe` | `enforce` 订阅后台命令变化并推迟下一次采样，`off` 关闭 |
| `GROK_TOOL_OUTPUT_MODE` | `off` | `observe` 只记精简前后字节数，`structured` 对符合条件的工具结果实际精简 |

回滚单项行为可将对应变量改回默认值。需要完全关闭 C 批策略时四项都设为 `off`。沿用 B 批的 `GROK_USAGE_TRACE`，设为 `off` 时不再记录推理用量，根预算也没有数据来源。进度和等待策略独立运行。

## 判断依据

- **W17 普通根任务预算**　会话目录下 `inference_summary.json` 的 `rootBudgets` 按根请求保留最近 128 项。逻辑调用 32、64、128 次，或已知输入 200 万、500 万、1,000 万分别触发三档，单次跳档只记录最高档。查看 `knownInput`、`missingInput`、`attempts`、`logicalCalls`、`crossings`。显式未发出的尝试不计，已知输入按尝试相加，未知次数单列。重试不重复计逻辑调用。带根标识的子任务与辅助请求回到原根，晚到记录不会主动唤醒主任务。已跨档级别随汇总保存，待显示提示只保存在进程内，退出时可能没有展示。累计输入不能直接换算为费用，不改变 Goal 预算或设置金额硬停。
- **W08 进度判断**　每个执行分支单独跟踪。只在单工具调用及结果配对后判断。最近 12 步中每种证据都至少出现 4 次才考虑纠偏。相同读取、失败命令可提示。暂停限于连续 24 步可核验、文件版本未变、前后窗口都重复的原文未匹配。并行、未知结果和用户新指令会中断判断。原有相同调用保护和显式轮次限制仍优先。暂停走已有取消流程，保留文件与后台进程，不再请求模型收尾。
- **W09 后台任务**　仅处理当前会话的单个后台 Bash 任务，且请求未指定超时。连续两次观察到相同任务和相同游标后，订阅输出或退出事件。本地按 2、5、10、20、30 秒加抖动计时，静默期间不请求模型，受 `GROK_MAX_WAIT_BLOCK_MS` 限制。输出与退出相邻时，最多用约 250 毫秒合并同一任务已排队的完成通知。晚于该窗口的独立退出仍按原流程通知。显式超时、子代理、批量查询及无订阅能力的终端沿用旧行为。
- **W10 诊断内容**　只修改发给模型的工具文本。候选输入 4 KiB 至 1 MiB，精简后至少减少 512 字节。完整 `TEST-*.xml` 和 `junit.xml` 保留失败、错误用例 XML 及快照哈希，可指定 offset 和 limit 重读。构建日志仅去除识别出的下载进度、缓存任务等行，要求与当前会话及调用的已保存日志路径和大小一致。保留退出信息、中间错误和原文入口。无法解析、诊断过长、按范围读取、涉及图片、疑似凭据或要求原文时回退。原文意图用中英文关键词判断，重要的逐字审阅场景建议关闭精简。

## 复现

在仓库根目录运行以下 PowerShell 命令。回放使用临时目录、本地模型模拟服务与合成数据。后台测试会运行短时睡眠，构建日志测试只读临时样例。

```powershell
cargo test --offline --locked -p xai-grok-sampler --lib
cargo test --offline --locked -p xai-grok-tools --lib -- grok_build::diagnostic:: progress task_output search_replace
cargo test --offline --locked -p xai-grok-shell-terminal --lib -- adapter exit_watcher output_recorder
cargo build --offline --locked -p xai-grok-pager-bin --bin xai-grok-pager
$test = 'crates/codegen/xai-grok-shell/tests/token_controls_acp.py'
$cli = 'target/debug/xai-grok-pager.exe'
python $test $cli
python $test $cli --governance
python $test $cli --budget
python $test $cli --poll
python $test $cli --cancel-poll
python $test $cli --build-log
```

## 验收边界

模拟时钟覆盖静默 10 分钟，真实 CLI 回放使用短任务。700 个新页面和预算档位使用单元测试。真实用户的长时间重连、授权切换、各渠道缓存计费以及多任务在重启后的行为仍需灰度核对。本次不涉及桌面预算面板、历史消息重排与诊断包脱敏。

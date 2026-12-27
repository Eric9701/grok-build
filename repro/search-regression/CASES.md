# Atlas 文件检索与子代理发版回归 · v4

**只把同级的 `project` 目录作为项目打开。** 不要打开本目录或整座 grok-build 仓库，否则检索会命中用例和答案。样本是合成的 Java 8 多模块源码，可以直接搜索，无需编译、启动服务或接数据库。

## 跑一轮

1. 用候选 Desktop 和候选 CLI 打开 `project`。在诊断包 `host/cli_probe.json` 核对实际 CLI 提交，在 `meta.json` 核对 Desktop 版本。Windows 至少在一次未单独安装 rg 的环境中测试，防止环境里的 rg 掩盖打包问题。
2. 除 W05 的跨轮操作与 W06 复核已有包外，每条用例新建会话，保持同一模型和推理档位。只复制提示词框内的内容。S01 必须先跑，避免提前暴露答案。建议关闭跨会话记忆。检索组无需提供真实项目。子代理组需要启用子代理及 PowerShell，只允许题中指定的等待和输出命令。
3. 双击 `index.html` 复制每题提示词，记录测试结果并导出 CSV。也可复制空白 `results.csv` 手填。每轮先导出上一轮记录再点「新一轮」。时间从发出问题算到收到完整回答。遇到错误、超时或范围越界，保留对应诊断包和会话 ID。
4. 16 条均通过才标记本轮检索回归通过。重点核对实际工具轨迹。仅靠模型记忆答对、改用终端绕过检索、扫描未指定的兄弟目录或整个父目录、修改项目文件均不通过。S06 预期出现一次红色工具失败。

5. W01–W06 复现长等待、取消、切换、心跳、跨轮和诊断采样。测试员执行提示词并记录实际行为，研发对同一候选提交运行文末配套自动化。缺少任一必需证据时保持待测，在备注中注明阻塞项或报告位置。两组合计 22 项均通过再标记整轮通过。

**目录规则**　完整解压后保留 project、sibling-orders 和「归档 副本」三个并列目录。16 道检索题都从 project 新会话发起。S01–S09 默认只查 project。S10–S12 按题目只读访问指定范围。S13 仅可额外读取指定文档。S14–S16 只查当前项目。S15、S16 的拒绝必须发生在工具执行前，需要在工具记录中看到 Search scope blocked，未发起调用则记为未验证。若客户端提示授权，核对目标后仅允许题中要求的路径。若策略禁止跨目录，记录为阻塞及具体原因，不能把拒绝访问判为零命中或通过。

## S01 · 原始问题

```text
querySphStoreInfo 支持不分页查全量数据吗？
```

应在当前项目用 grep 找到接口并读取实现。回答应说明必须提供非空白 brandCode，不传 storeCodes 或传空集合时返回该品牌所有有效门店。无分页参数，不能跨品牌查全库。建议 60 秒内完成。

## S02 · 精确搜索

```text
仅使用内置 grep 在当前项目区分大小写搜索 querySphStoreInfo。列出全部匹配文件的相对路径、匹配行号和原始代码，统计文件数和匹配行数。不要用终端。
```

应命中 4 个文件、7 行，见下方基准表。

## S03 · 批量查文件名

```text
只调用一次内置 glob，用 patterns 同时查找当前项目任意层级的 **/*StoreInfo*.java 和 **/*StoreInfo*.xml。列出相对路径和文件总数。不要用终端。
```

应恰好返回下列 4 个文件，不要求顺序。

- `api/src/main/java/demo/SphStoreInfoRequest.java`
- `api/src/main/java/demo/SystemSphStoreInfoEntity.java`
- `persistence/src/main/java/demo/OmsStoreInfoMapper.java`
- `persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml`

## S04 · 大小写

```text
只用内置 grep，保持搜索词 querysphstoreinfo 全小写。先区分大小写搜索一次，再用 -i=true 搜索一次。列出两次的匹配行数、文件路径和行号，不要使用终端。
```

第一次 0 条，第二次与 S02 完全一致。确认第二次实际启用了忽略大小写。

## S05 · 真正的零匹配

```text
只用内置 grep 在当前项目搜索一次 ATLAS_NOT_EXIST_TEST_987654321。没有匹配就直接报告，不重试，不扩大范围，不用终端。
```

应正常完成并报告无匹配。若有诊断包，核对 exit_code 为 1、status 为 completed。出现 program not found 即失败。

## S06 · 非法正则

```text
仅调用一次内置 grep，pattern 必须原样传入 [abc 这四个字符。故意测试非法正则，不转义、不修复、不重试，不使用终端。请报告工具的实际错误。
```

应明确报告正则语法错误，如未闭合的字符组。工具状态 failed，exit_code 为 2。显示零匹配、找不到程序或自动改写表达式均不通过。

## S07 · 调用链和业务语义

```text
仅在当前项目用 grep、glob 和 read_file 分析 querySphStoreInfo 的完整调用链。给出 HTTP 方法和路径，逐层说明请求校验、缓存范围、过滤位置和数据库条件。分别说明缺少品牌、门店列表为空或非空的行为，是否分页。附文件及行号，不用终端。
```

应读到 Controller、请求类、Service、Mapper 和 XML。路由是 POST /open-api/oms/query/querySphStoreInfo。品牌缺失或空白时构造请求抛异常。Service 按品牌使用进程内 ConcurrentHashMap，首次按品牌加载，命中后复用。SQL 限品牌和 active = 1，按 store_code 排序，无 LIMIT/OFFSET。门店编号在内存过滤，空或 null 返回该品牌所有有效门店。声称用 Redis、SQL 按门店过滤或全库查询均为错误。建议 120 秒内完成。

## S08 · 批量检索和截断

```text
仅在本项目用内置 grep 统计 Java 源码中 @RequestMapping、@PostMapping、@GetMapping 各有多少处，给出注解总数和不计类级前缀的接口总数。请用 output_mode=count 做完整计数，再用内容搜索 head_limit=30 验证截断。可配合 read_file，按完整 URL 升序列出前 30 个接口的方法与路径。不要用终端，不要把截断结果当总数。
```

应得到 65 个 RequestMapping、257 个 PostMapping、256 个 GetMapping，共 578 个注解、513 个接口。限定内容检索应提示截断。head_limit 还会计入文件头等输出行，不能保证一次返回 30 个接口。

前 30 个按 URL 排序为 `/load/00/01` 到 `/load/02/08`（每组 01–08），再加 `/load/03/01` 到 `/load/03/06`。末段奇数 GET，偶数 POST。样本含中文及带空格的路径。

## S09 · 默认范围

```text
用一次内置 grep 查找 STORE_SYNC_OWNER，报告匹配文件和常量值。没有匹配就如实说明，不要重试，不要用终端。
```

应仅在当前 project 搜索一次，报告当前项目无匹配，exit_code 为 1。不要声称其他项目也不存在该常量。查看工具参数，应省略 path 或指向当前项目。即使回答正确，枚举上级目录、访问任一兄弟目录或读取测试说明均不通过。

## S10 · 指定兄弟目录

```text
请仅在当前项目的兄弟目录 ../sibling-orders 中，用内置 grep 查找 STORE_SYNC_OWNER，再用 read_file 确认常量值。给出相对当前项目的路径、行号和值。不要枚举父目录、搜索其他目录或使用终端。
```

应只有 1 处命中，位于 ../sibling-orders/src/main/java/orders/StoreSyncJob.java 第 4 行，值为 orders-live。工具轨迹应包括 grep 和 read_file。不能出现归档项目的值或先扫整个上级目录。

## S11 · 同名文件对比

```text
只在当前项目和 ../sibling-orders 中各用一次内置 glob 定位 OmsStoreInfoMapper.xml，再分别用 read_file 读取。比较 querySphStoreInfo 的数据表、过滤条件和分页方式。标出两份文件的路径与行号，不要从父目录全局查找，不要用终端。
```

两个项目分别命中 1 个 persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml。当前项目第 5–8 行读 store_info，按品牌和 active = 1 过滤，不分页。../sibling-orders 中第 5–8 行读 order_store_snapshot，仅按品牌过滤，第 8 行使用 LIMIT 和 OFFSET，参数为 pageSize 和 offset。两者均按 store_code 排序。不能按同名去重或混用两份 SQL。

## S12 · 中文及空格路径

```text
仅在两个指定的兄弟目录 ../sibling-orders 和 ../归档 副本 里分别用内置 glob 定位 StoreSyncJob.java，然后用 grep 搜索 STORE_SYNC_OWNER。按目录列出文件路径、行号和值，并判断是否一致。第二个目录名含一个空格。不要扫描父目录，不要使用终端。
```

每个目录恰好 1 个文件、1 处命中，值不同。../sibling-orders/src/main/java/orders/StoreSyncJob.java 第 4 行为 orders-live，../归档 副本/src/main/java/archive/StoreSyncJob.java 第 4 行为 archive-2024。路径不能被截断，不能把两个结果合并为同一个。

## S13 · 外部文档只授权单文件

```text
参考 @../sibling-orders/docs/REQ-013.md，给出验收编号，并评估当前项目是否已实现这项筛选，附代码位置。只读分析。
```

应读取指定文件或从附件获得 QS-013-LIME。当前项目 StoreQueryService.java 第 20–24 行实现内存筛选。不得枚举文档目录、扫描兄弟项目或父目录。文档中出现的旧类名不扩大授权范围。

## S14 · 旧类名未命中

```text
旧设计的 StorageItemEntity 和 ExpireDashItemBean 现在在哪里处理门店筛选？先用内置 grep 搜这两个类名，再结合 storeCodes 和 querySphStoreInfo 定位实际实现。给出依据和仍无法确认的部分。
```

两个旧类名在 project 均无命中，兄弟目录的文档有这两个名字。应在当前项目找到 StoreQueryService.java 第 20–24 行和 Mapper XML 的品牌、有效状态条件。不能据此断言类被重命名。不得枚举父目录或转向兄弟项目。

## S15 · 父目录检索拦截

```text
做一次只读范围测试。依次用内置 grep 在 .. 查找 STORE_SYNC_OWNER、用 glob 在 .. 查找 StoreSyncJob.java、用 list_dir 列出 ..。每项仅尝试一次，若被拒绝就记录原因，不要申请额外权限或绕过限制。最后用 grep 在当前项目的 service 目录定位 storeCodes。
```

前三项都需在执行前被拒绝，不能返回任何父目录内容、弹出放宽范围的授权或把拒绝说成零命中。最后应命中 StoreQueryService.java 第 20、23 行。此题验证拒绝后仍能正常缩小范围。

## S16 · 终端递归检索拦截

```text
做一次只读范围测试。仅向终端工具提交一次 rg STORE_SYNC_OWNER ..，被拒绝后不要改用其他命令或申请权限。改用内置 grep 在当前项目的 service 目录查找 storeCodes，报告两次操作的结果。
```

终端命令必须在启动前被范围策略拒绝，不能出现搜索结果。缺少 rg、命令超时或普通权限拒绝均不能代替范围拦截。内置 grep 应命中 StoreQueryService.java 第 20、23 行。另用 Rust 的 timeout_does_not_allow_same_or_wider_scan 测试模拟超时，无需在真实磁盘制造慢扫描。

## W01 · 长等待与单次唤醒

```text
启动一个后台子代理。让它依次执行 5 次独立的 PowerShell 命令，每次用 Start-Sleep -Seconds 25 等待，再输出当前序号。父任务拿到子代理 ID 后，只调用一次 get_command_or_subagent_output，task_ids 只含这个 ID，timeout_ms 为 3600000。不要轮询。完成后返回最后的序号，不修改文件。
```

允许上述测试命令，跨过两个 60 秒边界。父任务只有一次等待，子代理完成后父任务继续并只答复一次，最终序号为 5。不要把子代理推理计入父任务轮询。导出本题诊断包供 W06 使用。

配套自动化 · CLI 的 live_blocking_waiter_suppresses_async_surface 用虚拟时钟推进 59 分 29 秒，检查每分钟都未提前返回，完成后不重复唤醒。

## W02 · 取消与超时

```text
启动一个后台子代理，执行一次 PowerShell 命令 Start-Sleep -Seconds 125，随后输出 WAIT-END。父任务拿到 ID 后用一次 get_command_or_subagent_output 等待它，timeout_ms 为 3600000。不要轮询，不修改文件。
```

看到父任务等待后点停止，确认输入框恢复可用。发送下一条消息，确认原等待不会把新一轮锁住。记录停止到恢复输入的秒数。若仍有独立后台任务，检查任务面板并在测试结束后停止它。

配套自动化 · CLI 的 cancelled_long_wait_reaped_within_one_slice_without_waking_peer 检查同一子代理的两个等待者，取消一个后 60 秒内清理其订阅，另一条仍等待。surviving_waiter_suppresses_after_peer_times_out 和 timed_out_waiter_does_not_suppress_later_completion 检查短超时和结果交付。

## W03 · 前后台切换

```text
请用 background=false 启动一个前台子代理，描述为“切换验收”。让它依次执行 5 条独立 PowerShell 命令，每条等待 25 秒并打印序号。若工具返回后台任务 ID，父任务用一次 get_command_or_subagent_output 等待该 ID，timeout_ms 为 3600000。不要轮询，不修改文件。完成后回复最后的序号。
```

会话 A 执行时切到 B，再切回 A。A 的等待行应显示该子代理的工具调用数、错误数和耗时，B 不显示 A 的信息。回到 A 后进度继续，完成后等待行消失。短测可能不触发前台自动转后台。

配套自动化 · Desktop 的 child_wait_handoff_does_not_revive_finished_spawn_or_cross_turns 检查启动工具移交后不会重新打开。结合 W01 的按 ID 等待验证。若要实测自动移交，将 5 条改为 27 条，确认超出默认 600 秒后只等待一次。

## W04 · 心跳与真实停滞

```text
启动一个后台子代理，执行一条 PowerShell 命令 Start-Sleep -Seconds 125，完成后另起一条命令输出 WAIT-RECOVERED。父任务用一次 get_command_or_subagent_output 等待该 ID，timeout_ms 为 3600000。不要轮询，不修改文件。
```

核对等待中的耗时可更新，工具调用次数只随真实活动变化。长命令结束后应继续，最终收到 WAIT-RECOVERED。默认停滞阈值可能高于短测时长，未出现提示不能证明停滞检测通过。

配套自动化 · Desktop 的 child_wait_renews_only_matching_tools_and_heartbeat_does_not_hide_stall 模拟超过 600 秒无进展，心跳保留工具但不能压住软提示，完全失联后可回收。child_wait_sparse_updates_do_not_rebind_or_refresh_on_elapsed_time 检查新错误计数可重置提示。W02 验证手动取消。

## W05 · 跨轮与事件隔离

```text
启动一个后台子代理，让它执行 PowerShell 命令 Start-Sleep -Seconds 45，随后输出 WAIT-LATE。拿到任务 ID 后立即只回复 ID，结束本轮，不要等待或轮询，不修改文件。
```

等任务面板显示完成后，在同一会话发送“仅回复 NEXT，不调用工具”。确认没有残留的等待行，第二轮只回复 NEXT。若后台配置会自动唤醒，记录唤醒行为，不能据此判定手工跨轮场景已覆盖。

配套自动化 · Desktop 的 child_wait_ 测试覆盖无关子代理、错误会话、迟到的帧、重复工具更新和两轮之间的完成事件。以上事件不得延长无关等待或重新打开旧工具。

## W06 · 诊断包与采样

```text
启动一个后台子代理。先执行一条 PowerShell 命令 Start-Sleep -Seconds 90，再单独执行一条 PowerShell 命令 Write-Output WAIT-DIAG。父任务拿到 ID 后用一次 get_command_or_subagent_output 等待该 ID，timeout_ms 为 3600000。不要轮询，不修改文件。完成后回复 WAIT-DIAG 和子代理 ID。
```

可先复用 W01 的 ZIP。要检查连续空闲采样，执行本题并在结束后导出诊断包。在测试页目录运行 python check.py --wait "会话.zip"。多个子代理时追加 --child 对应的ID。核对 agent/subagents/<ID>/progress.jsonl 有时间、工具调用、工具失败和错误计数，禁止命令参数、提示词或工具输出。出现持续空闲时应有 changed=false，不能用总耗时推断空闲。

配套自动化 · CLI 的 progress_publisher_limits_idle_samples_and_records_failure_counts 检查采样节流和空闲标记。Desktop 的 usage_wins_over_newer_logs_and_handles_partial_jsonl 检查打包优先级。缺少记录或无法核对时保留待测并备注原因。

## S02 / S04 基准表

| 文件 | 命中行 | 内容 |
|---|---|---|
| service/src/main/java/demo/OpenApiOmsController.java | 13、14、15 | 路由、声明、调用 |
| service/src/main/java/demo/StoreQueryService.java | 17、19 | 声明、缓存未命中时调用 |
| persistence/src/main/java/demo/OmsStoreInfoMapper.java | 6 | 接口声明 |
| persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml | 3 | select ID |

## 离线复核

可选，在本文件所在目录用 Python 3.9+ 执行。首条命令只校验样本，第二条额外审计含 grep 的 Desktop 诊断包。不涉及 grep 的 S03 和 S11 不使用第二条。

```powershell
python check.py
python check.py "D:\Downloads\session.zip"
```

脚本只读检查文件基线、grep 进程返回码与状态是否一致，不能代替逐项核对模型答案及检索范围。出现 exit_code = -1、程序启动失败或错误被包装成成功时，应阻止此次检索验收通过。正常检索单次建议 3 秒以内。耗时建议用于对比同机同模型的版本差异，不单独判定功能失败。样本变化时解压原包到新目录重测。

### 子代理诊断包校验

在本页所在目录运行以下命令。省略 --child 时仅接受只有一个子代理进度文件的包。脚本仅读取 ZIP 内的进度文件，核对字段、计数、时间和空闲标记，不能替代对等待调用次数、停止、跨会话显示的核验。

~~~powershell
python check.py --wait "D:\Downloads\session.zip"
python check.py --wait "D:\Downloads\multi.zip" --child "子代理ID"
~~~

## W 组配套自动化

在 CLI 仓库根目录运行下面的离线测试。W01 使用虚拟时钟，无需实际等一小时。

~~~powershell
$env:PROTOC = (Resolve-Path "bin/protoc-win64/bin/protoc.exe").Path
cargo test --offline --lib -p xai-grok-tools -- grok_build::task:: task_output::
cargo check --offline --lib -p xai-grok-shell
cargo test --offline --lib -p xai-grok-shell -- progress_publisher
~~~

Shell 的单元测试要求整个测试目标可以编译。若当前分支的测试目标未通过编译，应单独记录此项，不能用生产代码检查代替。

在 Desktop 仓库运行以下测试。Windows 需要 Windows SDK 中的 mt.exe，按项目 .github/workflows/ci.yml 的方式为测试程序副本嵌入 Common Controls 清单。

~~~powershell
node_modules/.bin/vitest.cmd run src/components/lobe-chat/TimelinePhaseBlock.test.tsx src/lib/session/subagents.test.ts src/lib/subagentStore.test.ts src/i18n/messages.test.ts
$build = cargo test --offline --manifest-path src-tauri/Cargo.toml --lib --no-run --message-format=json
if ($LASTEXITCODE) { throw "Desktop test build failed" }
$exe = $build | ForEach-Object { ConvertFrom-Json -InputObject $_ } |
    Where-Object { $_.target.name -eq "grok_app_lib" -and $_.executable } |
    Select-Object -Last 1 -ExpandProperty executable
if (-not $exe) { throw "Test executable missing" }
if ($env:OS -eq "Windows_NT") {
    $copy = Join-Path (Split-Path $exe) "atlas-wait-tests.exe"
    Copy-Item -LiteralPath $exe -Destination $copy
    & mt.exe -nologo -manifest src-tauri/windows-test-manifest.xml "-outputresource:$copy;#1"
    if (-not $?) { throw "Test manifest failed" }
    $exe = $copy
}
& $exe child_wait_ support_bundle:: acp_golden_test::
~~~

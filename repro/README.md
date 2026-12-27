# 可复现用例

[Atlas 发版回归 S01–S16、W01–W06](search-regression/README.md) 包含独立测试项目生成器、文件检索与子代理等待测试页、CSV 记录和诊断包校验。

以下两个历史用例在仓库根目录执行，先设置 `PROTOC`（Windows）：

```powershell
$env:PROTOC = (Resolve-Path "bin/protoc-win64/bin/protoc.exe").Path
```

## Case 1：T-27 Windows 终端把会话 blocking 池占满

```powershell
cargo run -p xai-grok-tools --example repro_t27_windows_blocking_pool
```

只在 Windows 上跑。池子故意设成 4，方便在几秒内看完。

- 前半段用修复前的读法：对 4 个仍开着的管道做 `timeout` + `AsyncRead`。取消 Future 后，底层 `ReadFile` 线程不回来，接下来的 `spawn_blocking` 在 800ms 内没有结果。打印「已复现」。
- 后半段走现在的 `LocalTerminalBackend`：同时挂 8 个 `ping`。`spawn_blocking` 和 `tokio::fs` 都应在 800ms 内完成。打印「未再卡死」。

退出码 0 表示两段都符合上面的预期。

## Case 2：T-30 `search_replace` 与中文全角标点

```powershell
cargo run -p xai-grok-tools --example repro_t30_search_replace_fullwidth
```

样本是一行带 `（）：！！，` 的中文说明，模型侧改成了半角。

- 关闭归一化回退：精确匹配失败，错误里有 `Nearest match: line 2`。
- 默认开启回退：同一处只差标点时替换成功，并标 `unicode_normalized`。
- 后半句换成另一句话：文件不被改，错误里有 `Nearest match: line 3`。

退出码 0 表示三段都符合预期。

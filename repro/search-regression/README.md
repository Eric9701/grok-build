# Atlas 文件检索与子代理发版回归

保留故障会话 `8390e5bc` 的检索形态，使用独立的合成 Java/XML 代码，不依赖业务仓库。当前基线为 **search-v4**。主项目保留 v1 的 71 个文件。新增同级的 sibling-orders 和「归档 副本」目录，分别用于指定范围、同名文件和含空格路径测试。S13–S16 复现 7226d407 涉及的外部文档、旧类名、父目录检索和终端递归检索问题。W01–W06 覆盖子代理等待、取消、会话切换、停滞判断、跨轮隔离和进度采样。22 条提示词和验收标准统一维护在 [CASES.md](CASES.md)。

### 生成独立项目

从 grok-build 根目录运行，使用 Python 3.9+ 标准库，无需联网。选择一个不存在的项目外目录，生成器拒绝覆盖已有目录。

```powershell
python repro/search-regression/build.py E:\work\atlas-search-regression
```

- 双击输出目录的 `index.html`，在 Atlas 中只打开 `project`。检索组每题单独开会话。子代理组按各题要求操作并核对配套自动化结果。发布前导出 CSV 附到本次测试记录。每个新候选版本先开始新一轮。
- 分发 `atlas-search-v4.zip` 即可。测试者解压后可直接使用，手工操作只需候选版，W 组测试命令使用 PowerShell，脚本校验需要 Python。测试页只在浏览器本地暂存，换设备前导出 CSV。
- 可选加 `--java` 在临时目录用 JDK 8+ 编译、验证品牌校验、列表过滤与缓存。SQL 与 HTTP 路由仅作检索样本，不需要数据库或 Web 服务。
- 生成器读取 `fixture/` 并补齐 64 个批量 Controller，规范换行后核对 `v1.sha256`。样本升级请另建基线并保留 v1，避免旧报告失去可比性。
- 用 `python E:\work\atlas-search-regression\check.py` 确认用例数据未变化。可追加带 grep 的 Desktop 诊断 ZIP 路径，检查启动失败、负退出码被标记成功等异常。

使用 `python repro/search-regression/test_regression.py` 可离线核对测试页、CSV、分发包及模拟诊断包的通过和失败路径。

### 本地原生工具预检

从 grok-build 根目录运行以下命令。开发构建需本机有 rg。此步骤直接调用源码中的 GrepTool、GlobTool、ReadFileTool，覆盖精确、单文件、大小写、空结果、非法正则、调用链关键文件、批量统计、截断和显式指定兄弟目录的搜索。S09–S12 从 project 中发起，保留两个兄弟目录的相对位置，核对每次工具调用的实际范围。失败时返回非零。不会调用模型。

```powershell
$env:PROTOC = (Resolve-Path "bin/protoc-win64/bin/protoc.exe").Path
cargo test -p xai-grok-workspace --lib -- search_scope::
cargo run -p xai-grok-tools --example repro_search_release -- E:\work\atlas-search-regression\project
```

### 发布验收

Rust 单测直接模拟 grep 超时，验证同一轮禁止同级重试及向上扩搜，允许缩小范围。原生工具示例直接调用工具，不经过会话权限检查。S15 和 S16 需要核对候选版真实工具记录。原生预检不会验证候选包是否包含 rg、模型选用工具或 Desktop 错误状态。发版前须使用候选二进制在目标环境跑完 [S01–S16](CASES.md)，尤其保留一轮无系统 rg 的 Windows 测试。核对程序版本和提交，记录结果、会话 ID 及耗时。S06 以正确上报非法正则为通过。检索组的 16 条与子代理组的 6 条分别计分。

### 子代理等待验收

在 index.html 选择「子代理等待」。用 W01 验证父任务单次等待，W02 验证取消，W03–W05 核对跨会话状态及心跳，W06 复核进度文件。运行 python check.py --wait "会话.zip" 可检查采样格式，多子代理包使用 --child 指定 ID。完整命令、虚拟时钟与事件注入测试见 [CASES.md](CASES.md)。未验证的项目保持待测，22 项全部通过后再标记整轮通过。

# Atlas 插件发布手册

本手册说明如何向企业 Atlas Marketplace（`services/atlas-plugins`，GitLab 远端 `https://gitlab.imyai.cn/zhangyufeng/atlas-plugins.git`）发布与更新插件，以及如何联动 `atlas-server` 托管插件所需的跨平台原生二进制（以 `open-code-review` 的 `ocr` 为例）。

相关文档：
- CLI / 桌面端发布：[services/atlas-server/docs/CLI-发布.md](../services/atlas-server/docs/CLI-发布.md)、[Desktop-发布.md](../services/atlas-server/docs/Desktop-发布.md)
- 第三方工具二进制托管：[services/atlas-server/docs/Tools-发布.md](../services/atlas-server/docs/Tools-发布.md)
- 客户端安装与使用：[atlas-runtime-安装手册.md](./atlas-runtime-安装手册.md)

---

## 1. 仓库与插件清单

`services/atlas-plugins` 是嵌套在 monorepo 中的独立发布 Git 仓（其 `.git` 已在根 `.gitignore` 忽略），对外作为一个 Atlas Marketplace 索引发布。

| 插件 | 路径 | 职责 | 是否依赖原生二进制 |
|---|---|---|---|
| `atlas-sdd` | `plugins/atlas-sdd` | SDD 角色 Agent、企业 `spec/` 基线、`sdd-workflow` skill | 否 |
| `atlas-skills` | `plugins/atlas-skills` | `ask-atlas` Main Flow 工程技能（源在 `services/skills/engineering`） | 否 |
| `open-code-review` | `plugins/open-code-review` | Alibaba Open Code Review（Delegation 模式 `/open-code-review-delegate`，复用 Atlas 宿主模型） | 是（按 OS 按需下载 `ocr`） |

> **禁止提交二进制进 `services/atlas-plugins`**：Atlas 插件安装本质上是目录快照拷贝，不包含 `post_install` 钩子。原生二进制应通过 `atlas-server` 的 `/atlas/tools/{tool}/{version}/{name}` 托管，并由插件自带的跨平台脚本首次调用时惰性下载至 `${GROK_PLUGIN_DATA}/bin/`。

---

## 2. 发布前置检查

每次发布前建议确认：

1. **本机 Git 非交互可用**：对 `https://gitlab.imyai.cn/zhangyufeng/atlas-plugins.git`（或 SSH 远端）可直接 `git push`。
2. **清单格式校验通过**：
   ```powershell
   atlas plugin validate services/atlas-plugins/plugins/<plugin-name>
   ```
3. **版本已递增**：更新目标插件 `plugins/<plugin-name>/plugin.json` 的 `version`（`publish-push` 脚本会自动将已有插件的新版本号同步写入 `.grok-plugin/marketplace.json`）。
4. **首次新增插件须手动登记索引**：`publish-push` 只同步已存在条目的 `version`，新增插件时必须先在 `services/atlas-plugins/.grok-plugin/marketplace.json` 的 `plugins` 数组中补充该插件条目。

---

## 3. 各插件发布步骤

### 3.1 发布 / 更新 `open-code-review`（含跨平台二进制托管）

升级或首次上线 `open-code-review` 时，遵循 **「先同步内网二进制 → 再推插件仓 → 客户端安装/更新」** 的顺序，避免客户端先拿到新版 `ocr-version.txt` 时内网还未就绪。

#### 步骤 1：部署 `atlas-server` 并同步多平台 `ocr` 二进制

1. 若当前线上 `atlas-server` 尚未包含 `/atlas/tools/{tool}/{version}/{name}` 路由，先编译并部署最新 `atlas-server`：
   ```powershell
   # Windows（PowerShell）
   cd services\atlas-server
   $env:CGO_ENABLED="0"; go build -o atlas-server.exe ./cmd/server
   ```
   ```bash
   # Linux
   cd services/atlas-server
   ./scripts/build-linux.sh
   ```
2. 在部署 `atlas-server` 的机器上同步指定版本的 6 平台 `ocr` 二进制与 `sha256sum.txt`（默认落盘到 `services/atlas-server/releases/tools/ocr/<version>/`，无需重启 `atlas-server`）：
   ```powershell
   # Windows：直连 GitHub Releases
   cd services\atlas-server
   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3

   # 如需通过镜像加速
   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -Mirror <mirror-domain>

   # 离线部署机：先在外网机下载 6 平台产物与 sha256sum.txt 到目录，再本地校验导入
   .\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -SourceDir D:\offline\ocr-v1.14.3
   ```
   ```bash
   # Linux / macOS
   cd services/atlas-server
   chmod +x scripts/sync-ocr-binaries.sh
   ./scripts/sync-ocr-binaries.sh --version v1.14.3
   # 离线导入：./scripts/sync-ocr-binaries.sh --version v1.14.3 --source-dir /data/offline/ocr-v1.14.3
   ```
3. 冒烟检查内网托管接口返回 `200`：
   ```powershell
   Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/sha256sum.txt
   Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/opencodereview-windows-amd64.exe
   ```
   ```bash
   curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/sha256sum.txt
   curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/opencodereview-linux-amd64
   ```

#### 步骤 2：更新插件版本并校验

1. 如升级了上游 `ocr` 版本，更新 `services/atlas-plugins/plugins/open-code-review/scripts/ocr-version.txt`（保持与步骤 1 同步的版本一致）。
2. 递增 `services/atlas-plugins/plugins/open-code-review/plugin.json` 的 `version`。
3. 本地校验插件清单：
   ```powershell
   atlas plugin validate services/atlas-plugins/plugins/open-code-review
   ```

#### 步骤 3：推送插件仓到 GitLab

```powershell
# Windows（PowerShell）
cd services\atlas-plugins
.\scripts\publish-push.ps1 -Message "Release open-code-review 0.1.0"
# 预演不推送：.\scripts\publish-push.ps1 -DryRun
```

```bash
# Linux / macOS
cd services/atlas-plugins
chmod +x scripts/publish-push.sh
./scripts/publish-push.sh "Release open-code-review 0.1.0"
# 预演不推送：DRY_RUN=1 ./scripts/publish-push.sh
```

---

### 3.2 发布 / 更新 `atlas-sdd`

1. 修改 `services/atlas-plugins/plugins/atlas-sdd/`（`agents/`、`spec/`、`skills/`、`commands/`）。
2. 递增 `services/atlas-plugins/plugins/atlas-sdd/plugin.json` 的 `version`。
3. 运行 `atlas plugin validate services/atlas-plugins/plugins/atlas-sdd`。
4. 在 `services/atlas-plugins` 下执行 `.\scripts\publish-push.ps1 -Message "Bump atlas-sdd to <ver>"`（或 `.sh`）。

---

### 3.3 发布 / 更新 `atlas-skills`

1. 在 monorepo 的 `services/skills/engineering/` 中完成技能修改。
2. 同步工程技能到插件目录：
   ```powershell
   cd services\atlas-plugins
   .\scripts\sync-atlas-skills.ps1
   # Linux / macOS: ./scripts/sync-atlas-skills.sh
   ```
3. 递增 `services/atlas-plugins/plugins/atlas-skills/plugin.json` 的 `version`。
4. 运行 `atlas plugin validate services/atlas-plugins/plugins/atlas-skills`。
5. 执行 `.\scripts\publish-push.ps1 -Message "Bump atlas-skills to <ver>"`（或 `.sh`）。

---

## 4. 客户端安装、启用与更新

### 4.1 首次添加 Marketplace（如尚未添加）

```bash
atlas plugin marketplace add https://gitlab.imyai.cn/zhangyufeng/atlas-plugins.git
# 或使用 SSH：
# atlas plugin marketplace add git@gitlab.imyai.cn:zhangyufeng/atlas-plugins.git
```

### 4.2 安装并启用插件

> **注意**：通过 marketplace 安装的插件默认处于 **disabled** 状态，必须执行 `enable`（或在 TUI `/plugins` 中按 `Space` 启用）后，其 Skill 才会进入斜杠列表。

```bash
atlas plugin marketplace update
atlas plugin install open-code-review --trust
atlas plugin enable open-code-review
```

验证安装结果：
```bash
atlas plugin list
atlas plugin details open-code-review
```
新开会话或在 `/plugins` 中按 `r` 重载后，即可在斜杠列表中使用 `/open-code-review-delegate`。

### 4.3 升级已有插件

```bash
atlas plugin marketplace update
atlas plugin update atlas-sdd
atlas plugin update atlas-skills
atlas plugin update open-code-review
```

检查实际生效版本时，以 `~/.atlas/installed-plugins/registry.json` 或 `atlas plugin list` 为准。

### 4.4 卸载与清理

```bash
atlas plugin uninstall open-code-review --confirm
```
卸载时 Atlas 会自动删除 `~/.atlas/plugin-data/<plugin_id>/` 中缓存的 `ocr` 二进制（除非显式传入 `--keep-data`）。

---

## 5. `open-code-review` 运行时环境变量与排障

| 环境变量 | 说明 |
|---|---|
| `OCR_DOWNLOAD_BASE_URL` | 显式指定唯一下载基址（模板 `{base}/{version}/{asset}`），覆盖默认的“内网 → GitHub”回退链 |
| `OCR_GITHUB_MIRROR` | 指定 GitHub 回退镜像域名（如 `ghfast.top`） |
| `GROK_CLI_BASE_URL` | 推导内网 `atlas-server` 工具地址的来源（将末尾 `/cli` 替换为 `/tools/ocr`；未设置时读 `~/.atlas/config.toml` 的 `[endpoints].cli_update_base_url`，再默认 `http://10.218.220.237:22255/atlas/tools/ocr`） |
| `OCR_VERSION` | 临时覆盖插件 `scripts/ocr-version.txt` 锁定的 `ocr` 版本 |

常见问题：
- **斜杠菜单看不到 `/open-code-review-delegate`**：检查 `atlas plugin list` 是否已 `enable`，且安装时带有 `--trust`；在会话内 `/plugins` 按 `r` 或重开会话。
- **首次运行报下载失败**：先对内网 `/atlas/tools/ocr/<version>/sha256sum.txt` 执行 `HEAD` 验证；若部署机未同步且终端无法直连 GitHub，请先执行 §3.1 步骤 1 或设置 `OCR_GITHUB_MIRROR` / `OCR_DOWNLOAD_BASE_URL`。
- **提示 SHA-256 mismatch**：说明下载产物不完整或镜像内容被篡改，包装脚本已拒绝落盘；请在服务端重新执行 `sync-ocr-binaries`（必要时加 `-Force` / `--force`）覆盖干净文件。
- **提示 Git 参数或版本错误**：`ocr` 要求本机 **Git >= 2.41**，升级 Git 后重试。

---

## 6. 发布 Checklist

- [ ] 含原生二进制的插件已在 `atlas-server` 完成 `sync-*-binaries` 并确认 `HEAD` 返回 200
- [ ] `plugins/<name>/plugin.json` 版本号已递增；新增插件已在 `.grok-plugin/marketplace.json` 登记
- [ ] `atlas plugin validate services/atlas-plugins/plugins/<name>` 通过
- [ ] `services/atlas-plugins` 已运行 `publish-push.ps1` / `.sh` 推送到 GitLab
- [ ] 已在 `docs/changelog/atlas-plugin.md`（及涉及服务端时的 `docs/changelog/atlas-server.md`）文首补充变更记录
- [ ] 客户端 `atlas plugin marketplace update` + `install/update` + `enable` 冒烟通过

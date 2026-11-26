# 第三方工具二进制发布指南（Tools）

将插件依赖的跨平台第三方 CLI 二进制（例如 `alibaba/open-code-review` 的 `ocr`）静态托管在 **atlas-server**，供 Atlas 插件优先从内网下载，避免终端直连 GitHub Releases 不稳定或断网失败。

CLI 二进制发布见 [CLI-发布.md](./CLI-发布.md)，桌面端发布见 [Desktop-发布.md](./Desktop-发布.md)。

## 流程概览

```text
GitHub Releases / 离线包 → sync-ocr-binaries → releases/tools/{tool}/{version}/ → atlas-server 静态托管 → 插件按 OS 自动下载
```

## 目录布局

复用 `[data].releases_dir`（默认 `services/atlas-server/releases/`，已在 `.gitignore` 中忽略，**禁止提交二进制进 Git**）：

```text
releases/
  tools/
    ocr/
      v1.14.3/
        sha256sum.txt
        opencodereview-darwin-amd64
        opencodereview-darwin-arm64
        opencodereview-linux-amd64
        opencodereview-linux-arm64
        opencodereview-windows-amd64.exe
        opencodereview-windows-arm64.exe
```

## HTTP 接口

基址示例：`http://10.218.220.237:22255/atlas/tools`

| 方法 | 路径 | 说明 |
|------|------|------|
| GET / HEAD | `/atlas/tools/{tool}/{version}/sha256sum.txt` | 校验清单（`text/plain`，`Cache-Control: no-cache`） |
| GET / HEAD | `/atlas/tools/{tool}/{version}/{name}` | 对应平台二进制（`application/octet-stream`，版本不可变缓存） |

- `tool`、`version`、`name` 均只允许单段安全字符（`[A-Za-z0-9._-]+`，禁止 `..` 与路径分隔符）。
- 写入磁盘后立即生效，**无需重启 `atlas-server`**。

## 同步 `ocr` 二进制

在 `services/atlas-server` 目录下执行：

### Windows（PowerShell）

```powershell
# 同步默认锁定版本（v1.14.3）全部 6 平台产物
.\scripts\sync-ocr-binaries.ps1

# 指定版本或 GitHub 加速镜像
.\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -Mirror ghfast.top

# 离线环境：从已下载好的本地目录校验并导入
.\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -SourceDir D:\offline\ocr-v1.14.3

# 仅同步指定平台（例如仅 Windows + Linux x64）
.\scripts\sync-ocr-binaries.ps1 -Version v1.14.3 -Platforms windows-amd64,linux-amd64
```

### Linux / macOS（Bash）

```bash
chmod +x scripts/sync-ocr-binaries.sh
./scripts/sync-ocr-binaries.sh --version v1.14.3

# 使用镜像或离线目录
./scripts/sync-ocr-binaries.sh --version v1.14.3 --mirror ghfast.top
./scripts/sync-ocr-binaries.sh --version v1.14.3 --source-dir /data/offline/ocr-v1.14.3
```

脚本会逐一校验每个平台二进制的 SHA-256，最后原子写入 `sha256sum.txt`；已存在且哈希一致的文件会自动跳过，支持幂等重跑。

## 冒烟检查

```powershell
# PowerShell
Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/sha256sum.txt
Invoke-WebRequest -UseBasicParsing -Method Head http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/opencodereview-windows-amd64.exe
```

```bash
# Linux / macOS
curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/sha256sum.txt
curl -fsSI http://10.218.220.237:22255/atlas/tools/ocr/v1.14.3/opencodereview-linux-amd64
```

## 与 `open-code-review` 插件的配合

- 插件内置版本文件：`services/atlas-plugins/plugins/open-code-review/scripts/ocr-version.txt`。
- 升级 `ocr` 版本时，建议**先**在服务端运行 `sync-ocr-binaries` 把新版本推上内网，**再**更新插件的 `ocr-version.txt` 并发布插件新版本。
- 若服务端尚未同步某个版本或内网不可达，插件脚本会自动回退至 GitHub Releases（或 `OCR_GITHUB_MIRROR`）。

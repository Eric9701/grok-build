# AtlasBuddy Desktop 发布指南

把 AtlasBuddy 安装包发布到 **atlas-server**，供桌面端通过 `GET /desktop/{channel}/update.json` 自更新。不签名；完整性是脚本写入的 SHA-256 和文件大小。

CLI 二进制发布见 [CLI-发布.md](./CLI-发布.md)。

## 流程概览

```text
各平台安装包 → publish-desktop → releases/desktop/{channel}/ → atlas-server 静态托管 → 客户端自更新
```

| 步骤 | 动作 |
|------|------|
| 1 | 备好该版本的安装包。Windows 用 NSIS `*-setup.exe`；macOS 用已在 Mac 上打好的 `.app.tar.gz`，并另备 `.dmg` 作手动安装 |
| 2 | 在 `services/atlas-server/scripts` 下按平台各跑一次 `publish-desktop.ps1`。同一版本会合并进一份清单；换版本号会重新开始 |
| 3 | 确认 `GET /desktop/stable/update.json` 里该版本的平台都在 |
| 4 | 客户端把 CLI 镜像地址里的 `…/atlas/cli` 换成 `…/atlas/desktop/stable` |

同一版本可以分多次发。脚本先拷文件、算哈希，最后原子改名写入 `manifest.json`。拷到一半时，服务端会丢掉文件缺失或大小不符的平台，客户端看不到半成品。

## 目录布局

默认目录：`services/atlas-server/releases/desktop/{channel}/`（通道 `stable` / `alpha` / `enterprise`，默认 `stable`）。可用 `-ReleasesDir` 覆盖。

`releases/*` 已被 `.gitignore` 忽略，安装包不要提交进 git。

```text
releases/desktop/stable/
  manifest.json
  AtlasBuddy_0.2.46_x64-setup.exe
  AtlasBuddy_0.2.46_aarch64.app.tar.gz
  AtlasBuddy_0.2.46_aarch64.dmg
  AtlasBuddy_0.2.46_x64.app.tar.gz
  AtlasBuddy_0.2.46_x64.dmg
```

`manifest.json` 不对外提供。客户端读的是服务端按访问地址现算的 `update.json`。

## 发布命令

在 `services/atlas-server/scripts` 下执行。下面是 **0.2.46** 的实际命令；下次只改版本号和本机路径。三个命令可以按任意顺序跑，版本号必须相同。

```powershell
# Windows x64：NSIS 安装包同时是自动更新包和手动安装包，不必再传 -Installer
.\publish-desktop.ps1 -Version 0.2.58 -Platform windows-x86_64 `
  -Payload "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.58_x64-setup.exe"

# macOS Apple Silicon：自动更新用 .app.tar.gz，双击安装用 .dmg
.\publish-desktop.ps1 -Version 0.2.58 -Platform darwin-aarch64 `
  -Payload "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.58_aarch64.app.tar.gz" `
  -Installer "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.58_aarch64.dmg"

# macOS Intel：平台名是 darwin-x86_64，文件名里的架构是 x64
.\publish-desktop.ps1 -Version 0.2.58 -Platform darwin-x86_64 `
  -Payload "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.58_x64.app.tar.gz" `
  -Installer "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.58_x64.dmg"
```

成功时每条都会打印 `Published …`、`sha256`、`size`，以及 `Check: GET {public_base_url}/desktop/stable/update.json`。

可选：同一版本再发 Windows 绿色版（文件名须为 `*-portable.zip`）。

```powershell
.\publish-desktop.ps1 -Version 0.2.46 -Platform windows-x86_64-portable `
  -Payload "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.46_x64-portable.zip"
```

发到别的通道时加上 `-Channel alpha` 或 `-Channel enterprise`。发布说明和最低可用版本：

```powershell
.\publish-desktop.ps1 -Version 0.2.46 -Platform windows-x86_64 `
  -Payload "C:\Users\zyfg9\Downloads\AtlasBuddy_0.2.46_x64-setup.exe" `
  -Notes "修复粘贴" -MinSupported 0.2.40
```

在 Mac 上如果手里是 `.app` 目录而不是打好的压缩包，用 bash 脚本打包（保留可执行位和符号链接）。不要在 Windows 上自己 `tar` 一个 `.app`。

```bash
./scripts/publish-desktop.sh --version 0.2.46 --platform darwin-aarch64 \
  --payload path/to/AtlasBuddy.app \
  --installer path/to/AtlasBuddy_0.2.46_aarch64.dmg
```

已经打好的 `.app.tar.gz` 也可以交给 `publish-desktop.sh`，行为与 PowerShell 脚本相同。

## 参数

| 参数 | 必填 | 说明 |
|------|------|------|
| `-Version` | 是 | semver，如 `0.2.46` |
| `-Platform` | 是 | `windows-x86_64`、`windows-x86_64-portable`、`darwin-aarch64`、`darwin-x86_64` |
| `-Payload` | 是 | 自动更新包。Windows 为 `*-setup.exe` 或 `*-portable.zip`；macOS 为 `.app.tar.gz` |
| `-Installer` | macOS 建议传 | 手动下载用的安装包。Windows 省略时等于 `-Payload` |
| `-Channel` | 否 | `stable` / `alpha` / `enterprise`，默认 `stable` |
| `-Notes` | 否 | 写入清单的说明。省略时，同一版本沿用已有说明 |
| `-MinSupported` | 否 | 最低可用版本。省略时，同一版本沿用已有值 |
| `-ReleasesDir` | 否 | 默认脚本上一级的 `releases` |

文件名约束（脚本会拒绝不符合的文件）：

- 只含 `A–Z a–z 0–9 . _ -`，不能含 `..`
- 必须包含 `_版本号_`，例如 `_0.2.46_`，这样同一个 URL 的字节不会变
- Windows 安装版以 `-setup.exe` 结尾；绿色版以 `-portable.zip` 结尾
- macOS 自动更新包以 `.app.tar.gz` 结尾。`darwin-x86_64` 对应文件名里的 `x64`，`darwin-aarch64` 对应 `aarch64`

## HTTP 接口

基址：`http://10.218.220.237:22255/atlas/desktop`（与 `[server] public_base_url` + `/desktop` 一致）。下载链接按客户端实际访问的 Host 生成。

| 方法 | 路径 | 说明 |
|------|------|------|
| GET | `/atlas/desktop/{channel}/update.json` | 更新清单。`Cache-Control: no-store`。缺文件或大小不符的平台会被丢掉 |
| GET / HEAD | `/atlas/desktop/{channel}/<文件名>` | 安装包，支持 `Range`。`manifest.json` 返回 404 |

`update.json` 里每个平台有 `kind`、`url`、`sha256`、`size`。`kind` 为 `nsis`、`app_tar_gz` 或 `portable_zip`。`installers` 是手动安装包的绝对 URL。

冒烟检查：

```powershell
(Invoke-WebRequest -UseBasicParsing http://10.218.220.237:22255/atlas/desktop/stable/update.json).Content

Invoke-WebRequest -UseBasicParsing -Method Head `
  http://10.218.220.237:22255/atlas/desktop/stable/AtlasBuddy_0.2.46_x64-setup.exe
```

发布后立刻生效，一般不需要重启 `atlas-server.exe`。改过 `releases_dir` 才需要重启。

## 回滚

删掉或改回 `releases/desktop/stable/manifest.json` 里的 `version`。改回旧版本即停止推这个新版本；旧文件留在目录里，URL 仍可下载。

## 推荐 checklist

- [ ] 发布前用候选版本跑完[文件检索回归 S01–S16](../../../repro/search-regression/README.md)，保留版本、会话 ID 和 CSV 结果。Windows 覆盖无系统 rg 的环境。
- [ ] 三个文件名都含 `_版本号_`，且与 `-Version` 一致
- [ ] Windows：`*-setup.exe`
- [ ] macOS 两套：`.app.tar.gz` 加对应 `.dmg`，压缩包是在 macOS 上打的
- [ ] 三条 `publish-desktop.ps1` 都打印 `Published`
- [ ] `GET /desktop/stable/update.json` 的 `version` 正确，且 `windows-x86_64`、`darwin-aarch64`、`darwin-x86_64` 都在
- [ ] 安装包 URL 的 HEAD 为 200

## 常见问题

`Payload not found`**，路径在日志里被拆成两行**  
PowerShell 把一行命令折断后，引号里的路径不再完整。整条命令放在一行，或用反引号 ``` 在参数之间换行，不要在引号中间断开。

**macOS 报必须是** `.app.tar.gz`  
Windows 脚本不接受 `.app` 目录。先在 macOS 上用 `publish-desktop.sh` 打包，或把打好的 `.app.tar.gz` 拷到本机再发。

**文件名不含版本号**  
例如 `AtlasBuddy_x64-setup.exe` 会被拒绝。改名为 `AtlasBuddy_0.2.46_x64-setup.exe` 再发。

`update.json` **里少了一个平台**  
该平台文件不在通道目录，或大小和清单不一致。看 atlas-server 日志里的 `desktop: drop`。重新跑对应那一条发布命令即可，同一版本会合并，不会清掉其他平台。

**换了版本号之后旧平台消失**  
新版本会新建清单，不会带上旧版本的平台条目。每个要发的平台都要再跑一次。

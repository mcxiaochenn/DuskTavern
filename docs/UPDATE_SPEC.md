# DuskTavern 更新通道与 CDN 镜像规范（v1）

本规范定义 **DuskTavern（暮光酒馆）** v0.2.0 起启用的双通道自动更新协议，以及**预留但暂未实现**的第三方 CDN 下载加速接口设计。

---

## 1. 更新通道

| 通道标识 (`channel`) | 说明 | GitHub 来源 | 发布策略 |
| --- | --- | --- | --- |
| `stable` | 稳定版（正式发布用户默认） | Latest GitHub Release（`v*.*.*` 非预发布 tag） | 仅由维护者推送 `v*.*.*` Tag 后经 `.github/workflows/release.yml` 发布 |
| `dev` | 预览版（跟踪 `main` 最新构建） | 滚动 prerelease Release（tag `dev-latest`） | 当 `main` 分支 `CI` 工作流全部通过（`push` 事件）后，由 `.github/workflows/dev-channel.yml` 校验签名并覆写 |

### 安全约束（强制）
1. `dev-latest` **禁止**发布 Debug 签名 APK：`.github/workflows/dev-channel.yml` 必须通过 `apksigner verify --print-certs` 拒绝 `CN=Android Debug`。
2. 客户端安装前强制校验安装包 **SHA256**，与 `update-manifest.json` 不一致时立即删除临时文件并报错。
3. 桌面端（Windows / Linux）仅提示更新与更新日志，点击「前往下载页」后打开官方 Release `html_url`（仅允许 `https://`）。

---

## 2. 清单格式 `update-manifest.json`（Schema v1）

每个 Release 必须同时附带 `SHA256SUMS.txt` 与 `update-manifest.json`：

```json
{
  "schema": 1,
  "channel": "stable",
  "version": "0.2.0",
  "build": 75,
  "git_sha": "a1b2c3d",
  "tag": "v0.2.0",
  "published_at": "2026-12-28T00:00:00Z",
  "notes": "Release notes in Markdown",
  "html_url": "https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.2.0",
  "assets": [
    {
      "platform": "android",
      "arch": "arm64",
      "name": "DuskTavern-v0.2.0-android-arm64.apk",
      "size": 52428800,
      "sha256": "<64-char-lowercase-hex>",
      "download_url": "https://github.com/mcxiaochenn/DuskTavern/releases/download/v0.2.0/DuskTavern-v0.2.0-android-arm64.apk"
    }
  ]
}
```

### 字段语义
- `schema`：清单格式版本，当前固定为 `1`。
- `channel`：`stable` | `dev`。
- `version`：语义化版本字符串（不含前导 `v`）。
- `build`：递增构建号（取自 `git rev-list --count HEAD`）。
- `git_sha`：短提交哈希。
- `tag`：Release Tag（稳定版为 `v*.*.*`，预览版为 `dev-latest`）。
- `assets[]`：各平台可下载产物列表；Android 使用 `platform="android", arch="arm64"`，Windows 使用 `windows/x64`，Linux 使用 `linux/x64`。

---

## 3. 版本比较与请求节流

1. **自动检查节流**：客户端开启「启动时自动检查更新」时，距上次检查未满 **12 小时**（`43,200,000 ms`）跳过联网请求；用户手动点击「立即检查更新」不受限。
2. **版本比较规则**：
   - `stable` 通道：先比较 SemVer（major.minor.patch），相等时比较 `build`；忽略 prerelease。
   - `dev` 通道：当远端 `build > local_build` 或远端 `git_sha != local_git_sha`（且版本不低于本地）时提示更新。
3. **下载路径与清理**：Android 下载包存放于 `local/updates/`，可在「设置 → 存储占用」中一键清理。

---

## 4. 第三方 CDN / 镜像加速规范（预留 — v0.2 暂未实现）

> **状态声明**：v0.2.0 仅在 Rust（`rust/dusk_core/src/update/mirror.rs`）与 UI 中保留禁用占位与规范接口，**默认且仅直连 GitHub Releases**，不内置任何第三方代理地址。

未来版本（v0.3+）若接入镜像加速，必须满足以下**零信任**约束：

1. **仅加速二进制流**：`update-manifest.json` 与 `SHA256SUMS.txt` 仍优先从可信源获取，或由后续引入的发布签名密钥（如 Ed25519 / Cosign）校验清单完整性。
2. **严格协议与域名白名单**：仅允许 `https://` 镜像模板，禁止 `http://`、禁止将任何用户凭据或 API Key 附带在镜像请求中。
3. **强制端到端哈希校验**：经任意镜像下载的安装包，仍必须通过官方 `sha256` 校验后才允许交给 Android 系统安装器。
4. **模板占位符约定**：
   - `{url}`：原始 GitHub 下载 URL（原样拼接或经 URL 编码，由策略显式声明 `encode_url`）
   - `{tag}` / `{asset}`：对应 Release Tag 与文件名
5. **优雅回退**：镜像超时（默认 15s）或返回非 2xx / 哈希不匹配时，自动回退至直连 GitHub Releases 并在审计日志中脱敏记录。

# DuskTavern 更新通道与双源分流规范（v2）

本规范定义 **DuskTavern（暮光酒馆）** 的多通道自动更新协议、**中国大陆（EdgeOne Pages）+ 全球（GitHub 官方源）** 双线路分流机制、长期固定 `pages` 产物托管分支拓扑，以及零域名硬编码的配置约定。

---

## 1. 版本通道（Release Channel）

| 通道标识 (`channel`) | 说明 | 发布触发来源 | 发布策略 |
| --- | --- | --- | --- |
| `stable` | 稳定版（正式版构建默认） | 正式 Tag `v*.*.*`（无 prerelease 后缀） | 经 `.github/workflows/release.yml` 发布至 GitHub Releases，并同步写入 `pages` 分支 `files/stable/` |
| `dev` | 预览版（CI / 预发布构建默认） | `main` 分支 CI 通过，或预发布 Tag `v*.*.*-*` | 经 `.github/workflows/dev-channel.yml`（滚动覆写 `dev-latest`）或 `release.yml` 同步写入 `pages` 分支 `files/dev/` |

### 安全约束（强制）
1. `dev` / `stable` 通道**禁止**发布 Debug 签名 APK：工作流必须通过 `apksigner verify --print-certs` 拒绝 `CN=Android Debug`。
2. 客户端下载任意线路的安装包时，Rust 核心层强制执行流式 **SHA-256** 校验，不匹配时立即删除临时文件并返回错误。
3. 所有网络请求（清单拉取与产物下载）强制使用 `https://`，并校验最终跳转主机属于本次请求的授权白名单（官方 GitHub Release 主机或当前生效的加速基址同源主机 + `/files/` 前缀），禁止跨站重定向与凭据注入。
4. 桌面端（Windows / Linux）仅提示更新与更新日志，点击「前往下载页」后在系统浏览器打开校验过的 `https://` 页面。

---

## 2. 双更新线路（Update Source）

| 线路标识 (`source_kind`) | 展示名称 | 清单来源 | 产物下载来源 | 适用人群 |
| --- | --- | --- | --- | --- |
| `edge_one` | 中国大陆（加速） | `<DUSK_UPDATE_BASE_URL>/files/updates.json` | `<DUSK_UPDATE_BASE_URL>/files/<channel>/<asset>` | 中国大陆网络环境（由 EdgeOne Pages 托管 `pages` 分支） |
| `github` | 全球（GitHub） | GitHub Releases API (`releases/latest` / `releases/tags/dev-latest`) | GitHub Releases 官方下载链接 | 全球网络环境，并与 EdgeOne 线路物理隔离互为备份 |

### 首启自动识别
- 首次启动且用户尚未手动选择线路时，客户端根据系统语言/地区（如 `CN` 地区或简体中文环境）自动默认选择 `edge_one`，其余环境默认选择 `github`。
- 用户可随时在「设置 → 应用更新」中手动切换线路，切换结果持久化保留，并在弱网失败时提供一键切换另一线路重试。

---

## 3. 长期固定 `pages` 分支拓扑

仓库维护长期固定分支 `pages`（独立孤立历史），同时服务于 **EdgeOne Pages**（绑定自定义域名）与 **GitHub Pages**：

```text
pages/
├── .nojekyll
├── CNAME                           # 当配置了 DUSK_SITE_DOMAIN 时由发布脚本自动维护
├── index.html                      # Dusklight Glass 风格官网入口
├── logo-dark.svg
├── logo-light.svg
├── assets/                         # Vite 构建静态资源
└── files/
    ├── updates.json                # 聚合双通道最新元数据的统一清单（Schema v2）
    ├── stable/
    │   ├── DuskTavern-vX.Y.Z-android-arm64.apk
    │   ├── DuskTavern-vX.Y.Z-windows-x64.zip
    │   ├── DuskTavern-vX.Y.Z-linux-x64.tar.gz
    │   └── SHA256SUMS.txt
    └── dev/
        ├── DuskTavern-ci-android-arm64.apk
        ├── DuskTavern-ci-windows-x64.zip
        ├── DuskTavern-ci-linux-x64.tar.gz
        └── SHA256SUMS.txt
```

- 每个通道目录（`files/stable/`、`files/dev/`）仅保留**最新一次构建**的三端产物与 `SHA256SUMS.txt`，旧包在同步时自动清理以控制仓库体积。
- `files/updates.json` 中所有 `download_url`（以及分片 `parts[].download_url`）均采用**相对路径**（如 `files/stable/DuskTavern-v0.2.1-android-arm64.apk.part00`），官网和客户端根据当前域名/加速基址动态拼接，实现零域名耦合。

### 3.1 EdgeOne Pages 25 MB 单文件上限与自动分片协议
- 腾讯云 EdgeOne Pages 对单文件大小存在 **25 MB** 上限。`scripts/publish_pages.mjs` 在发布时自动检测产物大小：
  - `<= 20 MiB`：原样单文件写入 `files/<channel>/<filename>`，`parts` 为空数组。
  - `> 20 MiB`：自动切分为有序分片 `files/<channel>/<filename>.part00`、`.part01`...（每片 `<= 20 MiB`），不写入超限原文件；`files/updates.json` 在 `asset.parts[]` 中记录每片的 `index`、`name`、`size`、`sha256`、`download_url`，同时保留整包 `size`、`sha256` 与 GitHub Release 备用直链 `download_url`。
- 发布脚本内置 `24 MiB` 硬守卫断言（`assertNoOversizedFiles`），任何超限文件将在推送前直接阻断。
- Rust 客户端 `download_update` 检测到 `asset.parts` 非空时，按序流式下载并逐片+整包校验 SHA-256 后原子落盘；官网浏览器端通过 `fetch` 流式拉取分片并在内存中合并为完整 `Blob`（附带 SHA-256 校验与进度提示）触发原生下载。

---

## 4. 清单格式

### 4.1 单通道清单 `update-manifest.json`（Schema v1，随 GitHub Release 附带）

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

### 4.2 Pages 聚合清单 `files/updates.json`（Schema v2）

```json
{
  "schema": 2,
  "updated_at": "2026-12-29T06:00:00Z",
  "channels": {
    "stable": {
      "schema": 1,
      "channel": "stable",
      "version": "0.2.0",
      "build": 75,
      "git_sha": "a1b2c3d",
      "tag": "v0.2.0",
      "published_at": "2026-12-28T00:00:00Z",
      "notes": "DuskTavern v0.2.0",
      "html_url": "https://github.com/mcxiaochenn/DuskTavern/releases/tag/v0.2.0",
      "assets": [
        {
          "platform": "android",
          "arch": "arm64",
          "name": "DuskTavern-v0.2.0-android-arm64.apk",
          "size": 52428800,
          "sha256": "<64-char-lowercase-hex>",
          "download_url": "files/stable/DuskTavern-v0.2.0-android-arm64.apk"
        }
      ]
    },
    "dev": { "...": "同上结构，download_url 指向 files/dev/..." }
  }
}
```

---

## 5. 域名可配置约定（零硬编码）

未来更换域名时，**无需修改业务源码**，仅调整仓库 Variables 并重新触发部署即可：

| 作用域 | 变量名 | 默认值 | 用途 |
| --- | --- | --- | --- |
| GitHub Repository Variables | `DUSK_UPDATE_BASE_URL` | `https://dusktavern.mcxiaochen.top` | 注入客户端构建参数与官网站点元信息 |
| GitHub Repository Variables | `DUSK_SITE_DOMAIN` | `dusktavern.mcxiaochen.top` | 自动写入 `pages` 分支 `CNAME` 文件 |
| Flutter `--dart-define` | `DUSK_UPDATE_BASE_URL` | `https://dusktavern.mcxiaochen.top` | 客户端默认 EdgeOne 加速基址 |
| Flutter `--dart-define` | `DUSK_GITHUB_REPO` | `mcxiaochenn/DuskTavern` | 客户端 GitHub 官方源仓库标识 |
| Vite 环境变量 | `VITE_SITE_URL` / `VITE_GITHUB_REPO` | 同上 | 官网链接与元信息（资源请求一律用 `./files/...` 相对路径） |
| 客户端开发者选项 | `update.custom_mirror_base_url` | 空（使用构建默认值） | 运行时临时覆写加速基址，用于域名迁移验证与自建镜像调试 |

---

## 6. 版本比较与请求节流

1. **自动检查节流**：客户端开启「启动时自动检查更新」时，距上次检查未满 **12 小时**（`43,200,000 ms`）跳过联网请求；用户手动点击「立即检查更新」不受限。
2. **版本比较规则**：
   - 严格防降级：当远端 `build > 0` 且 `local_build > 0` 且 `remote_build <= local_build` 时绝不提示更新。
   - `stable` 通道：先比较 SemVer（major.minor.patch），相等时比较 `build`；忽略 prerelease。
   - `dev` 通道：当远端 `build > local_build`（且版本不低于本地）时提示更新。
3. **下载路径与清理**：Android 下载包存放于 `local/updates/`，可在「设置 → 存储占用」中一键清理。

# DuskTavern（暮光酒馆）

**DuskTavern（暮光酒馆）** 是一款以 **Android 移动端体验为先、跨桌面端（Windows / Linux，后续扩展 macOS / iOS）、支持多端文件级增量同步、兼容 SillyTavern 公开数据格式** 的原生 AI 角色扮演（Roleplay）客户端，基于 [MIT License](./LICENSE) 开源。

---

## 核心特性规划

- **原生跨端体验（Flutter + Rust）**
  - **界面层（`app/`）**：基于 Flutter、Riverpod 与 `go_router` 构建，面向 Android（arm64 优先）深度优化交互与高刷流畅度，同时通过响应式布局无缝适配 Windows / Linux 桌面工作台。
  - **核心引擎（`rust/dusk_core/`）**：通过 `flutter_rust_bridge` v2 向 Flutter 提供强类型异步与流式（Stream）接口，承载角色卡解析/导出、世界书引擎、宏与正则管线、提示词组装、多厂商 LLM SSE 流式通信、增量文件存储、本地 SQLite 索引与多端同步引擎。
- **Dusklight Glass 视觉体系**
  - 以青绿暮光色相（`hue: 170`）为核心，提供完整的深色/浅色双主题。
  - 全应用采用平滑连续圆角（Squircle / `ContinuousRectangleBorder`）与胶囊式（Pill）控件，配合克制的高斯模糊毛玻璃层级与移动端高刷性能降级开关。
- **同步优先（Sync-First）的数据架构**
  - 摒弃脆弱的“单文件 SQLite 整库上传”方案：角色卡、人设、世界书、预设、单段聊天记录按实体拆分为独立 JSON / JSONL 文件，二进制资产内容寻址去重。
  - 本地 SQLite 仅作为随时可一键重建的查询与全文检索（FTS5）缓存。
  - 核心同步层抽象统一 `SyncBackend` 接口，已支持 **WebDAV**（NAS / 坚果云 / Alist 等）与 **S3 兼容存储**（Cloudflare R2 / MinIO / OSS / AWS S3）双向增量同步，并通过 4 步在线能力探测在服务端不支持条件写时显式降级为不可变逐设备清单或只读拉取端；冲突时保留独立副本/分支，绝不静默覆盖；客户端端到端加密（E2EE）信封结构继续预留（v0.4 开放）。
- **SillyTavern 生态公开格式兼容**
  - 支持导入/导出 PNG `tEXt` chunk（V2 `chara` / V3 `ccv3`）、原始 JSON 与 `.charx` 角色卡，并无损保留未知 `extensions` 扩展字段。
  - 原生支持世界书（常驻、主/次关键词、正则关键词、多级递归防环、时效状态与概率、Token 预算）、核心与时间/随机/骰子宏（变量宏留待 v0.4）、作用域正则管线、可视化 Prompt 顺序编排及基础群聊调度。
- **CI 驱动的自动化交付**
  - 本项目一律通过 GitHub Actions 云端 workflow 完成许可证合规审计、Rust/Flutter 检查与测试，以及 Android（arm64）与桌面端（Windows / Linux）的交叉编译打包；本地不做安装包构建，统一在云端构建完成后拉取产物。

---

## 功能特性矩阵（v0.3 已交付）

| 能力域 | 状态 | 说明 |
| :--- | :---: | :--- |
| 多端增量同步与冲突中心 | ✅ 已交付（待真实云存储 / 真机验收） | WebDAV 与 S3 兼容 `SyncBackend`、4 步 CAS 能力探测与降级（不可变逐设备清单 / 单写端只读）、`messages.jsonl` 按 `UUIDv7 + HLC` 行级合并、同消息分叉保留为 `swipes[]` / 分支；设置页实时进度、设备管理与冲突中心（保留当前 / 采用此副本 / 另存为新项目）。本地 mock 与合并单元测试已覆盖，坚果云 / R2 / MinIO 端到端实测待验收 |
| 基础双角色与群聊 | ✅ 已交付 | 2 人以上群聊创建、成员顺序 / 启用 / 静音 / `talkativeness` 配置；`natural`（提及优先 + 权重回退）、`list`（确定性轮询）、`manual`（手动点名）调度与 `swap` 单视角提示词拼装（`join` 在 v0.3 回退为 `swap` 并记录非致命诊断） |
| CharX 导出 | ✅ 已交付 | 在 v0.1 安全导入基础上补齐 `.charx` 导出（`assets/<type>/<name>.<ext>`、主图标补齐、路径清洗与去重、内嵌世界书与未知 `extensions` 保留） |
| 世界书深度兼容 | ✅ 已交付 | 正则关键词、`max_recursion_steps` 多级递归与防环（默认 3、硬上限 10）、`sticky` / `cooldown` / `delay` 时效状态与 `probability` 概率触发 |
| 作用域正则管线 | ✅ 已交付 | `user_input` / `ai_output` / `world_info` 作用域、`display_only` / `prompt_only`、深度范围、预设全局 -> 角色绑定顺序；双路径安全预算（线性 `regex` 快路径 + `fancy-regex` 扩展路径，`backtrack_limit` 默认 `100_000`、输入上限 `256 KiB`），不支持或超限显式诊断 |
| Prompt Manager 与外部预设 | ✅ 已交付 | 可视化拖拽 Prompt 块顺序与启用开关；外部 OpenAI 风格预设 JSON 导入导出（自动清理凭据字段、未知扩展无损保留） |
| 桌面三栏工作台与实时 Prompt 检查器 | ✅ 已交付 | 宽屏三栏（会话/成员侧栏 + 对话舞台 + 检查器），窄屏模态打开；检查器通过 `preview_chat_prompt` 只读展示 Token 分布、世界书与正则命中/诊断、最终 Prompt 预览 |
| Windows 安装器与 Linux AppImage | ✅ 已交付（CI 产物，待真机验收） | Windows 便携 ZIP + Inno Setup 安装器 `.exe`；Linux 便携 `.tar.gz` + 单文件 `.AppImage` |
| 群聊高阶模式、客户端 E2EE、变量宏 | 📅 v0.4 规划 | `join` 联合设定拼装、`group_only_greetings`、`envelope_version: 1` 加密同步与 `{{setvar}}` 等状态变量宏尚未实现 |

---

## 各平台安装包与产物

- **Android（优先）**：`DuskTavern-<版本>-android-arm64.apk`（arm64-v8a；CI 冒烟产物为 `DuskTavern-ci-android-arm64.apk`；CI 冒烟与未打标签的手动试跑在未配置签名密钥时回退 debug 签名（标签发布要求配置完整签名密钥），`dev-latest` 渠道拒绝发布 Debug 签名 APK）。
- **Windows x64**：便携 ZIP `DuskTavern-<版本>-windows-x64.zip`（解压即用）与 Inno Setup 安装器 `DuskTavern-<版本>-windows-x64-setup.exe`（`PrivilegesRequired=lowest` 免管理员安装到当前用户目录，创建开始菜单与可选桌面快捷方式，卸载仅删除应用文件、不删除用户数据目录）。
- **Linux x64**：便携归档 `DuskTavern-<版本>-linux-x64.tar.gz`（含 `dusktavern.png` 与 `.desktop`）与单文件 `DuskTavern-<版本>-linux-x86_64.AppImage`（以 `APPIMAGE_EXTRACT_AND_RUN=1` 适配无 FUSE 环境）。
- **校验与更新清单**：Release 页面同时附带 `SHA256SUMS.txt` 与 `update-manifest.json`；`dev-latest` 滚动预发布由 `main` 分支 CI 成功后自动更新，产物与网站同步发布至 `pages` 分支。

---

## 技术栈概览

| 层级 | 选型 | 职责 |
| :--- | :--- | :--- |
| 应用标识 | `top.mcxiaochen.dusktavern` | Android / 桌面端统一应用标识 |
| UI 框架 | Flutter（Material 3 深度定制） | 渲染、手势、响应式布局、Dusklight Glass 材质与主题 |
| 状态与路由 | Riverpod + `go_router` | 响应式状态编排、异步流订阅、多端导航 |
| FFI 桥接 | `flutter_rust_bridge` v2 | Rust 与 Dart 强类型异步命令与 `StreamSink` 流式通信 |
| 核心引擎 | Rust (`rust/dusk_core`) | 解析、世界书、宏/正则、Prompt 组装、LLM SSE、存储与同步 |
| 本地索引 | SQLite (FTS5，可重建) | 高速列表筛选、标签检索与全文搜索缓存 |
| 持续集成 | GitHub Actions | 许可证门禁、测试与多平台自动构建 |

---

## 仓库目录总览

当前仓库已完成 **v0.3（多端增量同步、基础群聊与深度 ST 兼容）** 的核心代码与 CI 流水线交付（含桌面端 Windows 安装器与 Linux AppImage 打包、桌面三栏工作台与实时 Prompt 检查器）；真实云存储（坚果云 / R2 / MinIO）与真机端到端验收仍待完成，下一阶段为 **v0.4**。核心目录结构如下：

```text
DuskTavern/
├── LICENSE                     # MIT 开源许可证
├── README.md                   # 项目总览与快速导航
├── AGENTS.md                   # AI Coding Agent 与贡献者硬性开发守则
├── .gitignore                  # Flutter / Rust / Android / 桌面端忽略规则
├── .editorconfig               # 统一编码与缩进规范
├── docs/                       # 核心设计与协议规范文档
│   ├── ARCHITECTURE.md         # 系统架构、目录规划、FFI 边界与 CI 蓝图
│   ├── DESIGN_SYSTEM.md        # Dusklight Glass 视觉规范与安卓性能护栏
│   ├── DATA_AND_SYNC_SPEC.md   # 文件级存储 Schema、索引与增量同步协议
│   ├── ST_COMPAT_SPEC.md       # 基于公开标准的 SillyTavern 数据兼容清单
│   ├── UPDATE_SPEC.md          # 双通道自动更新与预留 CDN 镜像规范
│   └── ROADMAP.md              # 分阶段里程碑、验收标准与 CI 产物规划
├── app/                        # Flutter 跨端 UI 工程（Riverpod 3 + go_router + Dusklight Glass）
├── rust/
│   └── dusk_core/              # Rust 核心引擎 Crate（FRB v2 桥接）
├── scripts/                    # 仓库自动化与桌面打包脚本
│   ├── audit_dart_licenses.mjs # Dart/Flutter 依赖许可审计（含回归测试）
│   ├── publish_pages.mjs       # 站点与渠道产物同步至 pages 分支（含大文件分片）
│   ├── gen_icons.mjs           # 品牌图标生成脚本
│   └── packaging/
│       ├── windows/dusktavern.iss  # Windows x64 Inno Setup 安装器脚本
│       └── linux/build_appimage.sh # Linux x64 单文件 AppImage 打包脚本
└── .github/
    └── workflows/              # GitHub Actions 流水线
        ├── ci.yml              # 许可门禁、Rust/Flutter 检查与三端 CI 构建（APK / ZIP+安装器 / tar.gz+AppImage）
        ├── release.yml         # 标签/手动发布：校验和、update-manifest 与 Release 发布
        ├── dev-channel.yml     # main CI 成功后更新 dev-latest 预发布与页面渠道
        ├── deploy-pages.yml    # 网站变更时发布至 pages 分支
        ├── codegen.yml         # 云端 FRB v2 绑定生成与 Flutter 脚手架对齐
        └── cache-cleanup.yml   # PR 关闭后清理其专属 Actions 缓存
```

---

## 核心文档索引

- **协作红线与工程守则**：[AGENTS.md](./AGENTS.md)
- **系统架构与 FFI 边界**：[docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)
- **Dusklight Glass 视觉与交互规范**：[docs/DESIGN_SYSTEM.md](./docs/DESIGN_SYSTEM.md)
- **本地存储与多端增量同步协议**：[docs/DATA_AND_SYNC_SPEC.md](./docs/DATA_AND_SYNC_SPEC.md)
- **SillyTavern 公开数据格式兼容规范**：[docs/ST_COMPAT_SPEC.md](./docs/ST_COMPAT_SPEC.md)
- **双通道更新与 CDN 镜像规范**：[docs/UPDATE_SPEC.md](./docs/UPDATE_SPEC.md)
- **版本路线图与验收标准**：[docs/ROADMAP.md](./docs/ROADMAP.md)

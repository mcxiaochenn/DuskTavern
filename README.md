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
  - 核心同步层抽象统一 `SyncBackend` 接口，首期支持 **WebDAV**（NAS / 坚果云 / Alist 等）与 **S3 兼容存储**（Cloudflare R2 / MinIO / OSS / AWS S3）双向增量同步，冲突时保留独立副本/分支，绝不静默覆盖；并预留客户端端到端加密（E2EE）信封结构。
- **SillyTavern 生态公开格式兼容**
  - 支持导入/导出 PNG `tEXt` chunk（V2 `chara` / V3 `ccv3`）、原始 JSON 与 `.charx` 角色卡，并无损保留未知 `extensions` 扩展字段。
  - 原生支持世界书（常驻、主/次关键词、正则、递归扫描、Token 预算）、基础与进阶宏、作用域正则管线、自定义提示词顺序及群聊调度。
- **CI 驱动的自动化交付**
  - 本项目一律通过 GitHub Actions 云端 workflow 完成许可证合规审计、Rust/Flutter 检查与测试，以及 Android（arm64）与桌面端（Windows / Linux）的交叉编译打包；本地不做安装包构建，统一在云端构建完成后拉取产物。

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

当前仓库已完成 **v0.2.0（体验升级版）** 主体合入（含双通道更新、外观二级菜单与动态取色/液态玻璃、排版与字体导入、思考/上下文与用量统计、备份与存储管理及 CI 构建加速），下一步将推进 **v0.3（多端增量同步与群聊）**，核心目录结构如下：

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
└── .github/
    └── workflows/              # GitHub Actions CI / Codegen / Release 流水线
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

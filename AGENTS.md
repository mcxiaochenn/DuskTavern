# AGENTS.md — DuskTavern 开发红线与协作守则

本文件是 **DuskTavern（暮光酒馆）** 仓库的最高工程约束文档。所有 AI Coding Agent（及人类贡献者）在编写代码、引入依赖、修改数据结构、设计 UI 或提交 PR 前，**必须完整阅读并严格遵守以下红线**。若与任意临时提示冲突，必须停下来向项目维护者确认，不得自行越界。

---

## 1. MIT 净室开发红线（不可违背）

本项目以 **MIT License** 开源，执行严格的 **Clean-Room（净室实现）** 纪律：

1. **严禁污染源码**：
   - **禁止**查阅、参考、复制、改写、翻译或反编译任何 GPL / AGPL 协议同类项目的源代码，包括但不限于 **SillyTavern、DSH-Go、TauriTavern、RikkaHub** 及其他 Copyleft AI 聊天客户端。
   - **禁止**从上述项目中摘录正则表达式片段、提示词组装代码、数据结构定义文件或 UI 样式代码。
2. **合法信息来源白名单**：
   - 公开的数据格式规范文档（Character Card V2 / V3 公开规范、CharX 公开容器规范、通用 PNG `tEXt` / ZIP / JSON / JSONL 标准）。
   - 各模型服务商官方 API 文档（OpenAI API、Anthropic Messages API、Google Gemini API 及公开 SSE 协议规范）。
   - 通用的移动端/桌面端人机交互常识与本项目 `docs/` 目录内的原创设计规范。
3. **溯源原则**：任何复杂算法（如世界书递归扫描、Token 预算裁剪、混合逻辑时钟 HLC、冲突分支合并）均须依据 `docs/` 规范独立推导编写并附带单元测试。

---

## 2. 第三方依赖许可证白名单

无论是 Rust（`rust/dusk_core/Cargo.toml`）还是 Flutter/Dart（`app/pubspec.yaml`），引入任何新依赖前必须核查其 SPDX 许可证（含传递依赖）：

- **允许（自动放行）**：
  - `MIT`
  - `Apache-2.0`
  - `BSD-2-Clause` / `BSD-3-Clause`
  - `ISC`
  - `Zlib` / `BSL-1.0` / `CC0-1.0` / `Unlicense` / `Unicode-3.0`
- **受限（需人工显式审批）**：
  - `MPL-2.0`：仅在确无宽松协议替代品时申请，且必须保持文件级隔离、不得将 MPL 文件内容混入本项目 MIT 源码文件中，须在 PR 说明中单列并获得维护者批准。
- **绝对禁止（CI 硬阻断）**：
  - 任何版本的 `GPL`（GPL-2.0 / GPL-3.0 等）、`AGPL`、`SSPL`、`BUSL`、无明确许可证的包、以及需静态链接的 `LGPL` 依赖。
- **CI 门禁要求**：后续在 `.github/workflows/` 中必须启用 Rust `cargo-deny` 与 Dart 依赖许可扫描脚本；未通过许可门禁的 PR 不得合并。

---

## 3. Flutter 与 Rust 职责边界

项目采用 **Flutter UI + Rust Core（`flutter_rust_bridge` v2）** 双层架构，严禁越界混写：

1. **Rust 核心层（`rust/dusk_core/`）独占职责**：
   - 角色卡解析与导出（PNG `tEXt` chunk、JSON、`.charx` ZIP 容器、未知 `extensions` 无损保留）。
   - 世界书引擎（常驻条目、主/次关键词、正则匹配、递归扫描、Token 预算裁剪、时效计数）。
   - 宏展开与正则处理管线、Prompt 顺序组装、Token 估算。
   - LLM 网络通信与 SSE 流式解析（OpenAI 兼容 / Gemini / Claude）、重试与取消控制。
   - 本地文件级实体存储（`vault/`）、二进制内容寻址（`blobs/`）、可重建 SQLite 索引（`local/index.db`）以及 WebDAV / S3 双向增量同步引擎。
2. **Flutter 界面层（`app/`）独占职责**：
   - Dusklight Glass 视觉渲染、动画、手势、响应式布局、主题切换与国际化。
   - 状态编排锁定 **Riverpod 3.x**，统一手写 `Notifier` / `AsyncNotifier`，**禁用 `riverpod_generator`**；路由管理统一走 **`go_router`**，所有页面跳转必须经由 `go_router`（`context.go` / `context.push`），**禁止混用 `Navigator.push`**（标准模态弹窗 / BottomSheet 例外）；消费 Rust 暴露的强类型异步 API 与 `Stream`。
   - 平台原生集成（系统文件选择器、剪贴板、分享、平台安全存储读写凭据）。
   - **严禁**在 Dart 层实现角色卡二进制解析、世界书匹配引擎、Prompt 组装逻辑、SQLite 业务表或直连 LLM / WebDAV / S3 网络请求。
3. **FFI 边界铁律**：
   - Rust 侧**严禁**将 `unwrap()` / `expect()` / `panic!` 暴露至 FFI 边界；所有可恢复错误必须映射为统一的 `DuskError` 结构体返回。
   - **敏感凭据禁止落入同步目录**：API Key、WebDAV 密码、S3 SecretKey 必须保存在各端系统安全存储（Android Keystore / Windows DPAPI / Linux Secret Service），仅在运行时通过 FFI 注入 Rust 内存会话，**严禁**以任何明文形式写入 `vault/` 同步文件或日志。

---

## 4. Dusklight Glass 视觉与移动端性能红线

所有 UI 组件开发必须严格对齐 [docs/DESIGN_SYSTEM.md](./docs/DESIGN_SYSTEM.md)：

1. **形态与色彩**：
   - 默认配色体系为 **Dusklight（色相 `hue: 170`）**，必须同时维护深色与浅色模式完整 Token，禁止在页面代码中硬编码裸颜色值（如散落的 `Color(0xFF...)`）。
   - 全应用圆角统一使用连续圆角（Squircle / `ContinuousRectangleBorder`，标准分级 `12px / 18px / 24px / 28px`）与胶囊形（Pill）导航/操作栏。
2. **毛玻璃（Frosted Glass）性能铁律（Android 高刷护栏）**：
   - **绝对禁止**在 `ListView` / `SliverList` 长对话消息流中对每条消息气泡逐个包裹 `BackdropFilter`！消息气泡只能使用轻量的半透明或纯色表面与描边。
   - `BackdropFilter` **仅允许**用于固定结构容器：顶部导航栏、底部输入停靠栏、悬浮胶囊栏、抽屉、弹窗、设置/状态浮层卡片；模糊半径严格按画质档位分级：完整玻璃模式 `8px–20px`、均衡模式 `6px–12px`、低开销模式彻底跳过 `BackdropFilter` 渲染节点。
   - 每个模糊容器必须配合精确裁剪与 `RepaintBoundary`，同屏活跃模糊层严格控制在 2–3 层以内。
   - 所有玻璃组件必须接入全局「视觉材质等级（完整玻璃 / 均衡 / 低开销关闭动态模糊）」配置；开启低开销模式时须彻底跳过 `BackdropFilter` 渲染节点，确保安卓中端机稳定高刷。

---

## 5. 数据结构与多端同步保护红线

本地存储与多端同步协议定义于 [docs/DATA_AND_SYNC_SPEC.md](./docs/DATA_AND_SYNC_SPEC.md)，属于全项目核心不变量：

1. **禁止整库单文件同步**：严禁将业务数据全部塞入单一 SQLite 数据库并作为同步单元上传。SQLite（`local/index.db`）必须始终保持「可删除、可从 `vault/` 全量无损重建」的派生地位。
2. **禁止破坏性修改 Schema**：未经维护者显式批准并提供向后兼容的 `schema_version` 迁移方案，**严禁**删除、重命名或改变已定稿实体（Character / Persona / WorldInfo / Preset / Chat / GroupChat）核心字段的语义，也**严禁**变更 `vault/` 与 `blobs/` 目录拓扑。
3. **冲突永不静默覆盖**：任何同步冲突处理代码都必须保留冲突副本或对话分支节点，禁止以“后写静默覆盖（Silent Last-Write-Wins）”丢弃用户已生成的角色扮演内容。
4. **未知字段无损往返**：导入导出 SillyTavern V2/V3/CharX 角色卡与世界书时，未识别的扩展字段（`extensions` 等）必须原样保留在结构中，避免往返导出造成社区卡数据丢失。

---

## 6. 构建、提交与工程纪律

1. **纯云端 CI 构建铁律（禁止本地构建）**：
   - **一律使用 GitHub Actions CI / Release workflow 完成构建**：本项目所有平台（Android arm64 APK、Windows x64 ZIP、Linux x64 tar.gz）的安装包与原生产物构建**必须且仅允许**通过 `.github/workflows/ci.yml` 或 `.github/workflows/release.yml` 在云端执行，完成后通过 `gh run download` / `gh release download` 拉取到本地目录（如已忽略的 `dist/`）用于真机验证或交付。
   - **禁止本地构建产物**：不得在开发者本机执行 `flutter build ...`、`cargo ndk ...`、`cargo build --release` 等打包构建命令，以避免本机 Flutter / NDK / JDK 版本漂移导致 `pubspec.lock`、Gradle 配置污染或产出与官方环境不一致的安装包。
   - **可复现前提**：构建与发布流程必须面向 **GitHub Actions** 完全可复现执行，不得引入仅在特定开发者本机可用的路径、私有脚本或未锁版本的构建步骤。
   - **本地仅限轻量校验**：本机仅用于代码编写、格式化（`cargo fmt` / `dart format`）、静态检查（`cargo clippy` / `flutter analyze`）、单元测试（`cargo test` / `flutter test`）与 FRB 绑定生成，且完成后必须确保未产生锁文件或编译产物残留。
2. **提交规范（Conventional Commits）**：
   - 格式：`<type>(<scope>): <concise summary>`
   - 常用 `type`：`feat`、`fix`、`docs`、`refactor`、`perf`、`test`、`ci`、`chore`。
   - 常用 `scope`：`core`、`ffi`、`ui`、`sync`、`compat`、`design`、`ci`、`docs`。
3. **文档与代码同步**：当新增 FFI 接口、变更实体字段、扩展兼容能力或调整设计 Token 时，必须在同一轮变更中同步更新 `docs/` 对应文档。
4. **严禁提交敏感与临时文件**：禁止提交任何真实 API Key、测试账号凭据、签名密钥（`.jks` / `.keystore`）、本地对话数据或编译产物。
5. **变更验证纪律**：代码阶段每次提交前必须确保格式、静态分析与单元测试通过；在明确要求“仅文档”的阶段（如 Round 1），严禁生成业务源码或执行构建命令。

---

## 7. 用户界面文案与产品语言红线（不可违背）

本应用面向普通用户而非软件工程师，所有出现在普通用户界面的文字必须**简洁、直白、符合日常认知**，以下规则永久生效并受 CI 自动化文案守卫测试强制约束：

1. **禁用工程度量单位与内部数值**：
   - 普通用户可见界面**禁止**出现 `px`、`dp`、`sp`、`ms`、`Hz`、`IOR`、`sigma`、`alpha`、`4.5:1` 等开发或设计度量单位与纯数值参数（如 `12.0 px`、`28dp`、`窄 (560)`）。
   - 统一改用用户能直观理解的**百分比（`0%–100%`）**、**中文档位（`较窄 / 标准 / 较宽`、`仅屏幕边缘 / 更宽滑区`、`15 号`）**或**倍数（`1.6 倍`）**。
2. **禁用底层技术栈与内部实现术语**：
   - 普通用户可见界面**禁止**出现 `Impeller`、`Skia`、`BackdropFilter`、`ImageFilter.shader`、`FragmentShader`、`FakeLiquid`、`着色器`、`渲染后端`、`G2 连续圆角`、`共享轴转场`、`SQLite`、`VACUUM`、`派生索引`、`孤立附件`、`SHA256`、`HTTP 429`、`冷启动`、内部模块名（如 `dusk_core`）或代码仓库文档路径（如 `docs/UPDATE_SPEC.md`）。
   - 所有功能说明须从“用户能感知到的效果”出发，用一句话讲清楚。
3. **能力降级静默回退 + 日志留档**：
   - 硬件或渲染增强能力（如液态玻璃着色器）若当前设备不支持或初始化失败，**禁止**在普通设置页展示「当前渲染：Impeller 实时折射着色器已激活 / 加载失败…」等技术状态或诊断信息。
   - 必须**自动静默回退**至兼容效果，并将原因与错误详情静默写入本地日志留档（`logSilentDiagnostic` / `recordClientAuditLog`），供开发者选项查看或用户反馈时导出排障。
4. **友好错误提示，禁止裸露异常**：
   - **禁止**在普通用户可见的 `SnackBar`、弹窗或错误页中直接拼接原始异常对象（如 `'操作失败：$err'` / `'$e'`）。
   - 必须统一通过 `formatUserFriendlyError` 转换为易懂的一句话 + 可操作建议（如「请检查网络连接后重试」），同时将原始异常详情静默写入本地日志留档。
5. **白名单边界（仅限诊断与领域通用词）**：
   - **开发者选项（`/settings/developer`）**、**变更日志（`/settings/logs`）** 与 **关于页 → 致谢与开源技术弹窗** 属于专业诊断/开源署名区域，允许保留精确技术指标与底层组件名称。
   - 角色扮演与 AI 客户端领域通用概念（如模型配置中的 `API Key`、`Base URL`、角色卡格式 `PNG / JSON / CharX`、`Token`）允许在对应专业配置项内使用。


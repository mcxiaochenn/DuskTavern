# DuskTavern 系统架构与工程规范

本文档定义 **DuskTavern（暮光酒馆）** 的目录规划、分层职责、模块依赖关系、FFI 桥接契约、安全隔离边界以及 GitHub Actions 自动化构建蓝图。所有后续脚手架初始化与功能实现必须以此文档为基准。

---

## 1. 总体架构原则

1. **核心下沉，界面轻薄**：全部数据解析、规则引擎、网络流式传输、存储索引与同步逻辑收敛于 Rust 核心库（`rust/dusk_core`）；Flutter 层（`app/`）仅负责 UI 渲染、交互动效、平台能力接入与状态编排。
2. **主安卓、跨桌面**：以 Android（arm64-v8a 优先）的触控体验、低内存占用与高刷流畅度为第一约束，借助 Flutter 响应式布局与单一 Rust 二进制核心复用到 Windows / Linux 桌面端（后续扩展 macOS / iOS）。
3. **同步优先，索引派生**：业务真相源为独立实体文件（`vault/`）与内容寻址二进制块（`blobs/`），SQLite（`local/index.db`）严格定位为可重建的本地查询与搜索缓存。
4. **应用标识与核心选型**：
   - 应用包名 / Application ID：`top.mcxiaochen.dusktavern`
   - Flutter 状态管理：`Riverpod 3.x`（MIT，手写 `Notifier` / `AsyncNotifier`，禁用 `riverpod_generator`）
   - Flutter 路由：`go_router`（BSD-3-Clause，所有页面跳转统一走 `go_router`，禁止混用 `Navigator.push`）
   - Rust-Dart 桥接：`flutter_rust_bridge` v2（MIT）
   - 开源协议：MIT Clean-Room（依赖白名单由 CI 强门禁校验）

---

## 2. 仓库目录规划

```text
DuskTavern/
├── LICENSE                         # MIT 开源许可证
├── README.md                       # 项目说明与净室声明
├── AGENTS.md                       # AI Agent 与贡献者硬性守则
├── .gitignore
├── .editorconfig
├── docs/                           # 架构与协议文档（唯一规范真相源）
│   ├── ARCHITECTURE.md
│   ├── DESIGN_SYSTEM.md
│   ├── DATA_AND_SYNC_SPEC.md
│   ├── ST_COMPAT_SPEC.md
│   └── ROADMAP.md
├── rust/
│   ├── Cargo.toml                  # Rust Workspace 配置（Round 2 初始化）
│   ├── deny.toml                   # cargo-deny 许可证与安全审计配置
│   └── dusk_core/                  # 核心引擎 Crate（cdylib + rlib；后续 iOS 按需启用 staticlib）
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs              # Crate 入口与模块导出
│           ├── api/                # flutter_rust_bridge v2 暴露层（薄封装）
│           │   ├── mod.rs
│           │   ├── lifecycle.rs    # 核心初始化、健康检查、索引重建
│           │   ├── entities.rs     # 角色/人设/世界书/预设 CRUD、头像写入与导入导出
│           │   ├── chat.rs         # 会话管理、消息分支、流式生成与取消
│           │   ├── providers.rs    # 模型列表拉取、API Key 验活与一言拉取
│           │   ├── logs.rs         # 脱敏变更日志配置、查询、清理与导出
│           │   ├── sync.rs         # 同步触发、进度流、冲突列表与解决
│           │   └── types.rs        # FFI 专用的强类型 DTO 与错误映射
│           ├── domain/             # 领域模型与 Schema 定义
│           │   ├── common.rs       # EntityMeta, Hlc, ContentHash, DuskError
│           │   ├── character.rs
│           │   ├── persona.rs
│           │   ├── world_info.rs
│           │   ├── preset.rs
│           │   ├── chat.rs
│           │   └── group_chat.rs
│           ├── formats/            # SillyTavern 公开格式编解码（净室实现）
│           │   ├── png_chunk.rs    # PNG tEXt chunk (chara / ccv3) 读写
│           │   ├── card_v2.rs      # Character Card V2 映射与 extensions 保留
│           │   ├── card_v3.rs      # Character Card V3 映射
│           │   ├── charx.rs        # .charx ZIP 容器解包/打包与资产提取
│           │   └── lorebook.rs     # 世界书 JSON 导入导出
│           ├── engine/             # 角色扮演核心处理管线
│           │   ├── world_info.rs   # 常驻/关键词/正则/递归扫描/Token 预算
│           │   ├── macro_engine.rs # 模板宏解析与展开
│           │   ├── regex_pipe.rs   # 作用域正则脚本执行（提示词/展示分离）
│           │   ├── prompt_build.rs # Prompt 块顺序组装与上下文截断
│           │   ├── tokenizer.rs    # 快速本地 Token 估算与分模型近似器
│           │   └── group_sched.rs  # 双角色与群聊发言调度
│           ├── llm/                # LLM HTTP & SSE 流式客户端
│           │   ├── provider.rs     # LlmProvider Trait 与统一流式事件
│           │   ├── openai.rs       # OpenAI Chat Completions 兼容实现
│           │   ├── gemini.rs       # Google Gemini REST/SSE 实现
│           │   ├── claude.rs       # Anthropic Messages API SSE 实现
│           │   ├── discovery.rs    # 厂商模型列表自动获取与 API Key 验活
│           │   ├── hitokoto.rs     # 关于页一言公开文案拉取（超时有界）
│           │   └── stream.rs       # SSE 分帧解析、重试策略与取消令牌
│           ├── storage/            # 本地存储与可重建索引
│           │   ├── vault.rs        # vault/ 原子写入（写临时文件+rename）
│           │   ├── blobs.rs        # blobs/ 内容寻址读写与 SHA-256 校验
│           │   ├── audit_log.rs    # local/logs/ 脱敏变更日志与定时/定条清理
│           │   ├── index_db.rs     # local/index.db SQLite + FTS5 索引
│           │   └── rebuilder.rs    # 全量/增量索引重建器
│           └── sync/               # 多端文件级增量同步引擎
│               ├── backend.rs      # SyncBackend Trait
│               ├── webdav.rs       # WebDAV 客户端（含限流退避）
│               ├── s3.rs           # S3 兼容客户端（SigV4）
│               ├── planner.rs      # Manifest 差异计算与增量同步规划
│               ├── conflict.rs     # 非破坏性冲突副本与对话分支保留
│               └── envelope.rs     # 预留的客户端 E2EE 加密信封抽象
├── app/                            # Flutter 跨端 UI 工程（Round 2 初始化）
│   ├── pubspec.yaml
│   ├── flutter_rust_bridge.yaml    # FRB v2 代码生成配置
│   ├── android/                    # Android 宿主（top.mcxiaochen.dusktavern）
│   ├── windows/                    # Windows 桌面宿主
│   ├── linux/                      # Linux 桌面宿主
│   └── lib/
│       ├── main.dart               # 应用启动、FRB 初始化、ProviderScope
│       ├── app.dart                # MaterialApp.router、主题与全局配置
│       ├── core/                   # 跨模块基础能力
│       │   ├── router/             # go_router 路由表与自适应壳层
│       │   ├── platform/           # 原生平台桥接（设备/OS 信息与外链拉起）
│       │   ├── security/           # 平台安全存储与常用厂商端点预设
│       │   ├── l10n/               # 国际化（zh-CN 默认 / en-US）
│       │   └── providers/          # 核心实例、日志、设置与全局状态 Providers
│       ├── design_system/          # Dusklight Glass 设计系统实现
│       │   ├── tokens/             # 色彩、圆角、字阶、间距 Token
│       │   ├── theme/              # Light / Dark ThemeData 与 ThemeExtension
│       │   └── widgets/            # DuskGlassSurface, SquircleCard, PillBar 等
│       ├── features/               # 按业务域划分的功能模块
│       │   ├── gallery/            # 角色库、筛选、导入/导出
│       │   ├── chat/               # 对话舞台、输入坞、Swipe/分支切换
│       │   ├── world_info/         # 世界书编辑与命中调试器
│       │   ├── presets/            # 预设与 Prompt 块拖拽编排
│       │   ├── personas/           # User 人设管理
│       │   ├── sync/               # 同步配置、实时进度与冲突处理中心
│       │   └── settings/           # 外观材质降级、API 配置、存储诊断
│       └── src/
│           └── rust/               # FRB v2 自动生成的 Dart 绑定（禁止手改）
└── .github/
    └── workflows/                  # GitHub Actions CI/CD（Round 2 初始化）
        ├── ci.yml                  # 许可门禁 + Rust/Flutter 检查与单测
        └── release.yml             # Android arm64 + Windows + Linux 打包发布
```

---

## 3. 分层架构与模块依赖图

```mermaid
flowchart TD
    subgraph FlutterUI["Flutter 界面层 (app/)"]
        Screens["Feature Screens (Chat / Gallery / WorldInfo / Sync / Settings)"]
        DesignSys["Dusklight Glass Design System (Tokens / Squircle / GlassSurface)"]
        State["Riverpod Providers & go_router"]
        SecStore["Platform Secure Storage (Keystore / DPAPI / Secret Service)"]
    end

    subgraph Bridge["FFI 桥接层"]
        FRB["flutter_rust_bridge v2 (Async Commands + StreamSink)"]
    end

    subgraph RustCore["Rust 核心引擎 (rust/dusk_core/)"]
        ApiLayer["api/ (DTO 转换与错误映射)"]
        Engine["engine/ (WorldInfo / Macro / Regex / Prompt / GroupSched)"]
        Formats["formats/ (PNG V2/V3 / JSON / CharX / Lorebook)"]
        Llm["llm/ (OpenAI / Gemini / Claude SSE)"]
        Storage["storage/ (vault 文件存储 + blobs + 可重建 SQLite FTS5)"]
        Sync["sync/ (SyncBackend: WebDAV / S3 / Conflict / Envelope)"]
        Domain["domain/ (纯领域模型与 HLC / Hash)"]
    end

    Screens --> DesignSys
    Screens --> State
    State --> SecStore
    State --> FRB
    FRB --> ApiLayer

    ApiLayer --> Engine
    ApiLayer --> Formats
    ApiLayer --> Llm
    ApiLayer --> Storage
    ApiLayer --> Sync

    Engine --> Domain
    Formats --> Domain
    Llm --> Domain
    Storage --> Domain
    Sync --> Storage
    Sync --> Domain
```

### 依赖方向约束
- **单向依赖**：`api/` 可组合各核心模块；`domain/` 为最底层纯数据与不变量模块，**不得**依赖任何网络、IO 或 SQLite 库。
- **引擎无 IO 化**：`engine/`（世界书扫描、宏、正则、提示词组装、群聊调度）应尽量保持纯函数输入输出，便于编写高覆盖率、零外部依赖的确定性单元测试。
- **禁止循环依赖**：`storage/` 不感知 `sync/` 的传输协议；`sync/` 通过 `storage/` 暴露的原子读写接口操作 `vault/` 与 `blobs/`。

---

## 4. FFI 边界与通信约定（`flutter_rust_bridge` v2）

### 4.1 生命周期与初始化
应用启动时由 Flutter 层确定平台数据目录（如 Android `getApplicationSupportDirectory()`、桌面端用户数据目录），调用单次幂等初始化接口：
- `init_core(config: CoreInitConfig) -> Result<CoreStatus, DuskError>`
- `CoreInitConfig` 包含：`vault_dir`、`local_dir`、`device_id`、`app_version`。
- Rust 侧维护全局 Tokio 异步运行时与受控状态句柄，执行目录自检与 SQLite 索引版本核对（若索引缺失或 Schema 版本不匹配则自动触发异步重建）。

### 4.2 命令/查询与流式推送
- **短耗时操作（Command / Query）**：使用标准 `async fn` 返回 `Result<T, DuskError>`，如读取角色列表、保存世界书、解析导入的角色卡预览。
- **长耗时流式操作（Streaming）**：使用 FRB v2 `StreamSink<Event>` 向 Dart 侧推送增量事件：
  - **LLM 生成流**：`stream_chat_completion(req: GenerateRequest, sink: StreamSink<ChatStreamEvent>)`
    - 事件类型：`Started { job_id }`、`ReasoningDelta(String)`、`ContentDelta(String)`、`Usage(TokenUsage)`、`Completed { message_id }`、`Cancelled`、`Error(DuskError)`。
  - **同步进度流**：`run_sync(req: SyncRequest, sink: StreamSink<SyncProgressEvent>)`
    - 事件类型：`Scanning`、`Pulling { current, total, path }`、`Pushing { current, total, path }`、`ConflictDetected { count }`、`Reindexing`、`Finished(SyncSummary)`、`Error(DuskError)`。
- **协作式取消**：所有生成任务与同步任务均分配唯一 `job_id` 并绑定 `tokio_util::sync::CancellationToken`，Flutter 可随时调用 `cancel_job(job_id)` 立即中止底层 HTTP 流或同步上传，避免资源泄漏与无效 Token 扣费。

### 4.3 统一错误处理约定（`DuskError`）
Rust 侧在 FFI 入口**禁止 panic**，所有内部错误统一收敛为结构化 `DuskError` 暴露给 Dart：

```rust
pub enum DuskErrorCode {
    InvalidInput,
    NotFound,
    FormatUnsupported,
    FormatCorrupted,
    IoFailure,
    IndexCorrupted,
    NetworkTimeout,
    NetworkUnreachable,
    AuthFailed,
    RateLimited,
    ProviderError,
    SyncConflict,
    RegexUnsupported,
    RegexBudgetExceeded,
    Cancelled,
    InternalError,
}

pub struct DuskError {
    pub code: DuskErrorCode,
    pub message_key: String,        // 供 Flutter 查本地化文案的 i18n key
    pub detail: String,             // 面向排障的技术详情（已脱敏，绝不含密钥）
    pub retryable: bool,            // UI 据此决定是否展示"重试"按钮
}
```
> **注**：正则管线或世界书扫描遇到单条脚本不兼容/超预算时（见 [ST_COMPAT_SPEC.md](./ST_COMPAT_SPEC.md) §5），非致命场景将其作为诊断列表条目返回，仍复用 `DuskErrorCode::RegexUnsupported` / `DuskErrorCode::RegexBudgetExceeded` 分类并在脱敏后的 `detail` 中附带脚本 ID 与超限/不支持原因，确保 FFI 错误模型与兼容规范 1:1 对齐。

### 4.4 日志与脱敏
- Rust 在 `local/logs/` 下维护独立的**脱敏变更审计日志**（`config.json` + `audit_log.jsonl`，永不进入 `vault/`），通过 `api/logs.rs` 暴露策略读写、查询、清理与 JSONL 导出能力。
- **默认关闭，用户自选开启**：开启后记录角色/世界书/人设/预设/会话元数据/端点元数据/外观偏好等操作变更，支持按保留天数（不限 / 1 周 / 1 个月 / 3 个月）与按条数（不限 / 50 / 100 / 1000 / 自定义正整数）自动清理。
- **严禁敏感内容落盘**：对话正文、推理过程、作者注释正文、API Key、HTTP 鉴权头（`Authorization`、`x-api-key`、`Cookie`）及同步凭据在代码路径与脱敏过滤器双重拦截，严禁明文写入日志文件或 `DuskError.detail`。

### 4.5 辅助网络探测与原生平台桥接
- **厂商探测与一言拉取（Rust 独占网络层）**：`api/providers.rs` 提供 `list_provider_models`、`verify_provider_connection` 与 `fetch_hitokoto_quote`，遵循“Flutter 层不直连外部 HTTP”边界；`api/entities.rs` 提供 `put_blob_bytes` 供手写角色卡直接写入内容寻址头像。
- **零第三方依赖的原生桥接**：Android 端通过 `MethodChannel("top.mcxiaochen.dusktavern/platform")` 读取设备型号、Android 版本与系统构建号（含 HyperOS/MIUI 版本探测）并拉起 `ACTION_VIEW` 外链；桌面端回退至 Dart `Platform` 与系统打开命令。
- **自动构建号（`x.x.x+n`）**：CI 与 Release 工作流通过前置 `prepare-meta` 作业（`fetch-depth: 0`）执行 `git rev-list --count HEAD` 自动计算构建号 `n`（其余作业采用浅克隆 `fetch-depth: 1`），经 `--build-number` 与 `--dart-define=DUSK_BUILD_NUMBER=<n>` 注入各端产物与关于页展示。

---

## 5. 安全与凭据隔离设计

角色扮演客户端同时持有用户的 LLM API Key 与云端同步凭据（WebDAV / S3），必须与可同步业务数据严格隔离：

1. **存储隔离**：
   - API Key、自定义网关 Token、WebDAV 密码、S3 `SecretAccessKey` 仅存储在平台级安全存储中（Flutter 通过封装安全存储插件调用 Android Keystore / Windows DPAPI / Linux Secret Service）。
   - `vault/` 中保存的预设与同步配置模板**仅存非敏感标识**（如 `provider_profile_id`、`base_url`、`model_id`、`bucket`、`endpoint`），绝不包含任何密钥。
2. **运行时按需注入**：
   - 发起 LLM 请求或同步任务时，Flutter 从安全存储读取对应 `credential_ref` 的明文密钥，通过单次 FFI 请求参数传入 Rust 内存；请求结束后立即丢弃（配合 `zeroize` 清理敏感缓冲）。
3. **跨端导出安全**：
   - 导出角色卡、世界书或完整 Vault 备份包时，天然不包含任何用户密钥。

---

## 6. 依赖治理与 GitHub Actions CI/CD 蓝图

项目默认以 **GitHub Actions** 作为标准构建与验证环境，降低开发者本机交叉编译负担：

### 6.1 持续集成工作流（`.github/workflows/ci.yml`）
每次 Push（`main`）或 PR（`main` / `release/*`）先并行执行前置轻量门禁（`prepare-meta` 与两项许可门禁），全部通过后再并行执行代码质量检查与三端构建：
1. **License & Clean-Room Gate（前置强阻断，严格对齐 `AGENTS.md` §2）**：
   - **自动放行白名单**：`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`BSL-1.0`、`CC0-1.0`、`Unlicense`、`Unicode-3.0`。
   - **受限协议与例外登记**：`MPL-2.0` 不在自动放行列表中；仅在确无宽松替代品且保持文件级隔离（不将 MPL 源码混入本项目 MIT 文件）时经维护者人工审批放行。批准后须在 `rust/deny.toml` 的 `[[licenses.exceptions]]`（**严格仅写 `cargo-deny` 合法字段：包名/版本约束 `name` 与 `allow = ["MPL-2.0"]`，禁止写入未知自定义键以免 TOML 反序列化失败**）或仓库 Dart 许可审计白名单配置中登记；对应的隔离说明与维护者审批 PR 链接须写在 `rust/deny.toml` 同条目相邻注释中，并同步记录至独立审计台账（如 `docs/LICENSE_EXCEPTIONS.md`）。
   - **绝对禁止（CI 硬阻断）**：任何版本的 `GPL-*`、`AGPL-*`、`SSPL-*`、`BUSL-*`、静态链接 `LGPL-*` 及无明确许可证的依赖。
   - **SPDX 复合表达式判定规则**：
     - `A OR B`（多协议可选）：至少一个分支命中自动放行清单（或已登记审批例外）即通过，项目默认选用最宽松分支（如 `MIT OR Apache-2.0`、`Apache-2.0 OR GPL-3.0` 选用 `Apache-2.0`）。
     - `A AND B`（合取必须同时履行）：**全部**分支均须命中自动放行清单或已登记审批例外方可通过。
     - `A WITH Exception`（附加例外条款，如 `Apache-2.0 WITH LLVM-exception`）：仅当基础许可证 `A` 在放行清单内且该例外不引入传染性 Copyleft 义务时放行，并在 `deny.toml` / 审计脚本中显式列举允许的例外标识。
   - **执行工具**：Rust 端运行 `cargo deny check licenses advisories bans`；Flutter/Dart 端优先复用按 `app/pubspec.lock` 哈希缓存的 `~/.pub-cache` 运行仓库内置 Node 许可证审计脚本（缓存未命中时回退安装 Flutter SDK 填充缓存），发现未放行、黑名单或无法识别许可证立即阻断后续检查与构建。
2. **Rust Core Check**（与 Flutter Check、三端构建并行）：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test --workspace`（Linux 镜像存在 `clang` + `lld` 时自动启用快速链接）。
3. **Flutter App Check**（与 Rust Check、三端构建并行）：`dart format --output=none --set-exit-if-changed lib test`、`flutter analyze`、`flutter test`。
4. **Build Smoke Test**：前置元数据与许可门禁通过后，并行验证 Android arm64 Release APK（未配置签名密钥时自动回退 debug 签名）、Windows x64 ZIP、Linux x64 `tar.gz` 编译与打包链路畅通，并上传 14 天保留的 CI 产物；三端均启用按 `rust/` 源码与锁文件精确哈希缓存的 `dusk_core` 动态库产物，纯改 UI/Dart 时直接跳过 Rust 重编。整条 CI 须在所有检查与构建作业全部绿灯后方视为通过（`dev-channel.yml` 依赖整条 `CI` 为 `success`）。

### 6.2 自动化发布工作流（`.github/workflows/release.yml`）
当推送语义化版本标签（`v*.*.*`）或手动触发 `workflow_dispatch` 时，与 `ci.yml` 保持一致的前置许可门禁 + 并行质量检查与三端交叉编译策略，并跨工作流复用相同的 `dusk_core` 动态库与工具链缓存；`publish-release` 强制要求全部 4 项质量/许可门禁与 3 端构建均通过后方生成校验和并发布 GitHub Release：
- **Android（优先目标）**：使用 `cargo-ndk` 与 Runner 预装对齐的 NDK `27.3.13750724` 编译 `aarch64-linux-android`（后续可增补 `armv7` / `x86_64`），开启 Gradle Build Cache 与并行编译，打包 `DuskTavern-<ver>-android-arm64.apk`（及可选 `.aab`）。
- **Windows x64**：在 `windows-2022` Runner 编译 Rust `x86_64-pc-windows-msvc`（未改 Rust 时直接命中预编译 `dusk_core.dll` 缓存）+ Flutter Windows，打包便携压缩包 `DuskTavern-<ver>-windows-x64.zip`。
- **Linux x64**：在 `ubuntu-latest` Runner 编译 Rust `x86_64-unknown-linux-gnu` + Flutter Linux，打包 `DuskTavern-<ver>-linux-x64.tar.gz`（及后续 AppImage）。
- **校验和**：自动生成 `SHA256SUMS.txt` 与 `update-manifest.json` 附于 Release 页面。
- **缓存空间治理（`.github/workflows/cache-cleanup.yml`）**：在 PR 关闭或合并时自动清理该 PR 专属 Actions 缓存，防止累积触及 10 GiB 仓库缓存上限导致主干缓存被驱逐。

---

### 6.3 v0.2.0 新增模块与双通道更新流水线

- **Rust 核心新增模块（`rust/dusk_core/src/`）**：
  - `engine/model_catalog.rs` + `model_catalog_builtin.json`：内置 DeepSeek / OpenAI / Claude / Gemini / Qwen / GLM / Kimi / Grok / SiliconFlow 等主流模型正则匹配档案与默认计费。
  - `llm/reasoning.rs`：7 种思考/推理协议方言适配器（Auto / OpenAI Effort / OpenRouter / Qwen `enable_thinking` / GLM `thinking` / DeepSeek / None）。
  - `llm/github_avatar.rs`：关于页作者 GitHub 头像同步（7 天本地缓存于 `local/cache/avatars/`）。
  - `storage/usage_ledger.rs`、`storage/fonts.rs`、`storage/backup.rs`、`storage/storage_report.rs`：月度分片用量账本、本地字体导入管理（`skrifa` 解析）、`.dtbak` 备份与恢复（防路径穿越/Zip Bomb/冲突留档）、存储分布与安全孤立附件 GC。
  - `update/`（`manifest.rs`、`github.rs`、`mirror.rs`）：双通道更新检查与流式下载 SHA256 校验，预留零信任 CDN 镜像规范接口。
  - `api/{usage,fonts,backup,storage,update}.rs`：通过 FRB v2 暴露的强类型异步与流式 API。
- **CI 流水线扩展**：
  - 新增 `.github/workflows/dev-channel.yml`：`main` 分支 CI 成功后校验非 Debug 签名并更新滚动 `dev-latest` 预发布 Release 与 `update-manifest.json`。
  - `.github/workflows/release.yml`：同步生成并附带 `update-manifest.json`（`channel: "stable"`），Linux 压缩包内置 `dusktavern.png` 与 `.desktop` 文件。

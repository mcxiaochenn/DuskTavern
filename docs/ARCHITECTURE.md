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
│           │   ├── lifecycle.rs    # 核心初始化、健康检查、取消任务与心跳流
│           │   ├── entities.rs     # 角色/人设/世界书/预设 CRUD、CharX/PNG/外部预设导入导出、正则测试
│           │   ├── chat.rs         # 会话管理、消息分支、流式生成、群聊调度与 Prompt 预览
│           │   ├── providers.rs    # 模型列表拉取、API Key 验活、一言与作者头像拉取
│           │   ├── logs.rs         # 脱敏变更日志配置、查询、清理与导出
│           │   ├── sync.rs         # 同步能力探测、同步触发、进度流、设备管理与冲突中心
│           │   ├── usage.rs        # 模型目录、计费规则、月度预算与用量统计
│           │   ├── fonts.rs        # 系统字体扫描与用户字体导入
│           │   ├── backup.rs       # .dtbak 备份/恢复/自动备份策略与会话导出
│           │   ├── storage.rs      # 存储分布、缓存清理、索引压缩与孤立资源回收
│           │   ├── update.rs       # 双通道更新检查与 SHA-256 校验下载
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
│               ├── mod.rs          # 模块导出与职责索引
│               ├── backend.rs      # 对象安全异步 SyncBackend Trait、PutCondition、路径规范化与错误模型
│               ├── webdav.rs       # WebDAV 客户端（浅层 PROPFIND、默认并发 2 与 429/503 退避）
│               ├── s3.rs           # S3 兼容客户端（纯 Rust SigV4、ListObjectsV2 分页与条件写降级识别）
│               ├── probe.rs        # 4 步实时 CAS 能力探测与显式降级判定
│               ├── state.rs        # local/sync_state.json 原子基线与无 CAS 不可变清单/快照
│               ├── planner.rs      # 三方比对增量同步执行器（CAS 重试、取消与安全墓碑 GC）
│               ├── conflict.rs     # 非破坏性实体三方合并与聊天/群聊 4 步固定顺序合并
│               ├── gc.rs           # 设备确认记录与无墙钟依赖的安全墓碑回收
│               ├── envelope.rs     # 明文 envelope_version: 0 直通与 v0.4 E2EE 硬拦截
│               └── http_util.rs    # 共享 HTTP、编码、重试退避、XML 解析与密钥脱敏工具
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
├── scripts/                        # 仓库自动化与桌面打包脚本
│   ├── audit_dart_licenses.mjs     # Dart/Flutter 依赖许可审计（含回归测试）
│   ├── publish_pages.mjs           # 站点与渠道产物同步到 pages 分支（含大文件分片）
│   ├── gen_icons.mjs               # 品牌图标生成脚本
│   └── packaging/
│       ├── windows/dusktavern.iss  # Windows x64 Inno Setup 安装器脚本
│       └── linux/build_appimage.sh # Linux x64 单文件 AppImage 打包脚本
└── .github/
    └── workflows/                  # GitHub Actions 流水线
        ├── ci.yml                  # 许可门禁、Rust/Flutter 检查与三端 CI 打包（含安装器/AppImage）
        ├── release.yml             # 标签/手动发布：校验和、update-manifest 与 Release 发布
        ├── dev-channel.yml         # main CI 成功后更新 dev-latest 预发布与页面渠道
        ├── deploy-pages.yml        # 网站变更时构建并同步至 pages 分支
        ├── codegen.yml             # 云端 FRB v2 绑定生成与 Flutter 脚手架对齐
        └── cache-cleanup.yml       # PR 关闭后清理其专属 Actions 缓存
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
        Sync["sync/ (SyncBackend: WebDAV / S3 / Probe / State / Planner / Conflict / GC / Envelope)"]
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
- **长耗时流式操作（Streaming）**：使用 FRB v2 `StreamSink<Event>` 向 Dart 侧推送增量事件（实际 FFI：`stream_send_message(req: SendMessageRequestDto, sink: StreamSink<ChatStreamEventDto>)`、`stream_regenerate_swipe(req: RegenerateRequestDto, sink: StreamSink<ChatStreamEventDto>)`、群聊 `stream_group_chat_turn(req: GroupGenerateRequestDto, sink: StreamSink<ChatStreamEventDto>)`）：
  - **LLM 生成流**：事件 DTO 为 `ChatStreamEventDto`，`kind`（`ChatStreamEventKindDto`）取 `Started`、`ReasoningDelta`、`ContentDelta`、`Usage`、`Done`、`Error`；错误作为 `Error` 事件在流内返回，FFI 入口仍返回 `Ok(())`。
  - **同步进度流**：`start_sync(req: SyncRunRequestDto, sink: StreamSink<SyncProgressEventDto>)`
    - 事件 `kind`（`SyncProgressKindDto`）取 `Scanning`、`Pulling`、`Pushing`、`ConflictDetected`、`Reindexing`、`Finished`、`Cancelled`、`Error`，事件携带 `done` / `total` / `path` / `conflict_file` / `summary` / `error`；同步错误同样通过终态事件返回。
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
4. **Build Smoke Test**：前置元数据与许可门禁通过后，并行验证 Android arm64 Release APK（未配置签名密钥时自动回退 debug 签名）、Windows x64 便携 ZIP + Inno Setup 安装器 `.exe`、Linux x64 `tar.gz` + 单文件 `.AppImage` 编译与打包链路畅通，并上传 14 天保留的 CI 产物；三端均启用按 `rust/` 源码与锁文件精确哈希缓存的 `dusk_core` 动态库产物，纯改 UI/Dart 时直接跳过 Rust 重编。整条 CI 须在所有检查与构建作业全部绿灯后方视为通过（`dev-channel.yml` 依赖整条 `CI` 为 `success`）。

### 6.2 自动化发布工作流（`.github/workflows/release.yml`）
当推送语义化版本标签（`v*.*.*`）或手动触发 `workflow_dispatch` 时，与 `ci.yml` 保持一致的前置许可门禁 + 并行质量检查与三端交叉编译策略，并跨工作流复用相同的 `dusk_core` 动态库与工具链缓存；`publish-release` 强制要求全部 4 项质量/许可门禁与 3 端构建均通过后方生成校验和并发布 GitHub Release：
- **Android（优先目标）**：使用 `cargo-ndk` 与 Runner 预装对齐的 NDK `27.3.13750724` 编译 `aarch64-linux-android`（后续可增补 `armv7` / `x86_64`），开启 Gradle Build Cache 与并行编译，打包 `DuskTavern-<ver>-android-arm64.apk`。
- **Windows x64**：在 `windows-2022` Runner 编译 Rust `x86_64-pc-windows-msvc`（未改 Rust 时直接命中预编译 `dusk_core.dll` 缓存）+ Flutter Windows，打包便携压缩包 `DuskTavern-<ver>-windows-x64.zip` 与 Inno Setup 安装器 `DuskTavern-<ver>-windows-x64-setup.exe`。
- **Linux x64**：在 `ubuntu-latest` Runner 编译 Rust `x86_64-unknown-linux-gnu` + Flutter Linux，打包 `DuskTavern-<ver>-linux-x64.tar.gz` 与单文件 `DuskTavern-<ver>-linux-x86_64.AppImage`。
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

---

### 6.4 v0.3.0 新增同步引擎、FFI / 检查器 API 与桌面分发链路

- **Rust 同步模块拓扑（`rust/dusk_core/src/sync/`）**：
  - `mod.rs`：模块导出与职责索引；`backend.rs`：对象安全异步 `SyncBackend` Trait（`BoxFuture` 返回，不引入 `async-trait`）、`PutCondition`、`SyncConcurrencyMode::{NativeCas, ImmutableManifestLog, SingleWriterReadOnly}`、`RemoteObjectMeta`、`SyncBackendError` 与严格远端路径规范化。
  - `webdav.rs`：WebDAV 客户端（仅浅层 `PROPFIND Depth: 1`、命名空间无关 XML 解析、默认并发 2、`429`/`503` 退避并遵守 `Retry-After`）；`s3.rs`：S3 兼容客户端（纯 Rust AWS SigV4、`ListObjectsV2` 分页、Path-Style / Virtual-Host-Style、OSS 类条件写降级识别）。
  - `probe.rs`：4 步在线 CAS 能力探测（含弱 ETag、忽略 `If-Match`、拒绝条件头等降级判定与探测对象清理）；`http_util.rs`：共享 HTTP 客户端（禁用自动重定向）、URL/编码工具、重试退避、XML 解析与密钥脱敏工具。
  - `state.rs`：`local/sync_state.json` 原子基线与无 CAS 的不可变清单/快照聚合（`DeviceDeltaManifest`、`manifest_object_path`、`snapshot_object_path`、`merge_device_manifests`）；`planner.rs`：三方比对增量同步执行器 `run_sync`（CAS 重试、协作式取消、`SyncProgressEvent` 与 `SyncRunSummary`）。
  - `conflict.rs`：普通实体三方合并与聊天/群聊严格 4 步合并（`merge_entity_three_way`、`merge_chat_bundle`、`merge_group_chat_bundle`、`write_conflict_archive`）；`gc.rs`：设备确认记录与无墙钟依赖的安全墓碑回收（`can_physically_gc_tombstone`、`revoke_sync_device`）；`envelope.rs`：明文 `envelope_version: 0` 直通，并对 `encryption.enabled == true`、`envelope_version > 0` 或 `DSKE1` 魔数载荷直接以 `FormatUnsupported` 拒绝。
- **v0.3 新增 FFI API（`rust/dusk_core/src/api/`，Dart 绑定位于 `app/lib/src/rust/api/`）**：
  - `api/sync.rs`：`probe_sync_backend`、`start_sync`、`list_sync_devices`、`revoke_sync_device`、`list_conflicts`、`get_conflict_detail`、`resolve_conflict`；相关 DTO 包括 `SyncEndpointDto`、`BackendCapabilityDto`、`SyncRunRequestDto`、`SyncProgressEventDto`、`SyncRunSummaryDto`、`SyncDeviceDto`、`ConflictSummaryDto`、`ConflictDetailDto`、`ConflictResolutionDto`。
  - `api/chat.rs`：群聊 `list_group_chats`、`create_group_chat`、`get_group_chat`、`update_group_chat_meta`、`delete_group_chat`、`append_group_user_message`、`stream_group_chat_turn`，以及只读无副作用的 `preview_chat_prompt`；相关 DTO 包括 `GroupChatMetaDto`、`GroupChatTreeDto`、`GroupMemberDto`、`GroupGenerateRequestDto`、`PromptPreviewRequestDto`、`PromptInspectionDto`。
  - `api/entities.rs`：`.charx` 导出 `export_character_charx`、外部预设 JSON 导入导出 `import_external_preset_json` / `export_external_preset_json`、正则沙盒测试 `test_regex_script`、仅展示正则批量投影 `apply_display_regex_batch`；相关 DTO 包括 `ExportCharxResultDto`、`ImportPresetResultDto`、`RegexScriptDto`、`RegexTestResultDto`、`DisplayRegexBatchResultDto`、`EngineDiagnosticDto`。
  - 检查器其余 DTO：`AssembledMessageDto`、`PromptTokenBreakdownDto`、`ActivatedWorldInfoDto`、`SuppressedTemporalDto`；`PromptInspectionDto` 携带 `assembled_messages`、`token_breakdown`、`world_info_activated`、`world_info_skipped_budget`、`world_info_suppressed_temporal`、`diagnostics` 与 `resolved_speaker_id/name`。
- **桌面三栏工作台与实时 Prompt 检查器（Flutter）**：`app/lib/features/chat/chat_screen.dart` 在宽屏渲染「会话/群成员侧栏 + 对话舞台 + 右侧检查器」三栏工作台（`_ChatWorkbench`、`_WorkbenchSidebarFrame` 与 `_WorkbenchInspectorFrame`），窄屏改为从顶栏打开模态检查器；`app/lib/features/chat/widgets/prompt_inspector_panel.dart` 通过 `previewChatPrompt` 只读展示「Token 分布 / 世界书与正则 / 最终提示词」三个标签页，并对预算裁剪、时效抑制与诊断告警做可视化标记。
- **Windows x64 Inno Setup 安装器链路（`scripts/packaging/windows/dusktavern.iss`）**：脚本支持 `/DAppVersion`、`/DSourceDir`、`/DOutputDir`、`/DOutputBaseFilename`、`/DIconFile` 与可选 `/DChineseLanguageFile` 参数；`PrivilegesRequired=lowest` 以当前用户权限安装到用户态 `{autopf}\DuskTavern`，创建开始菜单快捷方式与默认不勾选的桌面快捷方式（`desktopicon` 任务），`[UninstallDelete]` 仅删除安装目录内应用文件，绝不删除 `%APPDATA%` 下的用户数据目录（`vault/` 与 `local/`）。`ci.yml` 的 `build-windows-x64` 在 `windows-2022` 上定位 `C:\Program Files (x86)\Inno Setup 6\ISCC.exe`（缺失时经 Chocolatey 兜底安装），仅当 `ChineseSimplified.isl` 真实存在时才传入 `/DChineseLanguageFile`，产出 `DuskTavern-ci-windows-x64-setup.exe`，与便携 `DuskTavern-ci-windows-x64.zip` 一并上传（artifact：`dusk-tavern-windows-x64-setup` / `dusk-tavern-windows-x64-zip`）。
- **Linux x64 AppImage 链路（`scripts/packaging/linux/build_appimage.sh`）**：接收 `<bundle_dir> <output_appimage_path>`，校验 `dusk_tavern` 可执行文件与 `lib/libdusk_core.so` 后组装 `DuskTavern.AppDir`（完整 Flutter bundle + `AppRun` + `dusktavern.desktop` + 根目录/`.DirIcon` 与 `hicolor/512x512/apps` 图标），再以 `ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1` 调用 CI 下载并经 `sha256sum -c` 校验的固定版本 `appimagetool-x86_64.AppImage`（1.9.1），最终校验产物为非空 ELF 可执行文件；`ci.yml` 的 `build-linux-x64` 产出 `DuskTavern-ci-linux-x64.tar.gz` 与 `DuskTavern-ci-linux-x86_64.AppImage`（artifact：`dusk-tavern-linux-x64-tar-gz` / `dusk-tavern-linux-x64-appimage`）。
- **Release 与 Dev 渠道产物链路**：`release.yml` 产出并校验 5 份文件（Android APK、Windows `zip` + `-setup.exe`、Linux `tar.gz` + `.AppImage`；artifact：`release-android-arm64`、`release-windows-x64`、`release-windows-x64-setup`、`release-linux-x64`、`release-linux-x64-appimage`，汇总于 `release-checksums`），生成 `SHA256SUMS.txt` 与 `update-manifest.json`（`stable` / `dev` 通道）随 Release 发布；`dev-channel.yml` 在 `main` CI 成功后下载全部 CI 产物、拒绝 Debug 签名 APK、更新滚动 `dev-latest` 预发布并同样生成 5 项 `update-manifest.json`，再经 `scripts/publish_pages.mjs` 同步站点与渠道产物到 `pages` 分支。
- **同平台多打包形态的确定性选择**：`rust/dusk_core/src/update/manifest.rs` 的 `select_asset_for_platform` 先按 `platform` + `arch` 过滤，再按 `asset_form_rank` 与文件名升序取最小项——便携归档（`.apk` / `.zip` / `.tar.gz`）优先级 0，安装器与单文件（`.exe` / `.AppImage`）优先级 1，未知后缀优先级 2，因此同平台同时存在 `zip` + `setup.exe` 或 `tar.gz` + `.AppImage` 时选择结果确定且不受清单顺序影响；`scripts/publish_pages.mjs` 的 `detectPlatformArch` 已将 Windows `.zip`/`.exe` 识别为 `windows/x64`、Linux `.tar.gz`/`.AppImage` 识别为 `linux/x64`。

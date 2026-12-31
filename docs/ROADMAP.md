# DuskTavern 分阶段路线图与交付标准（Roadmap）

本文档规划 **DuskTavern（暮光酒馆）** 从仓库奠基到多端稳定发布的分阶段里程碑，明确每阶段的核心目标、可量化验收标准（Acceptance Criteria）以及 **GitHub Actions CI/CD** 自动化构建产物矩阵。

---

## 阶段总览

| 阶段 | 代号 / 主题 | 核心目标 | 状态 |
| :--- | :--- | :--- | :---: |
| **Round 1** | 治理与规范奠基 | 初始化仓库、MIT 净室红线、架构/视觉/存储同步/ST 兼容文档定稿 | ✅ 已完成 |
| **Round 2** | 工程脚手架与 CI 基线 | Flutter + Rust FRB v2 空壳跑通、Dusklight 主题体系、CI 门禁与多端冒烟构建 | ✅ 已完成 |
| **v0.1** | 单人本地畅玩 MVP | Android 优先可用：角色卡 V2/V3 与 `.charx` 导入、世界书基础、宏、三厂商 SSE、本地文件库+索引 | ✅ 已完成 |
| **v0.1.1** | 易用性、诊断隔离与体验打磨 | API Key 验活/预设/自动拉模型、手写与编辑角色卡、脱敏变更日志、隐藏开发者选项、关于页（一言+设备信息）、移动端聊天布局与安全键盘修复 | ✅ 已完成 |
| **v0.2** | 体验升级版 | 双通道自动更新与 CDN 预留规范、外观二级菜单与动态取色、液态/毛玻璃、SVG 深浅双图标、模型目录与思考/上下文、用量统计、排版字体与分色、备份与存储管理、动效与侧滑返回 | ✅ 已完成 |
| **v0.3** | 多端同步、基础群聊与深度兼容 | WebDAV / S3 双向增量同步 + 冲突中心、基础双角色/群聊调度、CharX 导出、递归世界书、正则管线、Prompt 编排、桌面安装器/AppImage | ✅ 已完成（待真机 / 真实云存储验收） |
| **v0.4** | 高阶群聊、E2EE 与全平台打磨 | 群聊高阶模式、可选客户端 E2EE、变量宏、多语言、高刷性能基准与 macOS/iOS CI 扩展 | 📅 规划中 |

---

## Round 1：治理与架构文档奠基（已完成）

### 交付范围
- 初始化 Git 仓库（`main` 分支）与根目录规范文件（`LICENSE`、`README.md`、`AGENTS.md`、`.gitignore`、`.editorconfig`）。
- 完成 5 份核心工程与协议文档（`ARCHITECTURE.md`、`DESIGN_SYSTEM.md`、`DATA_AND_SYNC_SPEC.md`、`ST_COMPAT_SPEC.md`、`ROADMAP.md`）。

### 验收标准
- [x] 严格零业务源码、零构建命令，所有架构选型（`top.mcxiaochen.dusktavern`、`Riverpod + go_router`、FRB v2、E2EE 信封预留）获项目负责人确认。
- [x] MIT 净室开发红线与依赖白名单写入 `AGENTS.md`。

---

## Round 2：工程脚手架与 CI 自动化基线

### 交付范围
1. 初始化 Rust Workspace（`rust/Cargo.toml`、`rust/deny.toml`、`rust/dusk_core/`）与 Flutter 应用（`app/`，包名 `top.mcxiaochen.dusktavern`）。
2. 打通 `flutter_rust_bridge` v2 最小异步调用与 `StreamSink` 心跳演示。
3. 落地 Dusklight Glass 基础 Design System（深/浅双主题 Token、`DuskRadius.squircle`、`DuskGlassSurface` 含 3 档画质降级切换）与 `go_router` 响应式导航骨架。
4. 建立 `.github/workflows/ci.yml` 与 `.github/workflows/release.yml` 初始流水线。

### 验收标准
- [x] GitHub Actions `ci.yml` 全绿通过：Rust `cargo-deny` 许可审计 + Dart 许可审计零 GPL/AGPL 违规。
- [x] Rust `cargo fmt` / `clippy` / `test` 与 Flutter `format` / `analyze` / `test` 全部通过。
- [x] CI 自动产出可安装运行的空壳产物：Android arm64 Release APK（未配置签名密钥时回退 debug 签名）、Windows x64 ZIP、Linux x64 `tar.gz`。

---

## Milestone v0.1：单人本地畅玩 MVP

### 核心功能
- **核心引擎（Rust）**：
  - 本地 `vault/` 原子文件读写、`blobs/` 内容寻址存储与可重建 SQLite FTS5 索引（`local/index.db`）。
  - PNG `tEXt`（V2 `chara` / V3 `ccv3`，含 `iTXt` 兜底）、JSON 角色卡导入导出，以及 `.charx` 导入（含路径穿越与 Zip Bomb 防护），无损保留未知 `extensions`。
  - 基础世界书引擎（常驻、主/次关键词、大小写/全词、扫描深度、优先级排序与 Token 预算）。
  - 核心宏展开器（`{{char}}`、`{{user}}`、`{{persona}}`、`{{time}}`、`{{random::}}`、`{{roll:}}` 等）。
  - OpenAI 兼容 / Google Gemini / Anthropic Claude 三大原生 SSE 流式客户端 + 随时中断取消。
- **界面层（Flutter — Dusklight Glass）**：
  - 角色库网格/列表、标签与全文搜索、一键导入 PNG/JSON/CharX 角色卡。
  - User 人设、采样与提示词预设及基础 API 配置（API Key 仅存系统安全存储）。
  - 沉浸式对话舞台：流式 Markdown 渲染、Swipe 候选回复、编辑/删除/重新生成、分支切换、作者注释。
  - 外观设置：深/浅模式切换 + 毛玻璃 3 档画质降级开关（完整 / 均衡 / 低开销）。

### 验收标准
- [x] 从 0 导入真实社区 PNG V2/V3 与 `.charx` 角色卡并导出 PNG 后，`extensions` 字段字节级语义无丢失且路径穿越/Zip Bomb 被拦截（单元测试覆盖）。
- [x] 手动删除 `local/index.db` 后重启应用，可在无损状态下自动从 `vault/` 完整重建全部角色、世界书与对话索引。
- [ ] Android 中端机开启 500+ 条长对话快速滑动：低开销模式下帧率稳定贴近屏幕刷新率，无逐气泡 `BackdropFilter` 违例（100 条消息 Widget 性能护栏自动化测试已通过，待真机实测）。
- [x] OpenAI 兼容 / Gemini / Claude 均能正常流式输出并在生成途中立即中止连接（本地 mock SSE 集成测试全通过，待真机实测线上厂商）。
- [ ] GitHub Actions 自动产出 `v0.1.0` Release（Android arm64 APK + Windows x64 + Linux x64 + `SHA256SUMS.txt`；CI 产物构建与签名门禁已绿灯，待真机冒烟后推送 `v0.1.0` Tag）。

---

## Patch v0.1.1：易用性增强、脱敏日志与移动端体验修复

### 核心变更
- **模型配置提效（Rust + Flutter）**：内置 11 个常用厂商端点预设（OpenAI / DeepSeek / Gemini / Claude / OpenRouter / 硅基流动 / 阿里云百炼 / 智谱 / Moonshot / xAI / Ollama），新增 Rust 侧模型列表自动拉取（可搜索选择）与 API Key 连通性验活。
- **手写与编辑角色卡**：支持在角色库直接新建手写角色卡（`/gallery/new`）与编辑已有角色卡（`/gallery/:charId/edit`），通过 `put_blob_bytes` 写入本地内容寻址头像并无损保留社区 `extensions` 与世界书绑定。
- **设置普通化与隐藏开发者选项**：移除主设置页的运行时诊断卡片，收拢至 `/settings/developer`（关于页连点版本号 7 次解锁，可随时关闭重新隐藏）；全局说明文案简化为面向普通用户的一句话表达。
- **本机脱敏变更日志（`/settings/logs`）**：默认关闭，开启后在 `local/logs/` 记录全量变更操作（严格不含对话正文与 API Key），支持按时间（不限/1 周/1 个月/3 个月）与按条数（不限/50/100/1000/自定义）自动清理及 JSONL 导出。
- **关于页与自动构建号**：新增 Dusklight Glass 风格关于页（`/settings/about`），集成一言（Hitokoto）API 动态寄语与离线回退、原生设备/OS 信息卡片、作者与开源许可入口；CI/Release 自动按仓库 commit 数维护 `x.x.x+n` 构建号。
- **移动端交互修复**：修复对话页消息操作栏按钮纵向堆叠与短气泡拉宽异常；收敛安全键盘范围，仅 API Key 启用密码键盘，Base URL 与模型 ID 恢复正常键盘。

---

## Milestone v0.2：体验升级版

### 核心功能
- **双通道自动更新与 CDN 预留规范**：`stable`（SemVer）与 `dev`（滚动 `dev-latest` 预发布 Release）双通道检查；Android 应用内流式下载 + SHA256 校验 + 调起系统安装器；桌面端提示并跳转 Release 页；`docs/UPDATE_SPEC.md` 预留零信任三方 CDN 镜像规范（暂不实现）。
- **外观二级菜单、动态取色与可调玻璃**：拆分 `/settings/appearance`（主题 / 玻璃 / 排版 / 动效 / 图标）；基于 HCT 保持 Dusklight 明度阶梯的壁纸/系统动态取色与自定义种子色；支持毛玻璃与仿 iOS 液态玻璃（Impeller GLSL 真折射 + Skia FakeLiquid 优雅降级）、通透度/模糊/折射滑块与开发者「玻璃实验室」。
- **排版、字体导入与动作/言语分色**：跨平台扫描系统字体与导入 TTF/OTF（`local/fonts/`）；支持字号、UI 缩放、行距、段距、字距、气泡/扁平布局、宽度、头像与 Token 徽标；`*动作*` 与引号言语独立配色并自动保障 WCAG 对比度。
- **动效优化与侧滑返回手势**：统一动效 Token 与等级，支持可调触发宽度的侧滑返回与 Android 14+ 预测性返回；Tab 淡入过渡、子页共享轴、角色库交错入场、头像 Hero、新消息入场与按压回弹。
- **品牌 SVG 双图标、关于页勘误与角色页菜单**：原创 SVG 深浅双图标、Android 13 单色主题图标与 `activity-alias` 手动切换；关于页作者灰字勘误为 `@mcxiaochenn` 并同步 GitHub 头像（7 天本地缓存）；角色库顶栏合并为「新增」弹出菜单。
- **模型目录、思考/上下文配置与用量统计**：按正则 + `host_hint` + 优先级内置主流模型档案；`PresetData` 增量支持 `reasoning`/`context`（7 种思考方言适配，旧预设 `content_hash` 不变）；按月分片 `local/usage/ledger-YYYY-MM.jsonl` 用量账本、缓存/思考 token 计价、月度预算提醒、图表统计与单会话用量弹窗。
- **备份导入导出与存储占用管理**：`.dtbak` 备份包（安全防护、合并冲突留档 `vault/conflicts/`、覆盖前快照回滚、定时自动备份、单会话导出 Markdown/JSONL）与存储分布/孤立资源 dry-run 清理/索引压缩。

### 验收标准
- [x] Rust `cargo fmt` / `clippy` / `test` / `cargo-deny` 与 Flutter `format` / `analyze` / `test` / Dart 许可审计全绿。
- [x] 旧预设 JSON 往返序列化 `content_hash` 不变；7 种思考方言请求体快照测试通过。
- [x] `.dtbak` 路径穿越 / Zip Bomb / SHA256 篡改被拦截，合并冲突保留副本，孤立 blob 清理保护墓碑与 `conflicts/`。
- [x] 长对话 `chat_stage_guardrail_test` 持续通过（零逐气泡 `BackdropFilter`）；更新检查拒绝降级且严格校验域名白名单与 SHA-256 完整性。
- [ ] PR 云端 CI 全绿合入 `main`，通过 `dev-latest` / `gh run download` 完成真机验收后推送 `v0.2.0` Tag。

---

## Milestone v0.3：多端增量同步、基础群聊与深度 ST 兼容

### 核心功能
- **多端增量同步引擎（Rust + UI）**：
  - 落地 `SyncBackend` 的 **WebDAV**（含坚果云限流退避与 NAS/Alist 适配）与 **S3 兼容存储**（R2 / MinIO / OSS / AWS S3）双向增量同步。
  - 三方比对增量规划、不可变 `blobs/` 去重传输、`messages.jsonl` 按 `UUIDv7 + HLC` 行级自动合并（仅同 `message_id` 内容分叉时保留为分支或候选回复，避免频繁生成整文件 `.conflict`）。
  - 同步设置页、实时进度流展示与「冲突中心」可视化差异处理界面。
- **基础双角色与群聊调度（与同步同阶段交付）**：
  - 支持双角色及多角色群聊创建、成员顺序调整、启用/静音开关与发言倾向（`talkativeness`）配置。
  - 落地 `natural`（自然提及/权重）、`list`（列表轮询）与 `manual`（手动点名）三种基础发言调度引擎及 `swap` 单视角提示词拼装。
- **深度 SillyTavern 生态兼容**：
  - `.charx`（ZIP + `card.json` + `assets/`）完整导出补齐（衔接 v0.1 已落地的安全导入能力）。
  - 世界书正则关键词、多级递归扫描与时效状态（`sticky` / `cooldown` / `delay`）及 `probability` 概率触发。
  - 完整作用域正则管线（用户输入 / AI 输出 / 仅展示 / 仅提示词 / 深度范围）。
  - 可视化 Prompt Manager（块顺序拖拽与启用控制）与外部预设 JSON 导入导出。
- **桌面端效率增强**：
  - 完整三栏工作台布局 + 右侧实时检查器（命中世界书条目、Token 分布、最终 Prompt 预览）。
- **桌面分发与 CI 产物**：
  - Windows x64 Inno Setup 安装器（`PrivilegesRequired=lowest` 免管理员安装到用户态目录、开始菜单与可选桌面快捷方式、卸载只删应用文件不删用户数据）与 Linux x64 单文件 AppImage（CI 固定 `appimagetool` 1.9.1 并校验 SHA256，以 `APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64` 适配无 FUSE Runner）。
  - CI / Release / `dev-latest` 渠道产物与 `update-manifest.json` 同步纳入 `.exe` 与 `.AppImage`；`select_asset_for_platform` 对同平台多形态产物（便携归档优先、其次安装器/AppImage、最后未知后缀，同级按文件名排序）做确定性选择。

### 验收标准
- [ ] Android 与 Windows/Linux 双端同时离线续写或编辑同一会话后联网同步：`messages.jsonl` 按 `UUIDv7 + HLC` 自动完成行级合并，不产生冗余整文件 `.conflict`；同 `message_id` 分叉完整保留为分支/候选回复，冲突中心可正确裁决普通实体冲突。（行级合并、分支保留与冲突裁决引擎已由 `sync_state_and_conflict_test` / `sync_three_way_merge_test` 等单元测试覆盖；双端真机离线续写联调待真机验收）
- [ ] 双角色及 3~4 人群聊场景下，自然提及触发、列表轮询、手动点名与静音跳过行为严格符合 `ST_COMPAT_SPEC.md` 定义，且群聊会话可跨端增量同步。（调度与存储/恢复由 Rust `group_chat_engine_test` 覆盖、群聊 4 步合并由 `sync_state_and_conflict_test` 覆盖、Flutter 群聊组件测试覆盖创建与成员管理；跨端真机同步待真机 / 真实云存储验收）
- [ ] 针对坚果云 / MinIO / Cloudflare R2 完成端到端同步集成测试，增量修改单条消息时不重复上传未变更的头像与历史聊天文件。（Mock 后端、CAS 探测降级与不可变清单单元测试已覆盖；真实云存储端到端实测待真实云存储 / 真机验收）
- [x] `.charx` 导出与世界书递归/时效/正则管线均具备独立净室单元测试套件（覆盖边界与防环逻辑）。（`formats_card_test` 覆盖 CharX 导出/往返/防穿越与 Zip Bomb，`engine_pipeline_test` 覆盖递归防环、时效与概率，`regex_pipeline_test` 覆盖双路径安全预算与展示/提示词隔离）

> **v0.3 验收状态**：核心代码已合入 `main` 且 CI 流水线全绿；同步引擎、群聊调度、CharX 导出、世界书与正则管线均具备净室单元测试，Windows 安装器 / Linux AppImage 打包链路已接入 CI。尚需在 Android / Windows / Linux 真机与真实云存储（坚果云 / MinIO / Cloudflare R2）完成端到端验收后推送 `v0.3.0` Tag。

---

## Milestone v0.4：高阶群聊、可选 E2EE 与全平台打磨

### 核心功能
- **群聊高阶增强**：
  - 补齐 `join` 联合设定拼装模式、角色卡 `group_only_greetings` 群聊专属首句支持与更丰富的群聊轮次/回复控制。
- **客户端端到端加密（E2EE）**：
  - 激活 `DATA_AND_SYNC_SPEC.md` 预留的 `envelope_version: 1`（`Argon2id` + `XChaCha20-Poly1305`），支持一键开启同步内容全链路加密。
- **进阶扩展与体验打磨**：
  - 会话级/全局状态变量宏（`{{setvar}}` / `{{getvar}}` / `{{addvar}}`）与分支变量回溯。
  - 完整中英双语国际化（`zh-CN` / `en-US`）与无障碍审查（WCAG AA / Reduced Motion）。
  - 中端安卓真机性能剖析与内存占用专项优化。
  - 扩展 GitHub Actions 支持 macOS（Universal / arm64）与 iOS（未签名 IPA 供自签测试）CI 构建。

### 验收标准
- [ ] 启用 E2EE 后，云端 WebDAV / S3 侧任意拉取的文件均为不可读密文信封，跨端输入正确主口令可完整还原同步。
- [ ] 群聊 `join` 模式与群聊专属开场白运行正常，变量宏在分支切换时能准确回溯状态。
- [ ] 全平台 CI 构建矩阵稳定绿灯，发布正式版变更日志与迁移指南。

---

## GitHub Actions CI 产物规划矩阵

| 目标平台 | Runner 环境 | 架构 / 产物格式 | 引入阶段 |
| :--- | :--- | :--- | :---: |
| **许可证与静态门禁** | `ubuntu-latest` | `cargo-deny` + Dart 许可审计 + `clippy` + `flutter analyze` + 单测 | Round 2 |
| **Android（优先）** | `ubuntu-latest` | `arm64-v8a` APK（主推）/ AAB（发布可选） | Round 2 |
| **Windows 桌面** | `windows-2022` | `x86_64` 便携 ZIP（`DuskTavern-<ver>-windows-x64.zip`）+ Inno Setup 安装器 `.exe`（`DuskTavern-<ver>-windows-x64-setup.exe`） | Round 2 / v0.3 |
| **Linux 桌面** | `ubuntu-latest` | `x86_64` 便携 `tar.gz`（`DuskTavern-<ver>-linux-x64.tar.gz`）+ 单文件 `.AppImage`（`DuskTavern-<ver>-linux-x86_64.AppImage`） | Round 2 / v0.3 |
| **macOS / iOS** | `macos-latest` | macOS `.dmg` / iOS 归档（社区自签） | v0.4 |

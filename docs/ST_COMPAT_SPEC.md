# DuskTavern SillyTavern 公开数据格式兼容规范

本文档基于 **公开数据格式规范**（Character Card V2 / V3、CharX 公开容器规范、通用 Lorebook JSON 结构及各模型厂商公开 API 文档），以 **MIT Clean-Room（净室实现）** 原则定义 DuskTavern 的数据导入/导出兼容范围与 `v0.1` / `v0.3` / `v0.4` 分阶段交付边界（`v0.2` 为体验升级版，未变更兼容协议范围）。

> [!IMPORTANT]
> 本规范涉及的所有编解码器、触发引擎、宏展开器与正则管线均按公开标准独立设计实现，**严禁**参考或搬运任何 GPL / AGPL 项目的源码实现。

---

## 1. 分阶段兼容总览矩阵

| 能力域 | 子项 | v0.1 (MVP) | v0.3 (同步/基础群聊/兼容) | v0.4 (高阶群聊与完善) |
| :--- | :--- | :---: | :---: | :---: |
| **角色卡格式** | PNG `tEXt` chunk（V2 `chara` / V3 `ccv3`）导入导出 | ✅ | ✅ | ✅ |
| | 原始 JSON（V2 / V3）导入导出 | ✅ | ✅ | ✅ |
| | `.charx`（ZIP + `card.json` + `assets/`）导入（含路径穿越与 Zip Bomb 防护） | ✅ | ✅ | ✅ |
| | `.charx`（ZIP + `card.json` + `assets/`）导出 | ⏳ 留待 v0.3 | ✅ | ✅ |
| | 未知 `extensions` 字段无损往返保留 | ✅ | ✅ | ✅ |
| **世界书 (World Info)** | 常驻（Constant）与主关键词触发 | ✅ | ✅ | ✅ |
| | 次级关键词逻辑（`AND_ANY`/`AND_ALL`/`NOT_ANY`/`NOT_ALL`） | ✅ | ✅ | ✅ |
| | 大小写敏感、全词匹配、扫描深度、优先级排序、Token 预算 | ✅ | ✅ | ✅ |
| | 正则关键词 `/pattern/flags`、多级递归扫描与防循环保护 | ⏳ 基础开关 | ✅ | ✅ |
| | 时效状态（Sticky / Cooldown / Delay）与概率触发 | ❌ | ✅ | ✅ |
| **宏系统 (Macros)** | 核心身份与内容宏（`{{char}}` / `{{user}}` / `{{persona}}` 等） | ✅ | ✅ | ✅ |
| | 时间、随机与骰子宏（`{{time}}` / `{{random::}}` / `{{roll:}}`） | ✅ | ✅ | ✅ |
| | 会话级/全局状态变量宏（`{{setvar}}` / `{{getvar}}` 等） | ❌ | ❌ | ✅ |
| **正则管线 (Regex)** | 作用域正则（用户输入 / AI 输出 / 仅展示 / 仅提示词 / 深度范围） | ❌ | ✅ | ✅ |
| **预设与提示词** | 标准 Prompt 块顺序组装与基础采样参数 | ✅ | ✅ | ✅ |
| | 可视化 Prompt Manager 拖拽编排与外部预设 JSON 导入导出 | ⏳ 基础导入 | ✅ | ✅ |
| **对话与群聊** | 单角色对话、Swipe 候选回复、树形分支、作者注释（Author's Note） | ✅ | ✅ | ✅ |
| | 基础双角色与群聊调度（自然顺序 / 列表轮询 / 手动点名 / 发言倾向 / 静音 / `swap`） | ❌ | ✅ | ✅ |
| | 群聊高阶模式（`join` 联合设定拼装 / `group_only_greetings` 群聊首句） | ❌ | ⏳ 预留字段 | ✅ |

---

## 2. 角色卡兼容规范（V2 / V3 / CharX）

### 2.1 PNG 元数据块读写规则
依据公开 PNG 规范与 Character Card V2 / V3 规范：
- **读取优先级**：扫描 PNG 全部 `tEXt` chunk（后续兼容 `iTXt` UTF-8 兜底）：
  1. 若存在关键词 `ccv3`，优先将其 Base64（UTF-8）内容解码为 V3 JSON。
  2. 否则查找关键词 `chara`，将其 Base64（UTF-8）内容解码为 V2 JSON（若为无 `spec` 包裹的早期 V1 扁平字段，自动平滑提升映射至内部统一结构）。
- **导出策略（PNG 双块与 V2 投影规则）**：
  - `ccv3` chunk 写入完整 Character Card V3 JSON（`spec: "chara_card_v3"`, `spec_version: "3.0"`）。
  - 提供「兼容写入 V2 `chara` 回填块（backfill）」选项（默认开启）：写入 `chara` 时**必须输出严格合法的 Character Card V2 投影 JSON（`spec: "chara_card_v2"`, `spec_version: "2.0"`），严禁把原始 V3 JSON 直接塞入 `chara`**。
  - **V3 → V2 投影降级说明与用户警告**：V2 规范不支持多资产数组（`assets`，仅保留主头像图）、`nickname`、`group_only_greetings`、`creation_date` / `modification_date` 及 V3 专属世界书装饰器（decorators）。当卡片包含上述非空字段并启用双块导出时，导出面板必须向用户展示非阻断降级清单警告（提示旧版 V2 客户端读取 `chara` 时将丢失这些字段，而 V3 客户端读取 `ccv3` 无损）。若卡片高度依赖 V3 专属语义无法有意义投影（或用户关闭 V2 回填开关），则**省略 `chara` chunk，仅写入 `ccv3`**。
  - 若原卡包含嵌入的 `character_book`（世界书），导入时自动提取为关联的独立 `WorldInfo` 实体并记录绑定关系，导出时重新内嵌回 `character_book`。
- **Fixture 测试要求**：Rust 核心层必须维护 V2 单块、V3 单块、V3+V2 双块及含未知 `extensions` 的 PNG/JSON fixture 单元测试集，验证：(1) 导入优先级 `ccv3 > chara`；(2) 双块导出后 V2 解析器读 `chara` 合法且 V3 解析器读 `ccv3` 无损；(3) V3 专属字段触发精确降级警告；(4) 未知 `extensions` 往返字节语义零丢失。

### 2.2 `.charx` 容器规范（v0.1 支持导入 / v0.3 补齐导出）
- 本质为标准 ZIP 归档，根目录含 `card.json`（符合 V3 Schema）与 `assets/` 资源目录。
- **v0.1 导入**：解析 `card.json` 中的 `assets` 数组，将图片/图标/背景等二进制资源流式哈希后去重写入 `vault/blobs/`；硬性拦截任何路径穿越（`../`、反斜杠、绝对路径、符号链接）与超出解压体积上限（默认单文件 `32 MiB` / 总解压 `128 MiB`，流式有界校验、不轻信 ZIP header 声明体积，防 Zip Bomb）的恶意压缩包。
- **v0.3 导出**：从 `vault/blobs/` 按需回填 `assets/<type>/<name>.<ext>` 并打包为标准 `.charx`（`card.json` 符合 V3 Schema）：若角色设有头像但缺少 `icon/main` 资产声明则自动补齐；资产路径段经安全清洗（阻断 `/`、`\`、`..`、控制字符与 Windows 保留设备名）并按 `_2`、`_3` 后缀做大小写不敏感去重；同步重写 `data.assets[*].uri` 为 `embeded://assets/...`，保留外链 `http(s)://` 资源引用、内嵌 `data.character_book` 与未知 `data.extensions`；导出结果返回 `warnings` 与 `asset_count`（缺失 blob 时显式报错），并保证产物可通过 `import_charx_bytes` 校验。

### 2.3 未知字段无损保留（Round-Trip Preservation）
- 所有未在核心结构中显式建模的字段（尤其是 `data.extensions` 下任意社区扩展命名空间），必须完整序列化并保存在 `Character.data.extensions` 中。
- 往返导出（导入 -> 编辑描述 -> 重新导出）不得静默抹除这些扩展键。

---

## 3. 世界书引擎（World Info / Lorebook）

### 3.1 匹配与触发规则
1. **常驻条目（`constant == true`）**：无需关键词匹配，直接进入候选集。
2. **扫描缓冲构建**：从当前对话末尾向上取 `scan_depth` 条消息（可配置是否同时纳入角色描述、人设、场景与作者注释）。
3. **关键词匹配**：
   - 主关键词列表 `keys` 命中任意一项（OR）即通过主条件。
   - 若启用次级关键词 `secondary_keys`，按 `selective_logic` 判定：
     - `and_any`：次级词命中至少 1 项。
     - `and_all`：次级词全部命中。
     - `not_any`：次级词均不得命中。
     - `not_all`：次级词不得全部命中。
   - 支持 `case_sensitive`（区分大小写）、`match_whole_words`（全词边界，对英文使用词边界，对 CJK 字符按精确子串匹配）与正则模式 `/pattern/flags`（执行引擎与安全预算遵循 §5 双路径正则策略，防止不支持语法被静默忽略或 ReDoS 卡死）。

### 3.2 递归扫描与防环保护（v0.3）
- 启用 `recursive_scanning` 时，已命中条目（且未标记 `prevent_recursion`）的正文内容将被追加至下一轮扫描缓冲区，尝试触发其他未标记 `exclude_recursion` 的条目。
- 强制受 `max_recursion_steps`（默认 3，硬上限 10）与已激活条目集合去重保护，杜绝无限循环。

### 3.3 优先级排序、插入位置与 Token 预算
- **排序**：候选条目按 `order`（插入顺序）与 `priority` 确定优先级；预算紧张时优先保留常驻与高优先级条目，超出 `token_budget` 的低优先级条目被裁剪，并在调试检查器中向用户清晰标明“因预算被跳过”。
- **插入位置**：
  - `before_char` / `after_char`：插入角色设定块之前/之后。
  - `before_an` / `after_an`：插入作者注释之前/之后。
  - `at_depth`：按指定 `depth`（距最新消息倒数层数）与指定 `role`（`system` / `user` / `assistant`）精准注入对话历史中。

### 3.4 时效状态（v0.3）
- **`sticky`**：条目触发后在后续 N 轮对话内强制保持激活。
- **`cooldown`**：条目触发并结束 Sticky 后进入 N 轮冷却期，冷却期内不再触发。
- **`delay`**：仅当会话有效消息数达到 N 条后才允许触发。
- **`probability`**：`0..=100` 的触发概率，仅在常规自然匹配判定时检查；`constant` 条目与处于 Sticky 期的条目不会被概率中断。
- 时效状态按会话上下文计算（纯函数基于历史消息前缀重放推导，无持久化可变状态），保证切换分支（Branch）或回退消息时状态确定性可重放。

---

## 4. 宏系统（Macro Pipeline）

宏展开采用单次确定性解析器（Rust `engine/macro_engine.rs`），支持注释剥离与嵌套保护：

### 4.1 v0.1 核心宏清单
| 宏语法 | 展开结果 |
| :--- | :--- |
| `{{char}}` | 当前活跃角色名称（群聊中为当前发言角色名） |
| `{{user}}` | 当前选中 User 人设名称 |
| `{{persona}}` | 当前 User 人设完整描述 |
| `{{description}}` / `{{personality}}` / `{{scenario}}` | 当前角色对应字段内容 |
| `{{lastMessage}}` / `{{lastUserMessage}}` / `{{lastCharMessage}}` | 最近一条 / 最近用户 / 最近角色消息文本 |
| `{{time}}` / `{{date}}` / `{{weekday}}` | 本地当前时间、日期、星期 |
| `{{newline}}` / `{{trim}}` | 换行符 / 去除相邻多余空白 |
| `{{// ...}}` | 注释宏，展开为空字符串（不消耗发送给模型的 Token） |
| `{{random::a::b::c}}` | 从 `::` 分隔候选中等概率随机选一项 |
| `{{roll:NdM}}` / `{{roll:d20}}` | 标准桌游骰子表达式求值（支持 `1d20+3`） |

### 4.2 v0.4 变量宏
- 会话局部变量：`{{setvar::name::val}}`、`{{getvar::name}}`、`{{addvar::name::delta}}`、`{{incvar::name}}`、`{{decvar::name}}`（状态持久化于当前消息节点 `extra.vars` 中，切分支时自动回溯变量状态）。

---

## 5. 正则处理管线（Regex Pipeline — v0.3）

- **作用域（Placement）**：`user_input`（用户输入）、`ai_output`（AI 回复）、`world_info`（世界书注入内容）。
- **双轨隔离标志**：
  - `display_only`（仅影响 UI 渲染展示，如美化状态栏、折叠思考标签，不污染存入 `messages.jsonl` 的原始文本与后续上下文）。
  - `prompt_only`（仅影响发送给 LLM 的组装文本，不改变界面展示）。
  - 两者均关闭时，直接转换写入后的消息内容。
- **深度范围**：支持 `min_depth` / `max_depth`，允许仅对最近 N 轮或历史较早消息生效。
- **范围层级**：支持全局正则与角色卡绑定正则（预设级 `PresetData.regex_scripts` 与角色卡 `Character.data.regex_scripts`，按固定顺序执行：预设/全局 -> 角色级；相同作用域与深度条件下按此顺序串行应用）。
- **正则引擎兼容策略与安全预算**：
  - **禁止把 Rust `regex` 单独宣称为完整 ST 正则兼容**：Rust 标准 `regex` 虽保证线性时间，但不支持社区卡常用的前瞻/后顾（look-around `(?=...)` / `(?<!...)`）与反向引用（backreference `\1`）。
  - **双路径 + 硬预算执行**：
    1. **快速路径**：不含 look-around / backreference 的正则优先使用 Rust `regex`（线性有限状态机、零回溯开销）。
    2. **JS 扩展兼容路径**：含 look-around 或 backreference 的脚本交由宽松协议回溯引擎（`fancy-regex`，MIT）执行，并强制施加**硬步数预算（`backtrack_limit` 默认 `100_000`）与输入长度上限（默认 `256 KiB`）**；所有上限由 `RegexLimits` 统一控制，实现不依赖墙钟超时。
    3. **语法与标志**：支持 `/pattern/flags` 包装与 `g` / `i` / `m` / `s` / `u` 标志（未支持标志显式告警）；注意 `fancy-regex` 0.14 在 `i` 标志下对反向引用仍按字面大小写敏感匹配。
  - **不支持或超限的显式拒绝与告警**：若正则使用了引擎无法支持的 JS 专属特性、超出输入长度上限，或在运行时触及步数预算，必须安全中止该条脚本（保留该脚本执行前的文本）、**严禁静默降级或错误匹配**，同时返回结构化诊断告警（`RegexUnsupported` / `RegexBudgetExceeded`）并在正则/世界书调试检查器中向用户明确标红提示。

---

## 6. 提示词组装与多厂商 LLM 适配

### 6.1 组装管线顺序
1. 收集上下文块：System Prompt、WorldInfo（`before_char` / `after_char` / `at_depth`）、Persona、Character（Description / Personality / Scenario）、Dialogue Examples、Author's Note、Chat History、Post-History Instructions。
2. 对文本块执行宏展开与 `prompt_only` 正则处理。
3. 依据 `max_context_tokens - max_response_tokens` 计算可用历史预算，从最新消息向旧消息回溯保留，优先完整保留系统设定与高优先级世界书，超出预算的最早对话消息按轮次优雅裁剪。

### 6.2 多厂商协议适配（v0.1 全支持 SSE 流式）
| 能力 | OpenAI 兼容 API | Anthropic Claude Messages API | Google Gemini REST API |
| :--- | :--- | :--- | :--- |
| 协议格式 | `/v1/chat/completions` (`stream: true`) | `/v1/messages` (`stream: true`) | `:streamGenerateContent?alt=sse` |
| System Prompt | `role: "system"` 消息列表 | 合并顶层 `system` 字段 | 合并 `systemInstruction` 字段 |
| 角色交替归一化 | 支持相邻同角色，可选自动合并 | 强制合并相邻同角色，确保首条为 `user` | 映射 `assistant -> model`，相邻同角色合并 |
| 思考过程（Reasoning） | 解析 `reasoning_content` / `<think>` 标签 | 解析 `thinking` content block | 解析 thought part |
| 采样参数降级 | 透传标准参数，未知扩展按厂商白名单过滤 | 映射 `max_tokens`/`temperature`/`top_p`/`top_k` | 映射 `generationConfig` |

---

## 7. 双角色与群聊调度规范（v0.3 基础落地 / v0.4 高阶完善）

- **基础发言调度模式（v0.3）**：
  - `natural`（自然触发）：检测当前分支最近一条未删除消息的生效候选正文，按角色 `name` 与 `nickname` 匹配提及（英文按词边界、CJK 按子串匹配，大小写不敏感），取最早命中者；命中位置相同按成员 `order` 升序、再按 `character_id` 升序决胜。若均未提及，则对可选成员按 `talkativeness`（钳位到 0–1）加权随机抽取，权重总和为 0 时等概率回退。
  - `list`（列表轮询）：按成员 `order` 升序、`character_id` 升序做确定性轮询，并从最近一次非删除助手发言者之后继续（用户消息不会重置轮次），跳过 `enabled == false` 或 `muted` 成员。
  - `manual`（手动点名）：等待用户显式指定发言者；显式点名在任意模式下均有效，可唤醒 `muted` 成员（仍要求 `enabled == true`）并绕过连续自发言限制。
  - 通用约束：禁用与静音成员不会进入自动选择池；`allow_self_response == false` 时避免连续由同一角色发言，但仅剩一名可选成员时保留兜底而不死锁。
- **角色提示词拼装策略**：
  - `swap` 模式（v0.3）：生成某成员回复时以该成员为主视角（`{{char}}` 及角色级配置/正则指向当前成员），其余在场成员简介以精简背景块注入，其他成员的助手历史映射为带 `[<speaker_name>]: ` 前缀的 `user` 消息。
  - `join` 模式（v0.4）：合并全部活跃群成员的核心设定块，确保群体互动一致性。
  - v0.3 兼容说明：若选择 `join`，提示词拼装会回退为 `swap` 并返回非致命 `FormatUnsupported` 诊断（`group_generation_mode`），不会静默失败。
- **群聊首句（v0.4）**：支持使用角色卡中的 `group_only_greetings` 或自定义群聊开场白。

---

## 8. 对话高频操作约定（隐藏楼层 / 续写 / 替我回复）

- **隐藏楼层（`extra["hidden"]`）**：单聊与群聊消息节点均通过 `ChatMessage.extra["hidden"] = true` 标记隐藏（取消隐藏时删除该键以保持 `content_hash` 往返无变化）；Prompt 组装器、世界书扫描缓冲与群聊发言调度器均跳过隐藏消息。
- **续写（Continue）**：基于目标非隐藏 `assistant` 消息的选定候选（`base_swipe_index` 或当前激活 Swipe）组装上下文并插入续写指令（针对 Claude 开启思考模式自动切换 user-last 避免 prefill 400）；完成后追加为新 Swipe 并保留原候选，**绝不截断目标节点之后的下游对话分支**。
- **替我回复（Impersonate）**：基于当前活跃分支与人设生成 `{{user}}` 视角草稿并流式返回前端输入框，不持久化为消息节点。

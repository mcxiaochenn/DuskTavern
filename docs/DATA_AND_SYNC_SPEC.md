# DuskTavern 本地数据存储与多端增量同步协议

本文档定义 DuskTavern 的**同步优先（Sync-First）**本地文件布局、核心实体 Schema、可重建 SQLite 索引机制、WebDAV / S3 双向增量同步算法、非破坏性冲突解决策略以及预留的客户端端到端加密（E2EE）信封结构。

> [!CAUTION]
> **核心不变量（严禁违背）**
> 1. **禁止单文件整库同步**：严禁将业务数据全部存入单一 SQLite 数据库并整体上传覆盖。
> 2. **SQLite 仅作派生缓存**：`local/index.db` 必须在任意时刻删除后可从 `vault/` 全量无损重建。
> 3. **密钥绝不进 `vault/`**：API Key 与同步凭据只存本机系统安全存储，永不落盘至同步目录。

---

## 1. 本地目录拓扑（`vault/` 与 `local/` 严格分离）

应用数据根目录 `<data_root>` 下严格划分为**可同步真相目录（`vault/`）**与**本机不可同步目录（`local/`）**：

```text
<data_root>/
├── vault/                                  # [参与多端同步] 唯一业务真相源
│   ├── meta/
│   │   ├── vault.json                      # 仓库元信息（格式版本、vault_id、gc_epoch、E2EE 信封头）
│   │   └── devices/
│   │       └── <device_id>.json            # 活跃设备确认记录（gc_epoch / applied_generations / last_seen_at）
│   ├── characters/
│   │   └── <uuidv7>.json                   # 单角色卡独立文件
│   ├── personas/
│   │   └── <uuidv7>.json                   # 单 User 人设独立文件
│   ├── world_info/
│   │   └── <uuidv7>.json                   # 单世界书独立文件
│   ├── presets/
│   │   └── <uuidv7>.json                   # 单模型预设/Prompt 编排独立文件（不含密钥）
│   ├── memory_backends/
│   │   └── <uuidv7>.json                   # 长期记忆远端后端配置（不含 API Key / Token）
│   ├── memory_banks/
│   │   └── <bank_uuidv7>/
│   │       ├── meta.json                   # 记忆库元信息（后端归属、命名空间、提取模式、Token 预算）
│   │       ├── core.json                   # 常驻核心印象（Core Memory）
│   │       └── episodes.jsonl              # 事件回忆记录（每行一个 UUIDv7 + HLC 独立 JSON 节点）
│   ├── chats/
│   │   └── <chat_uuidv7>/
│   │       ├── meta.json                   # 会话元信息（绑定角色、人设、世界书、标题、统计）
│   │       └── messages.jsonl              # 逐行消息记录（每行一个独立 JSON 节点）
│   ├── group_chats/
│   │   └── <group_uuidv7>/
│   │       ├── meta.json                   # 群聊成员、调度规则、发言倾向配置
│   │       └── messages.jsonl              # 群聊消息流（含 speaker_id）
│   ├── blobs/                              # 内容寻址不可变二进制资产（头像、CharX 多媒体）
│   │   └── <sha256[0..2]>/
│   │       └── <sha256>.<ext>              # 例：blobs/a3/a3f9...1c.png
│   └── conflicts/                          # 冲突实体副本归档（保留并供冲突中心处理）
│       └── <entity_type>_<uuid>.conflict.<device_short>.<ts>.json
└── local/                                  # [永不同步] 本机索引、缓存与同步游标
    ├── index.db                            # 可重建 SQLite + FTS5 索引数据库
    ├── sync_state.json                     # 上次同步基线快照（仅远端写入确认后原子更新）
    ├── view_state.json                     # 本机视图偏好覆盖（active_leaf_msg_id / active_swipe）
    ├── device.json                         # 本机唯一 device_id（UUIDv4）与设备别名
    ├── memory_outbox.jsonl                 # [永不同步] 远端记忆写入离线补推队列（独立于 index.db，重建索引不丢失）
    ├── memory_cache/                       # [永不同步] 远端记忆库 Core Memory 本地快照缓存
    │   └── <bank_id>.json
    ├── thumbnails/                         # 移动端压缩头像缩略图缓存
    └── logs/                               # [永不同步] 本机脱敏变更日志（默认关闭）
        ├── config.json                     # 日志开关与自动清理策略（保留天数 / 最大条数）
        └── audit_log.jsonl                 # 脱敏操作审计日志（不含聊天正文与 API Key）
```

### 原子写入规则
所有写入 `vault/` 的文件更新必须遵循原子落盘：
1. 写入同目录临时文件 `<target>.tmp.<rand>`。
2. 执行 `sync_all()` 刷盘。
3. 原子重命名（`rename`）覆盖目标文件，避免 Android 进程被系统杀后台时产生半截损坏 JSON。

---

## 2. 公共元数据头与版本控制

### 2.1 混合逻辑时钟（HLC）与实体头
所有实体 JSON 与每行消息记录均携带统一元数据头：

```json
{
  "schema_version": 1,
  "id": "0195a3b0-7c4e-7000-8a1b-4c5d6e7f8091",
  "rev": 12,
  "hlc": "1766106544123-0001-a1b2c3d4",
  "created_at": "2026-12-19T01:09:04.123Z",
  "updated_at": "2026-12-19T01:12:30.456Z",
  "content_hash": "sha256:9f86d081884c7d659a2feaa0c55ad015...",
  "deleted": false,
  "deleted_at": null
}
```

- **`id`**：采用 **UUIDv7**（内置毫秒级时间戳前缀，天然按创建时间有序且全球唯一）。
- **`hlc`**：格式 `<wall_ms:13位十进制>-<logical_counter:4位零填充十进制>-<device_short:8位小写十六进制>`，按字典序比较即得确定性全序。
- **`rev`**：单实体递增整数版本号，每次修改 +1。
- **`created_at` / `updated_at` / `deleted_at`（及 `MessageSwipe.created_at`）**：统一以固定 3 位毫秒精度的 UTC RFC 3339 字符串序列化（`YYYY-MM-DDTHH:MM:SS.sssZ`，与 JS `Date.prototype.toISOString()` 一致）；反序列化兼容任意合法 RFC 3339 精度并向零截断至毫秒，避免各平台时钟亚毫秒差异引发跨端伪冲突。
- **`content_hash`**：按 §2.3 规范对业务载荷计算的 `SHA-256`，用于零误判变更检测。

### 2.2 HLC 更新、时钟漂移与安全墓碑 GC
1. **HLC 状态机规则**（设本机当前状态 `(l_prev, c_prev)`，物理时钟 `now_ms`，允许最大漂移 `MAX_CLOCK_DRIFT_MS = 60_000`）：
   - **本地写入 / Send**：`l_new = max(l_prev, now_ms)`；若 `l_new == l_prev` 则 `c_new = c_prev + 1`，否则 `c_new = 0`。
   - **远端合并 / Receive**（收到 `(l_r, c_r)`）：先检验漂移，若 `l_r > now_ms + MAX_CLOCK_DRIFT_MS`，拒绝将其推进至本机时钟并记录告警/隔离（防止单端异常时钟污染全局 HLC）；合法范围内令 `l_new = max(l_prev, l_r, now_ms)`：
     - `l_new == l_prev == l_r` → `c_new = max(c_prev, c_r) + 1`
     - `l_new == l_prev` → `c_new = c_prev + 1`
     - `l_new == l_r` → `c_new = c_r + 1`
     - 其余情况 → `c_new = 0`
   - **Counter 溢出处理**：`logical_counter` 取值 `0000–9999`；若达到 `9999` 再递增且 `l_new + 1 <= now_ms + MAX_CLOCK_DRIFT_MS`，则进位为 `(l_new + 1, 0)`，否则短暂停顿等待物理毫秒前进或返回 `ClockOverflow` 错误。
   - **`device_short` 派生与碰撞 Tie-Breaker**：`device_short = hex(SHA-256(device_id))[0..8]`（小写，`device_id` 取自 `local/device.json` 的 UUIDv4）。若两个不同设备在相同 `(wall_ms, counter)` 上罕见发生 `device_short` 碰撞，依次以完整 `device_id` 字典序、再以 `content_hash` 字典序作为确定性 tie-breaker。
2. **软删除与无墙钟依赖的安全墓碑 GC**：
   - 删除实体时不直接物理删除文件，而是置 `deleted: true`、`deleted_at`，更新 `hlc`/`rev`，并在产生该墓碑的设备单调序号空间中绑定当前 `gc_epoch` 与单调递增值 `device_seq`（或显式记录不可变墓碑标识 `tombstone_id = <entity_type>:<id>@<rev>`）。
   - **严禁仅凭 30 天墙钟超时清理墓碑，也严禁使用 `ack_hlc > tombstone.hlc` 作为墓碑已确认凭据**：HLC 内含物理时钟分量（允许最大 60 秒漂移），快时钟设备某次同步后记录的 HLC 可能大于另一端十秒后才创建但该设备从未见过的墓碑；若据此回收，旧设备重连时将把旧副本重新推回复活。
   - **与墙钟无关的显式确认协议**：各设备仅在完整拉取并本地应用远端变更后，更新 `vault/meta/devices/<device_id>.json`，记录：
     - `gc_epoch`：本机最近完成对账的 epoch；
     - `applied_generations`：映射 `{ "<peer_device_id>": <applied_seq> }`（各远端设备已完整应用的单调 generation / op-log offset，完全不依赖墙钟；或并行维护显式 `acked_tombstone_ids` 集合）；
     - `last_seen_at`：最近成功同步的 ISO-8601 心跳时间（**仅用于活跃设备存活判定，绝不作为墓碑投递确认凭据**）。
   - **物理清理前置条件**：某墓碑（由设备 `D` 在 `gc_epoch` 下以序号 `seq` 产生）仅当同时满足 **(a) 保留期已满 `now - deleted_at >= retention_days`（默认 30 天）** 且 **(b) 全部活跃设备均满足 `applied_generations[D] >= seq`（或已显式确认该 `tombstone_id`）** 时，才允许物理删除墓碑文件。
   - **活跃设备 TTL 与失联设备隔离**：设备满足 `now - last_seen_at <= device_inactive_ttl_days`（默认 `90` 天，配置硬约束须 `>= retention_days`）且未被用户在设置中手动剔除时视为活跃设备。对于超过失联阈值或被手动剔除的设备，在执行物理 GC 清理前必须先将其移出活跃设备列表并递增 `vault/meta/vault.json` 中的 `gc_epoch`（`gc_epoch += 1`）；若该旧设备日后重新上线并检测到本地 `gc_epoch < remote.gc_epoch`，同步引擎必须拦截常规推送并强制执行**全量状态对账（Full Reconcile）**，严禁盲推本地旧实体。

### 2.3 `content_hash` 规范化与 Golden Vectors
1. **规范化算法**：严格遵循 **RFC 8785（JCS, JSON Canonicalization Scheme）** 对参与哈希的 JSON 对象做键名按 UTF-16 码元字典序排序、无多余空白、标准数字表示的 UTF-8 字节序列化，再计算 `SHA-256` 并格式化为 `sha256:<64位小写十六进制>`。
2. **Unicode 策略**：严格保留原始合法 UTF-8 码点，**不在哈希计算阶段执行隐式 NFC / NFD 归一化**，确保社区角色卡与世界书文本往返一致。
3. **参与与排除字段**：
   - **排除字段**：易变传输/版本头（`rev`、`hlc`、`updated_at`、`content_hash`）、本机视图偏好（`active_leaf_msg_id`、`active_swipe`）以及派生摘要字段（`message_count`、`last_message_preview`）。
   - **普通实体参与对象**：`{ "schema_version", "id", "deleted", "data": <不含视图偏好与派生字段的业务对象> }`。
   - **消息行参与对象**：`{ "schema_version", "id", "parent_id", "deleted", "role", "speaker_id", "speaker_name", "swipes", "extra" }`（其中 `swipes[*].created_at` 统一按固定 3 位毫秒 UTC RFC 3339 格式 `YYYY-MM-DDTHH:MM:SS.sssZ` 参与哈希）。
4. **Golden Vectors 测试契约**：Rust 核心实现与单元测试必须共享同一份标准测试向量文件 `rust/dusk_core/tests/fixtures/content_hash_vectors.json`（覆盖嵌套对象、中文 UTF-8、数字/布尔/null、排除字段变更不改哈希等场景）。规范内置基线向量示例：
   - 规范化字节串（UTF-8）：`{"data":{"description":"暮光酒馆守夜人","name":"艾琳"},"deleted":false,"id":"0195a3b0-7c4e-7000-8a1b-4c5d6e7f8091","schema_version":1}`
   - 期望哈希：`sha256:d0d68c4041c8518a28ef03e69df76415a23717d963073c59def308b9b6e7a980`

---

## 3. 核心实体 Schema 定义

### 3.1 Character（`vault/characters/<id>.json`）
```json
{
  "schema_version": 1,
  "id": "0195a3b0-...",
  "rev": 3,
  "hlc": "1766106544123-0000-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:09:04.123Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "name": "艾琳（Erin）",
    "nickname": "Erin",
    "avatar_blob": "blobs/a3/a3f9...1c.png",
    "description": "...",
    "personality": "...",
    "scenario": "...",
    "first_mes": "...",
    "mes_example": "...",
    "system_prompt": "",
    "post_history_instructions": "",
    "alternate_greetings": ["..."],
    "group_only_greetings": [],
    "creator": "ChenDusk",
    "character_version": "1.0.0",
    "creator_notes": "...",
    "tags": ["fantasy", "tavern"],
    "source_spec": "chara_card_v3",
    "bound_world_info_ids": ["0195a3b1-..."],
    "default_memory_mounts": [
      { "bank_id": "0195a3c0-...", "access": "read_write", "enabled": true }
    ],
    "assets": [
      {
        "type": "icon",
        "name": "main",
        "blob_path": "blobs/a3/a3f9...1c.png",
        "ext": "png"
      }
    ],
    "regex_scripts": [],
    "extensions": {}
  }
}
```
> **注**：`data.extensions` 必须以原始 `serde_json::Map` 无损保留所有来自社区 V2/V3/CharX 卡片的未知字段。
> **注（v0.3.2）**：`data.default_memory_mounts` 标注 `#[serde(default, skip_serializing_if = "Vec::is_empty")]`，未挂载记忆库的旧角色卡保持 `content_hash` 字节级不变；列表强约束同一时间最多启用 1 个 `read_write` 主写库（`1 R/W + N R/O`）。

### 3.2 Persona（`vault/personas/<id>.json`）
```json
{
  "schema_version": 1,
  "id": "0195a3b2-...",
  "rev": 1,
  "hlc": "1766106544123-0000-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:00:00.000Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "name": "旅人",
    "avatar_blob": null,
    "description": "一位在暮光时分造访酒馆的流浪学者...",
    "injection_position": "in_prompt",
    "injection_depth": 0,
    "is_default": true
  }
}
```

### 3.3 WorldInfo（`vault/world_info/<id>.json`）
```json
{
  "schema_version": 1,
  "id": "0195a3b1-...",
  "rev": 2,
  "hlc": "1766106544123-0000-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:05:00.000Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "name": "暮光港设定集",
    "description": "...",
    "scan_depth": 4,
    "token_budget": 2048,
    "recursive_scanning": true,
    "max_recursion_steps": 3,
    "entries": [
      {
        "uid": "entry-001",
        "comment": "暮光酒馆背景",
        "enabled": true,
        "constant": false,
        "keys": ["暮光酒馆", "DuskTavern"],
        "secondary_keys": ["夜晚", "酒保"],
        "selective_logic": "and_any",
        "use_regex": false,
        "case_sensitive": false,
        "match_whole_words": false,
        "content": "...",
        "position": "before_char",
        "depth": 4,
        "role": "system",
        "order": 100,
        "priority": 10,
        "probability": 100,
        "exclude_recursion": false,
        "prevent_recursion": false,
        "sticky": 0,
        "cooldown": 0,
        "delay": 0,
        "extensions": {}
      }
    ],
    "extensions": {}
  }
}
```

### 3.4 Preset（`vault/presets/<id>.json`）
```json
{
  "schema_version": 1,
  "id": "0195a3b3-...",
  "rev": 1,
  "hlc": "1766106544123-0000-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:00:00.000Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "name": "沉浸叙事预设",
    "provider_profile_ref": "openai-default",
    "model_id": "gpt-4.1",
    "max_context_tokens": 32768,
    "max_response_tokens": 1024,
    "sampling": {
      "temperature": 0.85,
      "top_p": 0.95,
      "top_k": null,
      "min_p": null,
      "frequency_penalty": 0.0,
      "presence_penalty": 0.0,
      "repetition_penalty": null,
      "stop_sequences": []
    },
    "prompt_order": [
      { "id": "main_system", "kind": "system", "enabled": true, "role": "system", "content": "..." },
      { "id": "world_info_before", "kind": "marker", "enabled": true },
      { "id": "persona", "kind": "marker", "enabled": true },
      { "id": "char_description", "kind": "marker", "enabled": true },
      { "id": "char_personality", "kind": "marker", "enabled": true },
      { "id": "scenario", "kind": "marker", "enabled": true },
      { "id": "world_info_after", "kind": "marker", "enabled": true },
      { "id": "dialogue_examples", "kind": "marker", "enabled": true },
      { "id": "chat_history", "kind": "marker", "enabled": true },
      { "id": "post_history", "kind": "marker", "enabled": true }
    ],
    "regex_scripts": [],
    "extensions": {}
  }
}
```
> **注**：`provider_profile_ref` 仅关联本机安全存储的端点配置 ID，绝不存放任何 API Key。
>
> **注（v0.3）**：`PresetData.regex_scripts` 为预设级全局正则脚本列表（`RegexScript`，与角色卡 `Character.data.regex_scripts` 同构），序列化标注 `#[serde(default, skip_serializing_if = "Vec::is_empty")]`——为空时不写入 JSON，旧预设的 `content_hash` 保持字节级不变；非空时随预设实体一起参与 `content_hash` 校准与跨端同步。执行时预设/全局脚本先于角色绑定脚本（`collect_ordered_scripts`），两者均受作用域、深度与安全预算约束。

### 3.5 Chat（`vault/chats/<chat_id>/meta.json` + `messages.jsonl`）

**`meta.json`**：记录会话绑定与摘要，体积小，支持快速列表索引：
```json
{
  "schema_version": 1,
  "id": "0195a3b4-...",
  "rev": 5,
  "hlc": "1766106544123-0002-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:15:00.000Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "title": "暮光港初遇",
    "character_id": "0195a3b0-...",
    "persona_id": "0195a3b2-...",
    "preset_id": "0195a3b3-...",
    "extra_world_info_ids": [],
    "memory_mounts_override": null,
    "active_leaf_msg_id": "0195a3b9-...",
    "author_note": { "content": "", "depth": 4, "role": "system", "enabled": false },
    "message_count": 24,
    "last_message_preview": "..."
  }
}
```

> **视图偏好与派生字段边界**：
> - `active_leaf_msg_id`（位于 `meta.json`）与 `active_swipe`（位于消息节点）属于**本机视图偏好**，**不参与 `content_hash` 且移出共享内容冲突域**（同步时仅作非冲突 LWW 视图偏好，本机优先持久化至 `local/view_state.json`，切换阅读位置或候选回复绝不触发数据冲突）。
> - `message_count` 与 `last_message_preview` 为**派生摘要字段**，不参与 `content_hash`，每次加载或合并后必须由 `messages.jsonl` 确定性重算。

**`messages.jsonl`**：每行一个自包含消息节点，支持树形分支（`parent_id`）与多候选回复（`swipes`）：
```json
{"schema_version":1,"id":"0195a3b9-...","parent_id":"0195a3b8-...","rev":2,"hlc":"1766106544999-0000-a1b2c3d4","created_at":"2026-12-19T01:15:00.000Z","updated_at":"2026-12-19T01:15:10.000Z","content_hash":"sha256:...","deleted":false,"role":"assistant","speaker_id":"0195a3b0-...","speaker_name":"艾琳","active_swipe":1,"swipes":[{"swipe_id":"sw-1","content":"...","reasoning":null,"model":"gpt-4.1","token_count":182,"created_at":"2026-12-19T01:15:00.000Z"},{"swipe_id":"sw-2","content":"...","reasoning":"...","model":"gpt-4.1","token_count":205,"created_at":"2026-12-19T01:15:10.000Z"}],"extra":{}}
```

### 3.6 GroupChat（`vault/group_chats/<group_id>/meta.json` + `messages.jsonl`）
- `messages.jsonl` 与单人 Chat 复用同一行结构（通过 `speaker_id` 区分发言角色）。
- `meta.json` 额外包含：
  - `members`: `[{ "character_id": "...", "enabled": true, "muted": false, "talkativeness": 0.6, "order": 0 }]`
  - `activation_strategy`: `"natural" | "list" | "manual"`
  - `allow_self_response`: `bool`
  - `generation_mode`: `"swap" | "join"`（单角色视图切换或拼接全部群成员设定；v0.3 中 `join` 会在提示词拼装时回退为 `swap` 并记录非致命诊断）
  - `memory_mounts_override`：会话级记忆挂载覆盖（可选，`null` 时继承角色默认挂载，非空时同样强约束 `1 R/W + N R/O`；为空时不写入序列化字段与 `content_hash`）

### 3.7 MemoryBackendProfile（`vault/memory_backends/<id>.json`）
非敏感记忆后端连接配置；API Key / Bearer Token 仅保存于各端系统安全存储并在运行时经 FFI 注入内存，禁止写入 `vault/` 或 `extra_headers`：
```json
{
  "schema_version": 1,
  "id": "0195a3bf-...",
  "rev": 1,
  "hlc": "1766106544123-0000-a1b2c3d4",
  "created_at": "2026-12-19T01:00:00.000Z",
  "updated_at": "2026-12-19T01:00:00.000Z",
  "content_hash": "sha256:...",
  "deleted": false,
  "deleted_at": null,
  "data": {
    "name": "自建家庭 NAS 记忆服务",
    "kind": "http_custom",
    "base_url": "https://memory.example.internal",
    "timeout_ms": 1500,
    "extra_headers": {},
    "enabled": true
  }
}
```
> 内置只读虚拟后端 ID 固定为 `builtin_local_vault`（`kind: "local_vault"`），零配置开箱即用。

### 3.8 MemoryBank（`vault/memory_banks/<bank_id>/{meta.json, core.json, episodes.jsonl}`）
- **`meta.json`**：记忆库元信息（`name`、`description`、`backend_id`、`namespace`、`extraction_mode: "client_side" | "server_side"`、`aux_provider_profile_id`、`aux_model_id`、`token_budget`、`lag_turns`、`auto_extract_every_n_turns`）。
- **`core.json`**：常驻核心印象实体，包含 `data.facts: [{ id, key, content, category, updated_at, deleted }]`。
- **`episodes.jsonl`**：按行追加的事件回忆记录，每行包含统一元数据头（`schema_version`、`id` UUIDv7、`rev`、`hlc`、`created_at`、`updated_at`、`content_hash`、`deleted`、`deleted_at`）以及 `content`、`tags`、`importance (1..=10)`、`source_chat_id`、`source_msg_id`。

---

## 4. 本地 SQLite 索引（`local/index.db`）与重建策略

SQLite 仅保存查询投影与全文检索（FTS5）表（当前 `INDEX_SCHEMA_VERSION = 2`）：
- `idx_characters`（id, name, tags_json, avatar_blob, updated_hlc, deleted）
- `idx_chats`（id, kind[single|group], title, primary_char_id, message_count, updated_hlc, deleted）
- `idx_world_info` / `idx_presets` / `idx_personas`
- `idx_memory_backends` / `idx_memory_banks`
- `idx_memory_episodes_fts_map` + `fts_memory_episodes`（FTS5 虚拟表：bank_id, episode_id, tags, content — 支持本地毫秒级记忆召回）
- `fts_messages`（FTS5 虚拟表：chat_id, msg_id, speaker_name, content — 支持毫秒级历史聊天检索）
- `idx_conflicts`（未解决冲突文件列表）
- `meta_index_info`（`index_schema_version`、`last_rebuilt_at`）

> **离线队列隔离铁律**：`local/memory_outbox.jsonl` 与 `local/memory_cache/<bank_id>.json` 严禁写入 `local/index.db`，确保 `index.db` 任意时刻删除重建绝不丢失待补推的远端记忆写入或远端 Core 快照。

### 重建与增量维护
- **正常写入**：每当 `vault/` 完成原子写盘后，同步更新对应 `index.db` 行。
- **增量同步后**：仅针对本次 Pull 变更的实体路径刷新对应索引记录。
- **全量重建（`rebuild_index()`）**：检测到 `index.db` 丢失、校验损坏或 `index_schema_version` 升级时，清空并扫描 `vault/` 全量重建，保证永不丢失用户数据。

### 4.1 本机脱敏变更日志（`local/logs/`，永不同步）
- **`local/logs/config.json`**：存储用户可控的日志策略，默认 `{"enabled": false, "retention_days": 30, "max_entries": 1000}`；其中 `retention_days` 可选 `null`（不限）或 `1..=3650` 天（常用 7 / 30 / 90），`max_entries` 可选 `null`（不限）或 `1..=100000` 条（常用 50 / 100 / 1000 / 自定义）。
- **`local/logs/audit_log.jsonl`**：仅在 `enabled == true` 时追加写入每条操作的脱敏摘要 JSON 行（`id`、`timestamp`、`timestamp_ms`、`category`、`action`、`target_id`、`summary`、`changed_fields`、`outcome`、`error_code`），严格禁止写入对话消息正文、推理文本、作者注释正文及任何 API Key / 认证令牌。
- **自动清理**：在核心初始化、策略保存及追加写入达到清理阈值时，按 `retention_days` 与 `max_entries` 执行原子临时文件替换清理，绝不影响 `vault/` 数据。

---

## 5. 多端增量同步引擎协议

### 5.1 统一后端抽象（`SyncBackend` Trait）与条件写（CAS）契约
```rust
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait SyncBackend: Send + Sync {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>>;
    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>>;
    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>>;
    /// PutCondition::IfNoneMatchAny        => 仅创建语义 (If-None-Match: *)
    /// PutCondition::IfMatch(etag)         => 条件更新语义 (If-Match: <etag>)
    /// PutCondition::Unconditional         => 仅用于能力探测与不可变清单上传
    fn put(&self, path: &str, bytes: Vec<u8>, condition: PutCondition) -> BoxFuture<'_, Result<RemoteObjectMeta, DuskError>>;
    /// expected_etag == Some(etag) => 条件删除语义 (If-Match: <etag>)
    fn delete(&self, path: &str, expected_etag: Option<&str>) -> BoxFuture<'_, Result<(), DuskError>>;
}
```
- **条件写与并发冲突重试（CAS）**：
  - 任何覆盖远端已有对象的 `put` 或 `delete` 必须携带基线前置条件：`put` 使用 `PutCondition::IfMatch(etag)`、`delete` 携带 `expected_etag = Some(etag)`；新建对象使用 `PutCondition::IfNoneMatchAny`（`If-None-Match: *`）；无条件的 `PutCondition::Unconditional` 仅用于能力探测与不可变清单上传。
  - 若服务端返回 **`412 Precondition Failed`** 或 **`409 Conflict`**，同步引擎**必须中止当前写入、严禁推进 `local/sync_state.json`**，立即重新 Pull 远端最新对象、重放三方合并后以新 `etag` 重试（默认最多 3 次并配合退避；超限则返回 `SyncConflict` 提示用户）。
  - **`local/sync_state.json` 提交铁律**：仅在远端写入返回确认成功（HTTP `2xx` 且获取/核验新 `ETag`）后，才允许原子更新对应路径的本地同步基线。

### 5.2 首期后端适配与工程注意事项
1. **WebDAV**（NAS / 坚果云 / Alist / Nextcloud）：
   - 适配 **坚果云（Nutstore）** 等公共 WebDAV 服务的 QPS 限流（默认并发 `<= 2`，遇到 `429` / `503` 执行指数退避 + Jitter）。
   - 采用浅层目录列举（`PROPFIND Depth: 1`）遍历固定子目录，避免部分服务端禁用 `Depth: infinity`。
   - **弱 ETag / 无条件写能力的显式降级**：接入 WebDAV 时执行能力探测（是否支持强 `ETag` 与 `If-Match` / `If-None-Match`）。若服务端不支持条件写或仅返回弱 ETag，**严禁将共享可变的 `sync_index.json` 当作并发保护**，必须显式降级为以下安全模式之一并在设置页告知用户：
     - **不可变逐设备增量清单（`SyncConcurrencyMode::ImmutableManifestLog`）**：各设备只追加写入自身不可变清单 `vault/meta/manifests/<device_id>/<seq:010>_<hlc>.json`，清单项指向内容寻址快照 `vault/meta/snapshots/<sha256[0..2]>/<sha256>.bin`；拉取时由 `merge_device_manifests` 合并所有设备清单（同设备仅保留最新 `(seq, hlc)`，跨设备相同 `(content_hash, deleted)` 去重、分歧状态全部保留并参与三方合并），规避原地覆盖竞态；或
     - **单写端只读模式（`SyncConcurrencyMode::SingleWriterReadOnly`）**：后端仅允许读/列举时跳过推送，作为只读拉取端。
2. **S3 兼容存储**（AWS S3 / Cloudflare R2 / MinIO / 阿里云 OSS 等）：
   - 原生 AWS SigV4 签名，支持 Path-Style 与 Virtual-Host-Style 端点切换；利用 `ListObjectsV2` 分页拉取前缀清单，不可变 `blobs/` 命中已存在即跳过上传（天然去重）。
   - **强制 CAS 能力探测与显式降级**：S3 兼容仅代表 API 形状兼容，不保证各厂商的条件写语义一致（例如阿里云 OSS 对 `PutObject` 传入 `If-Match` / `If-None-Match` 条件头会返回 `400` / 未实现错误）。因此所有 S3 兼容后端在首次配置与建立会话前**必须对探测对象执行能力探测**，实测强 `ETag`、`If-None-Match: *` 与 `If-Match` 是否真实可用：
     - **探测通过**：启用原生 CAS 条件写（`If-None-Match: *` / `If-Match`）与 412/409 重放重试。
     - **探测失败**：**严禁假装支持无条件 CAS**，必须显式降级并复用与 WebDAV 相同的安全降级模式（`ImmutableManifestLog` 不可变逐设备增量清单，或 `SingleWriterReadOnly` 单写端只读模式），同时在设置页向用户清晰提示当前后端已运行于降级同步模式。

### 5.3 双向增量同步流程（三方比对）

```mermaid
sequenceDiagram
    participant Local as Local Vault & sync_state
    participant Planner as Sync Planner (Rust)
    participant Remote as Remote Backend (WebDAV / S3)
    participant Index as SQLite Index

    Planner->>Local: 1. 扫描本地实体与 blobs 计算当前 hash/hlc
    Planner->>Remote: 2. 拉取远端对象列表与元数据 (list / head)
    Planner->>Planner: 3. 与 local/sync_state.json 执行三方比对 (Base / Local / Remote)
    Note over Planner: 判定每项动作：Skip / Pull / Push / Merge-Conflict
    Planner->>Remote: 4. 先 Pull 缺失的不可变 blobs/
    Planner->>Remote: 5. Pull 远端新增或更新的实体与聊天 JSONL
    Planner->>Local: 6. 执行非破坏性合并（冲突写入 conflicts/ 或新增分支）
    Planner->>Remote: 7. 条件 Push (CAS: If-None-Match/If-Match)：先 blobs/ 后实体；412/409 则回退第 5 步重放合并
    Planner->>Local: 8. 仅在远端写入确认成功 (2xx) 后原子更新 local/sync_state.json 与设备 applied_generations / last_seen_at
    Planner->>Index: 9. 仅对变更文件执行 SQLite 增量重索引
```

### 5.4 非破坏性冲突解决策略与 Chat 合并顺序
当同一路径在 **上次同步基线（Base）之后同时在本地与远端发生修改** 时，触发冲突处理，**严禁静默覆盖**：
1. **普通实体文件（Character / Persona / WorldInfo / Preset / MemoryBackendProfile）**：
   - 若两方 `content_hash` 相同，视为收敛无冲突。
   - 若内容不同：保留 HLC 较大者作为主文件路径生效，将另一方完整写入 `vault/conflicts/<type>_<id>.conflict.<device_short>.<ts>.json`，写入 `idx_conflicts` 并在 UI「冲突中心」展示差异对比与一键选用/保留双份操作。
2. **记忆库文件组（`vault/memory_banks/<bank_id>/{meta.json, core.json, episodes.jsonl}`）**：
   - `episodes.jsonl` 按每行记录的 `UUIDv7`（`id`）+ `HLC` 执行行级非破坏性自动合并：不同 `id` 全部保留并按 `(hlc, id)` 排序；同 `id` 发生并发分叉时保留 HLC 胜出版本并将另一端快照归档至 `vault/conflicts/`（软删除 vs 存活编辑优先保留存活内容）。
   - `meta.json` 与 `core.json` 按普通实体三方合并处理，并发分叉时自动保留冲突副本。
3. **会话文件组（`messages.jsonl` 与 `meta.json` 严格按顺序协同合并）**：
   为避免出现“消息合并成功，但 `meta.json` 冲突导致统计、预览或当前分支选坏”，每个会话（含群聊）必须严格按以下 **4 步固定顺序** 合并：
   - **Step 1 — `messages.jsonl` 行级自动合并**：双端并发修改时，**优先由 Rust 同步引擎按每行记录的 `UUIDv7`（`id` / `message_id`）+ `HLC` 执行行级自动合并（Line-Level Auto-Merge）**，避免日常跨端续聊频繁产生整文件 `.conflict` 副本：
     - **新增与不同 `message_id`**：按 `UUIDv7` 唯一标识合并并按 `HLC` 确定性排序，无损保留全部消息行。
     - **同一 `parent_id` 并发续写**：双端各自追加的不同 `message_id` 回复自动作为平级分支节点保留在消息树中，用户可自由切换分支。
     - **仅同一条 `message_id` 内容分叉时保留分支或候选回复**：当双端修改了相同的 `message_id` 且 `content_hash` 不一致时，保留 `HLC` 较新版本为当前生效内容，将另一端分叉内容自动追加为该消息的候选回复（写入 `swipes[]` 并标注 `conflict_origin`）或独立分支节点，并在 UI 给出轻量提示，确保一字不丢。`active_swipe` 作为本机 LWW 视图偏好不触发内容冲突，越界时自动钳位至有效索引。
     - **极端兜底**：仅当远端/本地某侧 `messages.jsonl` 出现无法解析的截断或语法损坏时，才将异常原文件归档至 `vault/conflicts/` 防止数据丢失。
   - **Step 2 — `meta.json` 非派生配置字段合并**：仅对会话业务配置字段（`title`、`character_id`、`persona_id`、`preset_id`、`extra_world_info_ids`、`author_note`、群聊 `members`/`activation_strategy`）执行 `content_hash` 比较；仅当这些非派生配置双端分叉时才按普通实体规则保留冲突副本。
   - **Step 3 — 重算派生摘要字段**：无论 `meta.json` 是否发生配置冲突，`message_count` 与 `last_message_preview` 均必须基于 Step 1 合并后的 `messages.jsonl` **确定性重新计算**并写回（同时按需更新已有实体头字段 `updated_at`），严禁直接沿用陈旧或冲突侧的派生值。
   - **Step 4 — 确定默认活跃分支（`active_leaf_msg_id`）**：优先保留本机 `local/view_state.json` 记录的 `active_leaf_msg_id`（前提是该节点在合并消息树中存在且 `deleted == false`）；若该节点缺失或已软删除，则自动回退到合并消息树中 **`HLC` 最大的未删除叶节点**（空会话则为 `null`）。

---

## 6. 预留客户端端到端加密（E2EE）信封结构

为保护角色扮演对话隐私，协议从 v0.1 起在 `vault/meta/vault.json` 与同步传输编解码层预留 E2EE 信封接口（**v0.3 先行落地明文同步 `envelope_version: 0`，v0.4 开放可选 E2EE `envelope_version: 1`**）：

```json
{
  "vault_format_version": 1,
  "vault_id": "0195a3af-...",
  "gc_epoch": 1,
  "encryption": {
    "enabled": false,
    "envelope_version": 0,
    "kdf": "argon2id",
    "kdf_salt_b64": null,
    "cipher": "xchacha20poly1305",
    "key_check_tag": null
  }
}
```
> **注**：`gc_epoch` 为无符号 64 位整数（`u64`，新建 Vault 默认值为 `1`），仅在剔除或隔离失联设备并准备物理清理其未确认墓碑前单调递增（`+1`）。
> **注（v0.3 实现）**：`sync/envelope.rs` 当前仅支持明文 `envelope_version: 0` 直通；遇到 `encryption.enabled == true`、`envelope_version > 0` 或带 `DSKE1` 魔数头的载荷时直接以 `FormatUnsupported` 拒绝，防止旧客户端写入破坏 v0.4 加密 Vault。

当未来开启 `envelope_version: 1` 时：
- 远端存储对象仅保存加密信封（`magic("DSKE1") || nonce(24B) || ciphertext || poly1305_tag(16B)`），主密钥由用户口令经 `Argon2id` 在本地派生并存于系统安全存储，WebDAV / S3 服务端全程无法窥探对话内容与角色设定。
- 本地 `vault/` 与 `local/index.db` 保持透明解密访问，不破坏同步逻辑与全文搜索体验。

---

## 7. v0.2.0 增量字段与本地目录扩展

1. **预设可选字段（向后兼容）**：`PresetData` 增量新增可选字段 `reasoning` 与 `context`，均标注 `#[serde(default, skip_serializing_if = "Option::is_none")]`。未启用这些字段的旧版预设在序列化与计算 `content_hash` 时保持字节级不变。
2. **本地非同步目录新增**：
   - `local/usage/ledger-YYYY-MM.jsonl`：按月分片的调用与 Token 消费账本（不含对话正文与 API Key，可选随备份导出）。
   - `local/fonts/`：用户手动导入的 TTF / OTF / TTC 字体文件及元数据。
   - `local/backups/`：手动与定时自动生成的 `.dtbak` 备份包与覆盖恢复前快照。
   - `local/updates/`：Android 应用内更新下载的安装包临时缓存（可一键清理）。
   - `local/cache/avatars/`：关于页作者 GitHub 头像 7 天本地缓存（可一键清理）。
3. **备份归档格式（`.dtbak`）**：基于标准 ZIP 容器并附带 `manifest.json`（含 `format_version`、范围、条数与 `app_version`）。严禁将 API Key 写入归档；解包强制防范路径穿越与 Zip Bomb。`merge` 模式按 HLC 与 `content_hash` 合并并将冲突副本保留至 `vault/conflicts/`；`replace` 模式在切换目录前强制创建当前数据回滚快照。
4. **安全孤立附件回收（GC）**：扫描 `vault/blobs/` 时将所有实体文件（包括 `deleted == true` 墓碑及 `vault/conflicts/` 冲突副本）中引用的 `blobs/...` 路径均视为存活引用，默认先 `dry_run` 预览确认后才执行物理删除。

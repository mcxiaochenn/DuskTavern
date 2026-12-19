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
│   │   └── vault.json                      # 仓库元信息（格式版本、vault_id、E2EE 信封头）
│   ├── characters/
│   │   └── <uuidv7>.json                   # 单角色卡独立文件
│   ├── personas/
│   │   └── <uuidv7>.json                   # 单 User 人设独立文件
│   ├── world_info/
│   │   └── <uuidv7>.json                   # 单世界书独立文件
│   ├── presets/
│   │   └── <uuidv7>.json                   # 单模型预设/Prompt 编排独立文件（不含密钥）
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
    ├── sync_state.json                     # 上次同步基线快照（路径 -> hash / etag / hlc）
    ├── device.json                         # 本机唯一 device_id（UUIDv4）与设备别名
    ├── thumbnails/                         # 移动端压缩头像缩略图缓存
    └── logs/                               # 脱敏后的滚动运行日志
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
- **`hlc`**：格式 `<wall_ms:13位>-<logical_counter:4位零填充>-<device_short:8位>`。按字典序比较即可得到全序关系，消除多端系统时钟轻微偏移导致的排序错乱。
- **`rev`**：单实体递增整数版本号，每次修改 +1。
- **`content_hash`**：对规范化业务载荷（不含易变传输头）计算的 `SHA-256`，用于零误判变更检测。
- **软删除与墓碑回收**：删除实体时不直接物理删文件，而是置 `deleted: true`、`deleted_at` 并更新 `hlc`/`rev`，同步至各端后再由可配置 GC 窗口（默认 30 天）统一清理墓碑，防止离线设备重新把已删数据“复活”。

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
    "extensions": {}
  }
}
```
> **注**：`provider_profile_ref` 仅关联本机安全存储的端点配置 ID，绝不存放任何 API Key。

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
    "active_leaf_msg_id": "0195a3b9-...",
    "author_note": { "content": "", "depth": 4, "role": "system", "enabled": false },
    "message_count": 24,
    "last_message_preview": "..."
  }
}
```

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
  - `generation_mode`: `"swap" | "join"`（单角色视图切换或拼接全部群成员设定）

---

## 4. 本地 SQLite 索引（`local/index.db`）与重建策略

SQLite 仅保存查询投影与全文检索（FTS5）表：
- `idx_characters`（id, name, tags_json, avatar_blob, updated_hlc, deleted）
- `idx_chats`（id, kind[single|group], title, primary_char_id, message_count, updated_hlc, deleted）
- `idx_world_info` / `idx_presets` / `idx_personas`
- `fts_messages`（FTS5 虚拟表：chat_id, msg_id, speaker_name, content — 支持毫秒级历史聊天检索）
- `idx_conflicts`（未解决冲突文件列表）
- `meta_index_info`（`index_schema_version`、`last_rebuilt_at`）

### 重建与增量维护
- **正常写入**：每当 `vault/` 完成原子写盘后，同步更新对应 `index.db` 行。
- **增量同步后**：仅针对本次 Pull 变更的实体路径刷新对应索引记录。
- **全量重建（`rebuild_index()`）**：检测到 `index.db` 丢失、校验损坏或 `index_schema_version` 升级时，清空并扫描 `vault/` 全量重建，保证永不丢失用户数据。

---

## 5. 多端增量同步引擎协议

### 5.1 统一后端抽象（`SyncBackend` Trait）
```rust
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn list(&self, prefix: &str) -> Result<Vec<RemoteObjectMeta>, DuskError>;
    async fn head(&self, path: &str) -> Result<Option<RemoteObjectMeta>, DuskError>;
    async fn get(&self, path: &str) -> Result<Vec<u8>, DuskError>;
    async fn put(&self, path: &str, bytes: Vec<u8>, expected_etag: Option<&str>) -> Result<RemoteObjectMeta, DuskError>;
    async fn delete(&self, path: &str) -> Result<(), DuskError>;
}
```

### 5.2 首期后端适配与工程注意事项
1. **WebDAV**（NAS / 坚果云 / Alist / Nextcloud）：
   - 适配 **坚果云（Nutstore）** 等公共 WebDAV 服务的 QPS 限流（默认并发 `<= 2`，遇到 `429` / `503` 执行指数退避 + Jitter）。
   - 采用浅层目录列举（`PROPFIND Depth: 1`）遍历固定子目录，避免部分服务端禁用 `Depth: infinity`。
   - 对不严格返回强 `ETag` 的 WebDAV 服务，通过远端轻量清单 `vault/meta/sync_index.json`（或按文件 `content_hash` 比对）完成增量判定。
2. **S3 兼容存储**（AWS S3 / Cloudflare R2 / MinIO / 阿里云 OSS）：
   - 原生 AWS SigV4 签名，支持 Path-Style 与 Virtual-Host-Style 端点切换。
   - 利用 `ListObjectsV2` 分页拉取前缀清单与 `ETag`，二进制 `blobs/` 命中已存在即跳过上传（天然去重）。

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
    Planner->>Remote: 7. 先 Push 本地新增 blobs/，再 Push 实体与聊天文件
    Planner->>Local: 8. 原子更新 local/sync_state.json
    Planner->>Index: 9. 仅对变更文件执行 SQLite 增量重索引
```

### 5.4 非破坏性冲突解决策略
当同一路径在 **上次同步基线（Base）之后同时在本地与远端发生修改** 时，触发冲突处理，**严禁静默覆盖**：
1. **普通实体文件（Character / Persona / WorldInfo / Preset / Chat meta）**：
   - 若两方 `content_hash` 相同，视为收敛无冲突。
   - 若内容不同：保留 HLC 较大者作为主文件路径生效，将另一方完整写入 `vault/conflicts/<type>_<id>.conflict.<device_short>.<ts>.json`，写入 `idx_conflicts` 并在 UI「冲突中心」展示差异对比与一键选用/保留双份操作。
2. **聊天记录文件（`messages.jsonl`）**：
   - 双端并发修改同一会话的 `messages.jsonl` 时，**优先由 Rust 同步引擎按每行记录的 `UUIDv7`（`id` / `message_id`）+ `HLC` 执行行级自动合并（Line-Level Auto-Merge）**，避免日常跨端续聊频繁产生整文件 `.conflict` 副本：
     - **新增与不同 `message_id`**：按 `UUIDv7` 唯一标识合并并按 `HLC` 确定性排序，无损保留全部消息行。
     - **同一 `parent_id` 并发续写**：双端各自追加的不同 `message_id` 回复自动作为平级分支节点保留在消息树中，用户可自由切换分支。
     - **仅同一条 `message_id` 内容分叉时保留分支或候选回复**：当双端修改了相同的 `message_id` 且 `content_hash` 不一致时，保留 `HLC` 较新版本为当前生效内容，将另一端分叉内容自动追加为该消息的候选回复（写入 `swipes[]` 并标注 `conflict_origin`）或独立分支节点，并在 UI 给出轻量提示，确保一字不丢。
     - **极端兜底**：仅当远端/本地某侧 `messages.jsonl` 出现无法解析的截断或语法损坏时，才将异常原文件归档至 `vault/conflicts/` 防止数据丢失。

---

## 6. 预留客户端端到端加密（E2EE）信封结构

为保护角色扮演对话隐私，协议从 v0.1 起在 `vault/meta/vault.json` 与同步传输编解码层预留 E2EE 信封接口（**v0.2 先行落地明文同步 `envelope_version: 0`，v0.3 开放可选 E2EE `envelope_version: 1`**）：

```json
{
  "vault_format_version": 1,
  "vault_id": "0195a3af-...",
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

当未来开启 `envelope_version: 1` 时：
- 远端存储对象仅保存加密信封（`magic("DSKE1") || nonce(24B) || ciphertext || poly1305_tag(16B)`），主密钥由用户口令经 `Argon2id` 在本地派生并存于系统安全存储，WebDAV / S3 服务端全程无法窥探对话内容与角色设定。
- 本地 `vault/` 与 `local/index.db` 保持透明解密访问，不破坏同步逻辑与全文搜索体验。

# DuskTavern 远程长期记忆 HTTP 协议规范（`http_custom` v1）

本文档定义 DuskTavern `http_custom` 远程记忆后端的极简 REST 契约，方便开发者在自有服务器 / 家庭 NAS 上使用 Rust、Go、Python 或 Node.js 快速搭建自定义长期记忆服务（如 `PostgreSQL + pgvector` + 本地 Embedding 模型），手机端零算力直连。

---

## 1. 基础约定

- **Base URL**：例如 `https://memory.example.internal` 或 `http://192.168.1.10:8080`（严禁在 URL 中嵌入 `user:pass@`、查询参数或片段）。
- **鉴权方式**：
  - 若用户在客户端系统安全存储中配置了密钥，客户端会在每个请求附加 `Authorization: Bearer <token>`。
  - 若用户配置了非敏感自定义请求头（`extra_headers`），客户端会一并透传。
  - 客户端**禁用 HTTP 自动重定向**，防止凭据随跨源重定向泄露。
- **幂等键**：所有写入接口（`POST /banks/{namespace}/ingest`）均同时在请求头 `Idempotency-Key` 与请求体 `idempotency_key` 中携带 `<session_id>:<msg_range>`，服务端应据此去重，保证离线 Outbox 补推时绝不产生重复记忆。
- **超时与熔断**：客户端召回默认设置 `1500ms` 硬超时（可在后端设置中调整）；超时或网络不可达时客户端将降级跳过本次远端召回，绝不阻塞主对话发送。
- **数据格式**：统一 `Content-Type: application/json; charset=utf-8`，时间戳采用 UTC RFC 3339 毫秒格式（`YYYY-MM-DDTHH:MM:SS.sssZ`）。

---

## 2. 端点清单（共 6 个端点）

### 2.1 健康检查：`GET /health`
用于测试连通性、展示延迟以及触发离线 Outbox 自动补推。

- **Response `200 OK`**：
```json
{
  "status": "ok",
  "version": "1.0.0",
  "message": "ready"
}
```

### 2.2 拉取核心印象：`GET /banks/{namespace}/core`
在组装 Prompt 时并发调用；拉取成功后客户端会在本机 `local/memory_cache/<bank_id>.json` 缓存一份快照，离线时自动回退使用。

- **Response `200 OK`**：
```json
{
  "facts": [
    {
      "id": "0195a3c1-7c4e-7000-8a1b-4c5d6e7f8001",
      "key": "user_alias",
      "content": "用户自称旅人，偏好雨夜在暮光酒馆听故事",
      "category": "profile",
      "updated_at": "2026-12-31T12:00:00.000Z"
    }
  ]
}
```

### 2.3 语义/关键词召回：`POST /banks/{namespace}/recall`
在组装 Prompt 时与 `GET /core` 并发调用，受 `timeout_ms` 熔断保护。

- **Request Body**：
```json
{
  "query": "你还记得那枚黄铜怀表吗？",
  "recent_messages": ["昨天我们在北港码头告别。"],
  "token_budget": 1024,
  "max_items": 8
}
```
- **Response `200 OK`**：
```json
{
  "items": [
    {
      "id": "0195a3c2-7c4e-7000-8a1b-4c5d6e7f8002",
      "content": "在暮光酒馆壁炉旁，艾琳送给旅人一枚旧黄铜怀表作为信物。",
      "tags": ["怀表", "信物"],
      "importance": 9,
      "score": 0.94,
      "created_at": "2026-12-31T11:30:00.000Z",
      "source_chat_id": "0195a3b4-..."
    }
  ]
}
```

### 2.4 记忆写入/摄取：`POST /banks/{namespace}/ingest`
同时支持客户端提取（`mode: "extracted"`）与服务端提取（`mode: "messages"`）两种模式；均携带 `Idempotency-Key` 头。

- **Request Body（`ClientSide` 客户端提取模式）**：
```json
{
  "mode": "extracted",
  "idempotency_key": "chat-01:msg-10..msg-14",
  "core_ops": [
    {
      "op": "upsert",
      "id": null,
      "key": "favorite_drink",
      "content": "旅人最喜欢琥珀蜜酒",
      "category": "preference"
    }
  ],
  "episodes": [
    {
      "content": "两人约定满月时前往北港寻找星图。",
      "tags": ["北港", "星图"],
      "importance": 8,
      "source_chat_id": "chat-01",
      "source_msg_id": "msg-14"
    }
  ]
}
```

- **Request Body（`ServerSide` 服务端提取模式）**：
```json
{
  "mode": "messages",
  "idempotency_key": "chat-01:msg-10..msg-14",
  "session_id": "chat-01",
  "msg_range": "msg-10..msg-14",
  "messages": [
    {
      "id": "msg-10",
      "role": "user",
      "speaker_name": "旅人",
      "content": "下周满月我们一起去北港吧。",
      "created_at": "2026-12-31T12:00:00.000Z"
    }
  ]
}
```

- **Response `200 OK`**：
```json
{
  "core_upserted": 1,
  "core_deleted": 0,
  "episodes_added": 1,
  "messages_ingested": 0
}
```

### 2.5 分页浏览与搜索：`GET /banks/{namespace}/entries`
供客户端「记忆库」管理页浏览和搜索条目。

- **Query Parameters**：
  - `kind`（可选）：`core` 或 `episode`
  - `q`（可选）：搜索关键词
  - `limit`（默认 `50`）
  - `offset`（默认 `0`）
- **Response `200 OK`**：
```json
{
  "core_facts": [],
  "episodes": [],
  "total_core": 0,
  "total_episodes": 0
}
```

### 2.6 手动增删改：`POST /banks/{namespace}/entries/mutate`
供用户在「记忆库」管理页手动编辑或删除单条核心印象或事件回忆。

- **Request Body**（四选一，`op` 区分）：
  - `{ "op": "upsert_core", "id": "...", "key": "...", "content": "...", "category": "general", "updated_at": "...", "deleted": false }`
  - `{ "op": "delete_core", "id": "..." }`
  - `{ "op": "upsert_episode", "schema_version": 1, "id": "...", ... }`
  - `{ "op": "delete_episode", "id": "..." }`
- **Response `200 OK`**：`{ "ok": true }`

---

## 3. 错误码约定

- `401` / `403`：客户端映射为 `AuthFailed`（鉴权失败，提示检查密钥）。
- `404`：客户端映射为 `NotFound`（部分读接口视为空库）。
- `429` / `503`：客户端映射为可重试错误，写入任务自动进入 `local/memory_outbox.jsonl` 等待补推。
- `5xx` / 网络超时：召回直接降级跳过并记录本地诊断日志；写入自动入队 Outbox。

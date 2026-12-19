# 依赖许可证例外审计台账（License Exceptions Ledger）

本文件用于登记经项目维护者**人工显式审批**的受限许可证例外依赖（例如在确无宽松替代品且保持文件级隔离前提下的 `MPL-2.0` 依赖），与 [AGENTS.md](../AGENTS.md) §2、[ARCHITECTURE.md](./ARCHITECTURE.md) §6.1 及 `rust/deny.toml` 保持一致。

## 审批规则

1. 自动放行白名单（无需登记于本台账）：`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`BSL-1.0`、`CC0-1.0`、`Unlicense`、`Unicode-3.0`。
2. 绝对禁止（不接受例外申请）：任何版本的 `GPL-*`、`AGPL-*`、`SSPL-*`、`BUSL-*`、静态链接 `LGPL-*` 及无明确许可证的依赖。
3. 受限协议例外（如 `MPL-2.0`）必须在 `rust/deny.toml` 的 `[[licenses.exceptions]]`（仅允许 `cargo-deny` 合法键 `name` 与 `allow`，禁止写入未知自定义键；说明与 PR 链接以 TOML `#` 注释形式附注）或 Dart 许可审计脚本配置中同步登记，并在下表留档。

## 已审批例外清单

当前**无**已审批例外依赖。

| 生态 | 包名与版本约束 | SPDX 许可 | 文件级隔离说明 | 审批 PR 链接 | 审批日期 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| _暂无_ | — | — | — | — | — |

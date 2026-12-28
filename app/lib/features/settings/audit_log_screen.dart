import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const List<(String?, String)> _kCategories = <(String?, String)>[
  (null, '全部'),
  ('character', '角色'),
  ('chat', '对话'),
  ('world_info', '世界书'),
  ('persona', '人设'),
  ('preset', '预设'),
  ('provider', '模型端点'),
  ('appearance', '外观'),
  ('log_policy', '日志设置'),
  ('system', '系统'),
];

const List<(int?, String)> _kRetentionDayPresets = <(int?, String)>[
  (null, '不限时间'),
  (7, '保留 1 周'),
  (30, '保留 1 个月'),
  (90, '保留 3 个月'),
];

const List<(int?, String)> _kMaxEntryPresets = <(int?, String)>[
  (null, '不限条数'),
  (50, '近 50 条'),
  (100, '近 100 条'),
  (1000, '近 1000 条'),
];

/// Sanitized local audit log settings and viewer (`/settings/logs`).
class AuditLogScreen extends ConsumerStatefulWidget {
  const AuditLogScreen({super.key});

  @override
  ConsumerState<AuditLogScreen> createState() => _AuditLogScreenState();
}

class _AuditLogScreenState extends ConsumerState<AuditLogScreen> {
  bool _isUpdatingPolicy = false;
  bool _isPruning = false;
  bool _isExporting = false;
  bool _isClearing = false;

  Future<void> _updatePolicy(AuditLogPolicyDto next) async {
    if (_isUpdatingPolicy) {
      return;
    }
    setState(() => _isUpdatingPolicy = true);
    try {
      await ref.read(auditLogPolicyProvider.notifier).savePolicy(next);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('更新日志设置失败：${_formatError(error)}')),
      );
    } finally {
      if (mounted) {
        setState(() => _isUpdatingPolicy = false);
      }
    }
  }

  Future<void> _promptCustomMaxEntries(AuditLogPolicyDto current) async {
    final customCount = await showDialog<int>(
      context: context,
      builder:
          (dialogContext) =>
              _CustomMaxEntriesDialog(initialCount: current.maxEntries ?? 200),
    );

    if (customCount == null || !mounted) {
      return;
    }
    await _updatePolicy(
      AuditLogPolicyDto(
        enabled: current.enabled,
        retentionDays: current.retentionDays,
        maxEntries: customCount,
      ),
    );
  }

  Future<void> _pruneNow() async {
    if (_isPruning) {
      return;
    }
    setState(() => _isPruning = true);
    try {
      final res = await ref.read(auditLogListProvider.notifier).pruneNow();
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            '清理完成：移除 ${res.removedCount} 条，当前保留 ${res.remainingCount} 条',
          ),
        ),
      );
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('清理失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isPruning = false);
      }
    }
  }

  Future<void> _exportLogs() async {
    if (_isExporting) {
      return;
    }
    setState(() => _isExporting = true);
    try {
      final jsonl = await ref.read(auditLogListProvider.notifier).exportJsonl();
      if (!mounted) {
        return;
      }
      if (jsonl.trim().isEmpty) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('当前没有可导出的日志记录')));
        return;
      }
      final savedPath = await ref
          .read(auditLogFileExporterProvider)
          .saveJsonl(
            suggestedFileName: 'dusktavern-change-logs.jsonl',
            jsonlContent: jsonl,
          );
      if (!mounted) {
        return;
      }
      if (savedPath != null) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('日志已导出至：$savedPath')));
      }
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('导出失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isExporting = false);
      }
    }
  }

  Future<void> _confirmClearAll() async {
    if (_isClearing) {
      return;
    }
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '清空全部日志？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '确定要清除所有本地变更日志记录吗？此操作不影响角色卡与对话数据。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('audit_clear_confirm_button'),
              label: '确认清空',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !mounted) {
      return;
    }
    setState(() => _isClearing = true);
    try {
      final removed = await ref.read(auditLogListProvider.notifier).clearAll();
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已清空 $removed 条变更日志')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('清空失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isClearing = false);
      }
    }
  }

  String _formatError(Object error) {
    if (error is DuskError) {
      return '${error.code.name}: ${error.detail}';
    }
    return error.toString();
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final policyAsync = ref.watch(auditLogPolicyProvider);
    final logsAsync = ref.watch(auditLogListProvider);
    final selectedCategory = ref.watch(auditLogCategoryFilterProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return SafeArea(
      bottom: false,
      child: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space4,
          DuskSpacing.pagePaddingHorizontal,
          bottomPadding,
        ),
        children: <Widget>[
          Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Row(
                    children: <Widget>[
                      IconButton(
                        key: const Key('audit_log_back_button'),
                        tooltip: '返回设置',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed: () => context.go(AppRoutes.settings),
                        icon: Icon(
                          Icons.arrow_back_rounded,
                          color: colors.textPrimary,
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      Expanded(
                        child: Text(
                          '变更日志',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                      IconButton(
                        key: const Key('audit_log_refresh_button'),
                        tooltip: '刷新日志',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed:
                            () =>
                                ref
                                    .read(auditLogListProvider.notifier)
                                    .refresh(),
                        icon: Icon(
                          Icons.refresh_rounded,
                          color: colors.textSecondary,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  SquircleCard(
                    borderRadius: DuskRadius.md,
                    color: Color.alphaBlend(
                      colors.semanticInfoTint,
                      colors.surfaceElevated1,
                    ),
                    borderColor: colors.borderStrong,
                    padding: const EdgeInsets.all(DuskSpacing.space4),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Icon(
                          Icons.shield_outlined,
                          size: 20,
                          color: colors.semanticInfo,
                        ),
                        const SizedBox(width: DuskSpacing.space3),
                        Expanded(
                          child: Text(
                            '日志默认关闭；开启后仅在本机记录脱敏后的操作变更，绝不保存聊天内容与 API Key。',
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildPolicyCard(colors: colors, policyAsync: policyAsync),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildLogsSection(
                    colors: colors,
                    logsAsync: logsAsync,
                    selectedCategory: selectedCategory,
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildPolicyCard({
    required DuskThemeColors colors,
    required AsyncValue<AuditLogPolicyDto> policyAsync,
  }) {
    return switch (policyAsync) {
      AsyncLoading() => const SquircleCard(
        borderRadius: DuskRadius.lg,
        padding: EdgeInsets.all(DuskSpacing.space5),
        child: Center(child: CircularProgressIndicator()),
      ),
      AsyncError(:final error) => SquircleCard(
        borderRadius: DuskRadius.lg,
        padding: const EdgeInsets.all(DuskSpacing.space5),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              '读取日志配置失败',
              style: DuskTypography.title(colors.semanticDanger),
            ),
            const SizedBox(height: DuskSpacing.space2),
            Text(
              _formatError(error),
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
            const SizedBox(height: DuskSpacing.space3),
            DuskPillButton(
              label: '重试',
              variant: DuskPillButtonVariant.secondary,
              onPressed:
                  () => ref.read(auditLogPolicyProvider.notifier).refresh(),
            ),
          ],
        ),
      ),
      AsyncData(:final value) => _buildPolicyCardContent(
        colors: colors,
        policy: value,
      ),
    };
  }

  Widget _buildPolicyCardContent({
    required DuskThemeColors colors,
    required AuditLogPolicyDto policy,
  }) {
    final isCustomCount =
        policy.maxEntries != null &&
        !_kMaxEntryPresets.any((p) => p.$1 == policy.maxEntries);

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          SwitchListTile(
            key: const Key('audit_log_enabled_switch'),
            contentPadding: EdgeInsets.zero,
            value: policy.enabled,
            onChanged:
                _isUpdatingPolicy
                    ? null
                    : (enabled) => _updatePolicy(
                      AuditLogPolicyDto(
                        enabled: enabled,
                        retentionDays: policy.retentionDays,
                        maxEntries: policy.maxEntries,
                      ),
                    ),
            title: Text(
              '记录变更日志',
              style: DuskTypography.title(colors.textPrimary),
            ),
            subtitle: Text(
              formatAuditPolicySummary(policy),
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ),
          const SizedBox(height: DuskSpacing.space3),
          Text('按时间自动清理', style: DuskTypography.subtitle(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              for (final (days, label) in _kRetentionDayPresets)
                ChoiceChip(
                  key: Key('audit_days_${days ?? 'none'}'),
                  label: Text(label),
                  selected: policy.retentionDays == days,
                  onSelected:
                      _isUpdatingPolicy
                          ? null
                          : (_) => _updatePolicy(
                            AuditLogPolicyDto(
                              enabled: policy.enabled,
                              retentionDays: days,
                              maxEntries: policy.maxEntries,
                            ),
                          ),
                ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space4),
          Text('按条数自动清理', style: DuskTypography.subtitle(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              for (final (count, label) in _kMaxEntryPresets)
                ChoiceChip(
                  key: Key('audit_count_${count ?? 'none'}'),
                  label: Text(label),
                  selected: policy.maxEntries == count,
                  onSelected:
                      _isUpdatingPolicy
                          ? null
                          : (_) => _updatePolicy(
                            AuditLogPolicyDto(
                              enabled: policy.enabled,
                              retentionDays: policy.retentionDays,
                              maxEntries: count,
                            ),
                          ),
                ),
              ChoiceChip(
                key: const Key('audit_count_custom'),
                label: Text(
                  isCustomCount ? '自定义（近 ${policy.maxEntries} 条）' : '自定义条数',
                ),
                selected: isCustomCount,
                onSelected:
                    _isUpdatingPolicy
                        ? null
                        : (_) => _promptCustomMaxEntries(policy),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space4),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: const Key('audit_prune_now_button'),
                label: '立即清理',
                icon: Icons.cleaning_services_outlined,
                variant: DuskPillButtonVariant.subtle,
                isLoading: _isPruning,
                onPressed: _pruneNow,
              ),
              DuskPillButton(
                key: const Key('audit_export_button'),
                label: '导出日志',
                icon: Icons.download_outlined,
                variant: DuskPillButtonVariant.secondary,
                isLoading: _isExporting,
                onPressed: _exportLogs,
              ),
              DuskPillButton(
                key: const Key('audit_clear_button'),
                label: '清空全部',
                icon: Icons.delete_sweep_outlined,
                variant: DuskPillButtonVariant.danger,
                isLoading: _isClearing,
                onPressed: _confirmClearAll,
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildLogsSection({
    required DuskThemeColors colors,
    required AsyncValue<AuditLogPageDto> logsAsync,
    required String? selectedCategory,
  }) {
    final totalCount = switch (logsAsync) {
      AsyncData(:final value) => value.totalCount,
      _ => 0,
    };

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Row(
          children: <Widget>[
            Expanded(
              child: Text(
                '记录明细（共 $totalCount 条）',
                style: DuskTypography.title(colors.textPrimary),
              ),
            ),
          ],
        ),
        const SizedBox(height: DuskSpacing.space2),
        SizedBox(
          height: DuskSpacing.minTouchTarget,
          child: ListView(
            scrollDirection: Axis.horizontal,
            children: <Widget>[
              for (final (cat, label) in _kCategories) ...<Widget>[
                Padding(
                  padding: const EdgeInsets.only(right: DuskSpacing.space2),
                  child: ChoiceChip(
                    key: Key('audit_filter_${cat ?? 'all'}'),
                    label: Text(label),
                    selected: selectedCategory == cat,
                    onSelected:
                        (_) => ref
                            .read(auditLogCategoryFilterProvider.notifier)
                            .select(cat),
                  ),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
        switch (logsAsync) {
          AsyncLoading() => const Padding(
            padding: EdgeInsets.symmetric(vertical: DuskSpacing.space6),
            child: Center(child: CircularProgressIndicator()),
          ),
          AsyncError(:final error) => SquircleCard(
            borderRadius: DuskRadius.md,
            padding: const EdgeInsets.all(DuskSpacing.space4),
            child: Text(
              '加载日志失败：${_formatError(error)}',
              style: DuskTypography.bodyCompact(colors.semanticDanger),
            ),
          ),
          AsyncData(:final value) when value.entries.isEmpty => SquircleCard(
            key: const Key('audit_log_empty_card'),
            borderRadius: DuskRadius.md,
            padding: const EdgeInsets.all(DuskSpacing.space5),
            child: Text(
              '暂无符合条件的变更日志。',
              textAlign: TextAlign.center,
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
          ),
          AsyncData(:final value) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              for (final entry in value.entries) ...<Widget>[
                _AuditLogEntryCard(entry: entry),
                const SizedBox(height: DuskSpacing.space2),
              ],
            ],
          ),
        },
      ],
    );
  }
}

class _AuditLogEntryCard extends StatelessWidget {
  const _AuditLogEntryCard({required this.entry});

  final AuditLogEntryDto entry;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final (statusFg, statusTint, statusLabel) = switch (entry.outcome) {
      'error' => (colors.semanticDanger, colors.semanticDangerTint, '失败'),
      'cancelled' => (colors.semanticWarning, colors.semanticWarningTint, '中止'),
      _ => (colors.semanticSuccess, colors.semanticSuccessTint, '成功'),
    };

    return SquircleCard(
      key: Key('audit_entry_${entry.id}'),
      borderRadius: DuskRadius.md,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              DecoratedBox(
                decoration: ShapeDecoration(
                  color: Color.alphaBlend(
                    colors.brandTintSubtle,
                    colors.surfaceElevated2,
                  ),
                  shape: DuskRadius.pillShape(),
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space2,
                    vertical: 2,
                  ),
                  child: Text(
                    _categoryLabel(entry.category),
                    style: DuskTypography.caption(colors.brandSecondary),
                  ),
                ),
              ),
              const SizedBox(width: DuskSpacing.space2),
              DecoratedBox(
                decoration: ShapeDecoration(
                  color: Color.alphaBlend(statusTint, colors.surfaceElevated2),
                  shape: DuskRadius.pillShape(),
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space2,
                    vertical: 2,
                  ),
                  child: Text(
                    statusLabel,
                    style: DuskTypography.caption(statusFg),
                  ),
                ),
              ),
              const Spacer(),
              Text(
                _formatLocalTime(entry.timestampMs),
                style: DuskTypography.mono(colors.textMuted),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            entry.summary,
            style: DuskTypography.bodyCompact(colors.textPrimary),
          ),
          if (entry.changedFields.isNotEmpty ||
              entry.errorCode != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Wrap(
              spacing: DuskSpacing.space1,
              runSpacing: DuskSpacing.space1,
              children: <Widget>[
                for (final field in entry.changedFields)
                  Text('#$field', style: DuskTypography.mono(colors.textMuted)),
                if (entry.errorCode != null)
                  Text(
                    entry.errorCode!,
                    style: DuskTypography.mono(colors.semanticDanger),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  static String _categoryLabel(String category) {
    return switch (category) {
      'character' => '角色',
      'chat' => '对话',
      'world_info' => '世界书',
      'persona' => '人设',
      'preset' => '预设',
      'provider' => '模型端点',
      'appearance' => '外观',
      'asset' => '图片资源',
      'log_policy' => '日志设置',
      'system' => '系统',
      final other => other,
    };
  }

  static String _formatLocalTime(int timestampMs) {
    final dt = DateTime.fromMillisecondsSinceEpoch(timestampMs).toLocal();
    final m = dt.month.toString().padLeft(2, '0');
    final d = dt.day.toString().padLeft(2, '0');
    final hh = dt.hour.toString().padLeft(2, '0');
    final mm = dt.minute.toString().padLeft(2, '0');
    final ss = dt.second.toString().padLeft(2, '0');
    return '$m-$d $hh:$mm:$ss';
  }
}

class _CustomMaxEntriesDialog extends StatefulWidget {
  const _CustomMaxEntriesDialog({required this.initialCount});

  final int initialCount;

  @override
  State<_CustomMaxEntriesDialog> createState() =>
      _CustomMaxEntriesDialogState();
}

class _CustomMaxEntriesDialogState extends State<_CustomMaxEntriesDialog> {
  late final TextEditingController _controller;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    _controller = TextEditingController(text: widget.initialCount.toString());
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _submit() {
    final parsed = int.tryParse(_controller.text.trim());
    if (parsed == null || parsed < 1 || parsed > 100000) {
      setState(() {
        _validationError = '请输入 1 到 100000 之间的整数';
      });
      return;
    }
    Navigator.of(context).pop(parsed);
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      key: const Key('audit_custom_count_dialog'),
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text('自定义保留条数', style: DuskTypography.title(colors.textPrimary)),
      content: TextField(
        key: const Key('audit_custom_count_field'),
        controller: _controller,
        autofocus: true,
        keyboardType: TextInputType.number,
        style: DuskTypography.mono(colors.textPrimary),
        decoration: InputDecoration(
          labelText: '保留最近日志条数（1 - 100000）',
          errorText: _validationError,
          filled: true,
          fillColor: colors.surfaceElevated2,
          border: OutlineInputBorder(
            borderRadius: BorderRadius.circular(DuskRadius.sm),
            borderSide: BorderSide(color: colors.borderSubtle),
          ),
        ),
        onSubmitted: (_) => _submit(),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('audit_custom_count_confirm'),
          label: '确定',
          onPressed: _submit,
        ),
      ],
    );
  }
}

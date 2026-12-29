import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:fl_chart/fl_chart.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Usage & token cost statistics screen (`/settings/usage`).
class UsageScreen extends ConsumerWidget {
  const UsageScreen({super.key});

  String _fmtTokens(BigInt n) {
    final v = n.toInt();
    if (v >= 1000000) return '${(v / 1000000).toStringAsFixed(2)}M';
    if (v >= 1000) return '${(v / 1000).toStringAsFixed(1)}k';
    return '$v';
  }

  Future<void> _exportCsv(BuildContext context, WidgetRef ref) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      final range = ref.read(usageRangeProvider);
      final csv = await ref
          .read(usageRepositoryProvider)
          .exportCsv(startTs: startIsoForUsageRange(range));
      await Clipboard.setData(ClipboardData(text: csv));
      if (!context.mounted) return;
      messenger.showSnackBar(const SnackBar(content: Text('已复制用量 CSV 到剪贴板')));
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'export_usage_csv',
        error: err,
        contextSummary: '导出用量 CSV 失败',
      );
      if (!context.mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '导出用量记录失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _confirmClear(BuildContext context, WidgetRef ref) async {
    final messenger = ScaffoldMessenger.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder:
          (ctx) => AlertDialog(
            title: const Text('清空用量记录'),
            content: const Text('将清空本机保存的所有历史 Token 统计记录，不会影响对话内容。'),
            actions: <Widget>[
              TextButton(
                onPressed: () => Navigator.of(ctx).pop(false),
                child: const Text('取消'),
              ),
              DuskPillButton(
                label: '确认清空',
                onPressed: () => Navigator.of(ctx).pop(true),
              ),
            ],
          ),
    );
    if (confirmed != true || !context.mounted) return;
    try {
      await ref.read(usageRepositoryProvider).clearUsage();
      if (!context.mounted) return;
      ref.invalidate(usageSummaryProvider);
      messenger.showSnackBar(const SnackBar(content: Text('已清空用量记录')));
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'clear_usage_records',
        error: err,
        contextSummary: '清空用量记录失败',
      );
      if (!context.mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '清空用量记录失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final range = ref.watch(usageRangeProvider);
    final group = ref.watch(usageGroupProvider);
    final summaryAsync = ref.watch(usageSummaryProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return Scaffold(
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回设置',
          onPressed: () => context.go(AppRoutes.settings),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('用量统计'),
        actions: <Widget>[
          IconButton(
            tooltip: '计费规则',
            onPressed: () => context.push(AppRoutes.usagePricing),
            icon: const Icon(Icons.price_change_outlined),
          ),
          IconButton(
            tooltip: '导出 CSV',
            onPressed: () => _exportCsv(context, ref),
            icon: const Icon(Icons.download_outlined),
          ),
          IconButton(
            tooltip: '清空统计',
            onPressed: () => _confirmClear(context, ref),
            icon: const Icon(Icons.delete_outline_rounded),
          ),
        ],
      ),
      body: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space3,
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
                  Wrap(
                    spacing: DuskSpacing.space2,
                    runSpacing: DuskSpacing.space2,
                    children: <Widget>[
                      for (final (preset, label)
                          in <(UsageRangePreset, String)>[
                            (UsageRangePreset.today, '今日'),
                            (UsageRangePreset.days7, '7 天'),
                            (UsageRangePreset.days30, '30 天'),
                            (UsageRangePreset.thisMonth, '本月'),
                          ])
                        DuskOptionPill(
                          label: label,
                          selected: range == preset,
                          onTap:
                              () => ref
                                  .read(usageRangeProvider.notifier)
                                  .select(preset),
                        ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  switch (summaryAsync) {
                    AsyncData(:final value) => Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space5),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: <Widget>[
                              Text(
                                '汇总概览',
                                style: DuskTypography.title(colors.textPrimary),
                              ),
                              const SizedBox(height: DuskSpacing.space3),
                              Wrap(
                                spacing: DuskSpacing.space5,
                                runSpacing: DuskSpacing.space3,
                                children: <Widget>[
                                  _StatCell(
                                    '请求数',
                                    '${value.totals.requestCount}',
                                  ),
                                  _StatCell(
                                    '输入',
                                    _fmtTokens(value.totals.promptTokens),
                                  ),
                                  _StatCell(
                                    '缓存命中',
                                    _fmtTokens(value.totals.cachedPromptTokens),
                                  ),
                                  _StatCell(
                                    '输出',
                                    _fmtTokens(value.totals.completionTokens),
                                  ),
                                  _StatCell(
                                    '思考',
                                    _fmtTokens(value.totals.reasoningTokens),
                                  ),
                                ],
                              ),
                              if (value.totals.costs.isNotEmpty) ...<Widget>[
                                const SizedBox(height: DuskSpacing.space3),
                                Wrap(
                                  spacing: DuskSpacing.space3,
                                  children: <Widget>[
                                    for (final c in value.totals.costs)
                                      Text(
                                        '估算费用：${c.currency} ${c.amount.toStringAsFixed(4)}',
                                        style: DuskTypography.subtitle(
                                          colors.brandPrimary,
                                        ),
                                      ),
                                  ],
                                ),
                              ],
                              const SizedBox(height: DuskSpacing.space2),
                              Text(
                                '价格仅供参考，实际账单以各模型厂商官方为准。',
                                style: DuskTypography.caption(colors.textMuted),
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: DuskSpacing.space4),
                        SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space5),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: <Widget>[
                              Text(
                                '分组维度',
                                style: DuskTypography.title(colors.textPrimary),
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                              Wrap(
                                spacing: DuskSpacing.space2,
                                runSpacing: DuskSpacing.space2,
                                children: <Widget>[
                                  for (final (g, label)
                                      in <(UsageGroupByDto, String)>[
                                        (UsageGroupByDto.day, '按日'),
                                        (UsageGroupByDto.model, '按模型'),
                                        (UsageGroupByDto.provider, '按端点'),
                                        (UsageGroupByDto.character, '按角色'),
                                        (UsageGroupByDto.chat, '按会话'),
                                      ])
                                    DuskOptionPill(
                                      label: label,
                                      selected: group == g,
                                      onTap:
                                          () => ref
                                              .read(usageGroupProvider.notifier)
                                              .select(g),
                                    ),
                                ],
                              ),
                              if (group == UsageGroupByDto.day &&
                                  value.buckets.isNotEmpty) ...<Widget>[
                                const SizedBox(height: DuskSpacing.space4),
                                SizedBox(
                                  height: 180,
                                  child: BarChart(
                                    BarChartData(
                                      gridData: const FlGridData(show: false),
                                      borderData: FlBorderData(show: false),
                                      titlesData: const FlTitlesData(
                                        show: false,
                                      ),
                                      barGroups: <BarChartGroupData>[
                                        for (
                                          var i = 0;
                                          i < value.buckets.length;
                                          i++
                                        )
                                          BarChartGroupData(
                                            x: i,
                                            barRods: <BarChartRodData>[
                                              BarChartRodData(
                                                toY:
                                                    (value
                                                                .buckets[i]
                                                                .totals
                                                                .promptTokens +
                                                            value
                                                                .buckets[i]
                                                                .totals
                                                                .completionTokens)
                                                        .toDouble(),
                                                color: colors.brandPrimary,
                                                width: 12,
                                                borderRadius:
                                                    BorderRadius.circular(4),
                                              ),
                                            ],
                                          ),
                                      ],
                                    ),
                                  ),
                                ),
                              ],
                              const SizedBox(height: DuskSpacing.space3),
                              if (value.buckets.isEmpty)
                                Text(
                                  '所选时间段暂无用量记录。',
                                  style: DuskTypography.bodyCompact(
                                    colors.textSecondary,
                                  ),
                                )
                              else
                                for (final b in value.buckets)
                                  ListTile(
                                    dense: true,
                                    contentPadding: EdgeInsets.zero,
                                    title: Text(
                                      b.label.isEmpty ? b.key : b.label,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                    ),
                                    subtitle: Text(
                                      '${b.totals.requestCount} 次 · ↑${_fmtTokens(b.totals.promptTokens)} ↓${_fmtTokens(b.totals.completionTokens)}',
                                    ),
                                    trailing:
                                        b.totals.costs.isNotEmpty
                                            ? Text(
                                              '${b.totals.costs.first.currency} ${b.totals.costs.first.amount.toStringAsFixed(4)}',
                                              style: DuskTypography.mono(
                                                colors.textSecondary,
                                              ),
                                            )
                                            : null,
                                  ),
                            ],
                          ),
                        ),
                      ],
                    ),
                    AsyncError(:final error) => SquircleCard(
                      padding: const EdgeInsets.all(DuskSpacing.space4),
                      child: Text(
                        formatUserFriendlyError(
                          error,
                          fallback: '暂时无法读取用量统计，请稍后重试。',
                        ),
                      ),
                    ),
                    _ => const Center(child: CircularProgressIndicator()),
                  },
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _StatCell extends StatelessWidget {
  const _StatCell(this.label, this.value);

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(value, style: DuskTypography.title(colors.textPrimary)),
        Text(label, style: DuskTypography.caption(colors.textMuted)),
      ],
    );
  }
}

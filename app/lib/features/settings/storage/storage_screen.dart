import 'package:dusk_tavern/core/providers/backup_storage_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

String _formatBytes(int bytes) {
  if (bytes >= 1024 * 1024 * 1024) {
    return '${(bytes / (1024 * 1024 * 1024)).toStringAsFixed(2)} GB';
  }
  if (bytes >= 1024 * 1024) {
    return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
  }
  if (bytes >= 1024) {
    return '${(bytes / 1024).toStringAsFixed(1)} KB';
  }
  return '$bytes B';
}

/// Storage usage breakdown & cleanup screen (`/settings/storage`).
class StorageScreen extends ConsumerStatefulWidget {
  const StorageScreen({super.key});

  @override
  ConsumerState<StorageScreen> createState() => _StorageScreenState();
}

class _StorageScreenState extends ConsumerState<StorageScreen> {
  bool _busy = false;

  CacheKindDto? _cacheKindForKey(String key) {
    return switch (key) {
      'thumbnails' || 'cache_thumbnails' => CacheKindDto.thumbnails,
      'updates' || 'cache_updates' => CacheKindDto.updates,
      'avatars' || 'cache_avatars' => CacheKindDto.avatars,
      _ => null,
    };
  }

  Future<void> _clearCache(CacheKindDto kind, String label) async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final freed = await ref
          .read(backupStorageRepositoryProvider)
          .clearStorageCache(kind);
      ref.invalidate(storageReportProvider);
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('已清理$label，释放 ${_formatBytes(freed)}')),
      );
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'clear_cache',
        error: err,
        contextSummary: '清理缓存失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(formatUserFriendlyError(err, fallback: '清理失败，请稍后重试。')),
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _runOrphanGc() async {
    if (_busy) return;
    setState(() => _busy = true);
    final repo = ref.read(backupStorageRepositoryProvider);
    try {
      final dry = await repo.gcOrphanBlobs(dryRun: true);
      if (!mounted) return;
      setState(() => _busy = false);
      if (dry.orphanCount.toInt() == 0) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('没有发现可清理的无用附件')));
        return;
      }
      final confirmed = await showDialog<bool>(
        context: context,
        builder:
            (ctx) => AlertDialog(
              title: const Text('清理无用附件'),
              content: Text(
                '发现 ${dry.orphanCount} 个不再使用的图片或附件，'
                '合计 ${_formatBytes(dry.freedBytes.toInt())}。清理不会影响现有角色与对话，确定清理吗？',
              ),
              actions: <Widget>[
                TextButton(
                  onPressed: () => Navigator.of(ctx).pop(false),
                  child: const Text('取消'),
                ),
                DuskPillButton(
                  key: const Key('storage_gc_confirm_button'),
                  label: '确认清理',
                  variant: DuskPillButtonVariant.danger,
                  onPressed: () => Navigator.of(ctx).pop(true),
                ),
              ],
            ),
      );
      if (confirmed != true || !mounted) return;
      setState(() => _busy = true);
      final done = await repo.gcOrphanBlobs(dryRun: false);
      ref.invalidate(storageReportProvider);
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            '已清理 ${done.orphanCount} 个无用附件，释放 ${_formatBytes(done.freedBytes.toInt())}',
          ),
        ),
      );
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'gc_orphan_blobs',
        error: err,
        contextSummary: '清理无用附件失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '扫描无用附件失败，请稍后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _vacuumIndex() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final freed =
          await ref.read(backupStorageRepositoryProvider).vacuumLocalIndex();
      ref.invalidate(storageReportProvider);
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('空间优化完成，释放 ${_formatBytes(freed)}')),
      );
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'vacuum_local_index',
        error: err,
        contextSummary: '优化存储空间失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '空间优化失败，请稍后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final reportAsync = ref.watch(storageReportProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final palette = <Color>[
      colors.brandPrimary,
      colors.brandPrimaryDeep,
      colors.semanticInfo,
      colors.semanticSuccess,
      colors.semanticWarning,
      colors.textSecondary,
    ];

    return Scaffold(
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回设置',
          onPressed: () => context.go(AppRoutes.settings),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('存储占用'),
        actions: <Widget>[
          IconButton(
            tooltip: '重新扫描',
            onPressed:
                _busy ? null : () => ref.invalidate(storageReportProvider),
            icon: const Icon(Icons.refresh_rounded),
          ),
        ],
      ),
      body: reportAsync.when(
        data: (report) {
          final total = report.totalBytes.toInt();
          return ListView(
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
                      SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: const EdgeInsets.all(DuskSpacing.space4),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              '总占用空间',
                              style: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space1),
                            Text(
                              _formatBytes(total),
                              key: const Key('storage_total_bytes'),
                              style: DuskTypography.display(colors.textPrimary),
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            ClipRRect(
                              borderRadius: BorderRadius.circular(
                                DuskRadius.pill,
                              ),
                              child: SizedBox(
                                height: 12,
                                child: Row(
                                  children: <Widget>[
                                    if (total <= 0)
                                      Expanded(
                                        child: ColoredBox(
                                          color: colors.surfaceElevated2,
                                        ),
                                      )
                                    else
                                      for (
                                        var i = 0;
                                        i < report.categories.length;
                                        i++
                                      )
                                        if (report.categories[i].sizeBytes
                                                .toInt() >
                                            0)
                                          Expanded(
                                            flex: report.categories[i].sizeBytes
                                                .toInt()
                                                .clamp(1, 1 << 30),
                                            child: ColoredBox(
                                              color:
                                                  palette[i % palette.length],
                                            ),
                                          ),
                                  ],
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(height: DuskSpacing.space4),
                      _sectionLabel(colors, '分类详情'),
                      SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: EdgeInsets.zero,
                        child: Column(
                          children: <Widget>[
                            for (
                              var i = 0;
                              i < report.categories.length;
                              i++
                            ) ...<Widget>[
                              if (i > 0)
                                Divider(height: 1, color: colors.borderSubtle),
                              ListTile(
                                leading: Container(
                                  width: 12,
                                  height: 12,
                                  decoration: BoxDecoration(
                                    color: palette[i % palette.length],
                                    shape: BoxShape.circle,
                                  ),
                                ),
                                title: Text(
                                  report.categories[i].label,
                                  style: DuskTypography.subtitle(
                                    colors.textPrimary,
                                  ),
                                ),
                                subtitle: Text(
                                  '${report.categories[i].fileCount} 个文件 · '
                                  '${_formatBytes(report.categories[i].sizeBytes.toInt())}',
                                  style: DuskTypography.caption(
                                    colors.textSecondary,
                                  ),
                                ),
                                trailing:
                                    report.categories[i].clearable &&
                                            _cacheKindForKey(
                                                  report.categories[i].key,
                                                ) !=
                                                null
                                        ? TextButton(
                                          onPressed:
                                              _busy
                                                  ? null
                                                  : () => _clearCache(
                                                    _cacheKindForKey(
                                                      report.categories[i].key,
                                                    )!,
                                                    report.categories[i].label,
                                                  ),
                                          child: const Text('清理'),
                                        )
                                        : null,
                              ),
                            ],
                          ],
                        ),
                      ),
                      const SizedBox(height: DuskSpacing.space4),
                      _sectionLabel(colors, '维护工具'),
                      SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: const EdgeInsets.all(DuskSpacing.space4),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: <Widget>[
                            Row(
                              children: <Widget>[
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: <Widget>[
                                      Text(
                                        '清理无用附件',
                                        style: DuskTypography.subtitle(
                                          colors.textPrimary,
                                        ),
                                      ),
                                      Text(
                                        '发现 ${report.orphanBlobCount} 个不再使用的附件'
                                        '（${_formatBytes(report.orphanBlobBytes.toInt())}），清理不影响现有角色与对话',
                                        style: DuskTypography.caption(
                                          colors.textSecondary,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                                const SizedBox(width: DuskSpacing.space2),
                                DuskPillButton(
                                  key: const Key('storage_gc_button'),
                                  label: '立即清理',
                                  variant: DuskPillButtonVariant.secondary,
                                  onPressed: _busy ? null : _runOrphanGc,
                                ),
                              ],
                            ),
                            Divider(
                              height: DuskSpacing.space5,
                              color: colors.borderSubtle,
                            ),
                            Row(
                              children: <Widget>[
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: <Widget>[
                                      Text(
                                        '优化存储空间',
                                        style: DuskTypography.subtitle(
                                          colors.textPrimary,
                                        ),
                                      ),
                                      Text(
                                        '整理本地数据碎片以释放空间，不影响角色与对话内容',
                                        style: DuskTypography.caption(
                                          colors.textSecondary,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                                const SizedBox(width: DuskSpacing.space2),
                                DuskPillButton(
                                  key: const Key('storage_vacuum_button'),
                                  label: '立即优化',
                                  variant: DuskPillButtonVariant.subtle,
                                  onPressed: _busy ? null : _vacuumIndex,
                                ),
                              ],
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(height: DuskSpacing.space4),
                      _sectionLabel(colors, '占用最大的对话 (Top 20)'),
                      SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: EdgeInsets.zero,
                        child:
                            report.largestChats.isEmpty
                                ? Padding(
                                  padding: const EdgeInsets.all(
                                    DuskSpacing.space4,
                                  ),
                                  child: Text(
                                    '暂无对话记录',
                                    style: DuskTypography.bodyCompact(
                                      colors.textSecondary,
                                    ),
                                  ),
                                )
                                : Column(
                                  children: <Widget>[
                                    for (
                                      var i = 0;
                                      i < report.largestChats.length;
                                      i++
                                    ) ...<Widget>[
                                      if (i > 0)
                                        Divider(
                                          height: 1,
                                          color: colors.borderSubtle,
                                        ),
                                      ListTile(
                                        title: Text(
                                          report.largestChats[i].title.isEmpty
                                              ? '未命名对话'
                                              : report.largestChats[i].title,
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: DuskTypography.subtitle(
                                            colors.textPrimary,
                                          ),
                                        ),
                                        trailing: Text(
                                          _formatBytes(
                                            report.largestChats[i].sizeBytes
                                                .toInt(),
                                          ),
                                          style: DuskTypography.mono(
                                            colors.textSecondary,
                                          ),
                                        ),
                                        onTap:
                                            () => context.push(
                                              AppRoutes.chatDetail(
                                                report.largestChats[i].chatId,
                                              ),
                                            ),
                                      ),
                                    ],
                                  ],
                                ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          );
        },
        loading: () => const Center(child: CircularProgressIndicator()),
        error:
            (err, _) => Center(
              child: Padding(
                padding: const EdgeInsets.all(DuskSpacing.space5),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    Text(
                      formatUserFriendlyError(
                        err,
                        fallback: '暂时无法读取存储空间信息，请重试。',
                      ),
                      style: DuskTypography.bodyCompact(colors.semanticDanger),
                      textAlign: TextAlign.center,
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    DuskPillButton(
                      label: '重试',
                      onPressed: () => ref.invalidate(storageReportProvider),
                    ),
                  ],
                ),
              ),
            ),
      ),
    );
  }

  Widget _sectionLabel(DuskThemeColors colors, String text) {
    return Padding(
      padding: const EdgeInsets.only(
        left: DuskSpacing.space2,
        bottom: DuskSpacing.space2,
      ),
      child: Text(
        text,
        style: DuskTypography.caption(
          colors.textSecondary,
        ).copyWith(fontWeight: FontWeight.w600),
      ),
    );
  }
}

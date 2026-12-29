import 'dart:async';
import 'dart:io';

import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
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
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

String _formatBytes(int bytes) {
  if (bytes >= 1024 * 1024) {
    return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
  }
  if (bytes >= 1024) {
    return '${(bytes / 1024).toStringAsFixed(1)} KB';
  }
  return '$bytes B';
}

/// Dual-channel, dual-route auto-update screen (`/settings/update`).
class UpdateScreen extends ConsumerStatefulWidget {
  const UpdateScreen({super.key});

  @override
  ConsumerState<UpdateScreen> createState() => _UpdateScreenState();
}

class _UpdateScreenState extends ConsumerState<UpdateScreen> {
  StreamSubscription<UpdateDownloadProgressDto>? _downloadSub;
  bool _downloading = false;
  int _received = 0;
  int _total = 0;
  String? _downloadedPath;
  String? _downloadError;

  @override
  void dispose() {
    final sub = _downloadSub;
    _downloadSub = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
    super.dispose();
  }

  Future<void> _cancelActiveDownload() async {
    final sub = _downloadSub;
    _downloadSub = null;
    if (sub != null) {
      await sub.cancel();
    }
    if (mounted && _downloading) {
      setState(() {
        _downloading = false;
      });
    }
  }

  Future<void> _selectChannel(UpdateChannelDto channel) async {
    final current = ref.read(updateSettingsProvider).channel;
    if (current == channel) return;
    if (channel == UpdateChannelDto.dev) {
      final confirmed = await showDialog<bool>(
        context: context,
        builder:
            (ctx) => AlertDialog(
              title: const Text('切换到预览版通道？'),
              content: const Text('预览版包含抢先体验的新功能，可能不够稳定。确认切换吗？'),
              actions: <Widget>[
                TextButton(
                  onPressed: () => Navigator.of(ctx).pop(false),
                  child: const Text('取消'),
                ),
                DuskPillButton(
                  key: const Key('update_dev_confirm_button'),
                  label: '切换',
                  onPressed: () => Navigator.of(ctx).pop(true),
                ),
              ],
            ),
      );
      if (confirmed != true || !mounted) return;
    }
    await _cancelActiveDownload();
    await ref.read(updateSettingsProvider.notifier).setChannel(channel);
    if (!mounted) return;
    setState(() {
      _downloadedPath = null;
      _downloadError = null;
    });
  }

  Future<void> _selectSource(UpdateSourceKindDto sourceKind) async {
    final current = ref.read(updateSettingsProvider).sourceKind;
    if (current == sourceKind) return;
    await _cancelActiveDownload();
    await ref.read(updateSettingsProvider.notifier).setSourceKind(sourceKind);
    if (!mounted) return;
    setState(() {
      _downloadedPath = null;
      _downloadError = null;
    });
  }

  Future<void> _switchRouteAndRetry() async {
    final current = ref.read(updateSettingsProvider).sourceKind;
    final next =
        current == UpdateSourceKindDto.edgeOne
            ? UpdateSourceKindDto.github
            : UpdateSourceKindDto.edgeOne;
    await _selectSource(next);
    if (!mounted) return;
    await _checkNow();
  }

  Future<void> _checkNow() async {
    setState(() {
      _downloadedPath = null;
      _downloadError = null;
    });
    try {
      await ref.read(updateCheckProvider.notifier).checkNow(force: true);
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'check_update',
        error: err,
        contextSummary: '检查更新失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '检查更新失败，请检查网络或切换线路后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _downloadAndInstall(UpdateAssetDto asset) async {
    if (_downloading) return;
    final settings = ref.read(updateSettingsProvider);
    final allowedMirror =
        settings.sourceKind == UpdateSourceKindDto.edgeOne
            ? settings.effectiveMirrorBaseUrl
            : null;
    setState(() {
      _downloading = true;
      _received = 0;
      _total = asset.size.toInt();
      _downloadedPath = null;
      _downloadError = null;
    });

    final completer = Completer<void>();
    final stream = ref
        .read(updateRepositoryProvider)
        .streamDownload(asset, allowedMirrorBase: allowedMirror);

    _downloadSub = stream.listen(
      (evt) {
        if (!mounted) return;
        if (evt.error != null) {
          logSilentWidgetError(
            ref,
            category: 'system',
            action: 'download_update',
            error: evt.error!,
            contextSummary: '下载更新失败',
          );
          setState(() {
            _downloadError = formatUserFriendlyError(
              evt.error!,
              fallback: '下载更新失败，可切换下载线路后重试。',
            );
            _downloading = false;
          });
          unawaited(_downloadSub?.cancel());
          _downloadSub = null;
          if (!completer.isCompleted) completer.complete();
          return;
        }
        setState(() {
          _received = evt.receivedBytes.toInt();
          _total = evt.totalBytes.toInt();
        });
        if (evt.done && evt.filePath != null) {
          final path = evt.filePath!;
          setState(() {
            _downloadedPath = path;
            _downloading = false;
          });
          _downloadSub = null;
          if (!completer.isCompleted) completer.complete();
          unawaited(_triggerAndroidInstall(path));
        }
      },
      onError: (Object err) {
        logSilentWidgetError(
          ref,
          category: 'system',
          action: 'download_update',
          error: err,
          contextSummary: '下载更新失败',
        );
        if (mounted) {
          setState(() {
            _downloadError = formatUserFriendlyError(
              err,
              fallback: '下载更新失败，请检查网络或切换线路后重试。',
            );
            _downloading = false;
          });
        }
        _downloadSub = null;
        if (!completer.isCompleted) completer.complete();
      },
      onDone: () {
        _downloadSub = null;
        if (mounted && _downloading) {
          setState(() {
            _downloading = false;
          });
        }
        if (!completer.isCompleted) completer.complete();
      },
      cancelOnError: true,
    );

    await completer.future;
  }

  Future<void> _triggerAndroidInstall(String path) async {
    final bridge = ref.read(platformBridgeProvider);
    final allowed = await bridge.canInstallPackages();
    if (!allowed) {
      if (!mounted) return;
      final open = await showDialog<bool>(
        context: context,
        builder:
            (ctx) => AlertDialog(
              title: const Text('需要安装应用权限'),
              content: const Text('更新包已下载并校验通过，请先允许暮光酒馆安装应用更新。'),
              actions: <Widget>[
                TextButton(
                  onPressed: () => Navigator.of(ctx).pop(false),
                  child: const Text('稍后'),
                ),
                DuskPillButton(
                  label: '前往设置',
                  onPressed: () => Navigator.of(ctx).pop(true),
                ),
              ],
            ),
      );
      if (open == true) {
        await bridge.openInstallPermissionSettings();
      }
      return;
    }
    final ok = await bridge.installApk(path);
    if (!ok && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('拉起系统安装器失败')));
    }
  }

  Future<void> _openReleasePage(String url) async {
    final ok = await ref.read(platformBridgeProvider).openExternalUrl(url);
    if (!ok && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('无法打开链接：$url')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final settings = ref.watch(updateSettingsProvider);
    final checkAsync = ref.watch(updateCheckProvider);
    final isAndroid = !kIsWeb && Platform.isAndroid;
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;
    final alternateRouteLabel =
        settings.sourceKind == UpdateSourceKindDto.edgeOne
            ? '切换至全球（GitHub）重试'
            : '切换至中国大陆（加速）重试';

    return Scaffold(
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回',
          onPressed: () {
            if (context.canPop()) {
              context.pop();
            } else {
              context.go(AppRoutes.settings);
            }
          },
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('应用更新'),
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
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space4),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '当前版本',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space1),
                        Text(
                          formatDisplayAppVersion(),
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space4),
                        Text(
                          '更新通道',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('update_channel_stable'),
                              label: '稳定版',
                              selected:
                                  settings.channel == UpdateChannelDto.stable,
                              onTap:
                                  () => _selectChannel(UpdateChannelDto.stable),
                            ),
                            DuskOptionPill(
                              key: const Key('update_channel_dev'),
                              label: '预览版',
                              selected:
                                  settings.channel == UpdateChannelDto.dev,
                              onTap: () => _selectChannel(UpdateChannelDto.dev),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space4),
                        Text(
                          '下载线路',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('update_source_edgeone'),
                              label: '中国大陆（加速）',
                              selected:
                                  settings.sourceKind ==
                                  UpdateSourceKindDto.edgeOne,
                              onTap:
                                  () => _selectSource(
                                    UpdateSourceKindDto.edgeOne,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('update_source_github'),
                              label: '全球（GitHub）',
                              selected:
                                  settings.sourceKind ==
                                  UpdateSourceKindDto.github,
                              onTap:
                                  () =>
                                      _selectSource(UpdateSourceKindDto.github),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Text(
                          settings.sourceKind == UpdateSourceKindDto.edgeOne
                              ? '优先从国内边缘节点直连获取更新并自动校验安装包完整性。'
                              : '直接从 GitHub 官方发布源获取更新并自动校验安装包完整性。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        SwitchListTile.adaptive(
                          contentPadding: EdgeInsets.zero,
                          title: Text(
                            '启动时自动检查更新',
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                          ),
                          subtitle: Text(
                            '每 12 小时最多联网检查一次',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          value: settings.autoCheck,
                          onChanged:
                              (v) => ref
                                  .read(updateSettingsProvider.notifier)
                                  .setAutoCheck(v),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        DuskPillButton(
                          key: const Key('update_check_button'),
                          label: checkAsync.isLoading ? '正在检查…' : '立即检查更新',
                          icon: Icons.system_update_rounded,
                          isLoading: checkAsync.isLoading,
                          expanded: true,
                          onPressed: checkAsync.isLoading ? null : _checkNow,
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  checkAsync.when(
                    data: (result) {
                      if (result == null) {
                        return const SizedBox.shrink();
                      }
                      final latest = result.latest;
                      if (!result.hasUpdate || latest == null) {
                        return SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space4),
                          child: Row(
                            children: <Widget>[
                              Icon(
                                Icons.check_circle_outline_rounded,
                                color: colors.semanticSuccess,
                              ),
                              const SizedBox(width: DuskSpacing.space3),
                              Expanded(
                                child: Text(
                                  '当前已是最新版本',
                                  style: DuskTypography.bodyCompact(
                                    colors.textPrimary,
                                  ),
                                ),
                              ),
                            ],
                          ),
                        );
                      }

                      final asset = result.selectedAsset;
                      final ratio =
                          _total > 0
                              ? (_received / _total).clamp(0.0, 1.0)
                              : null;

                      return SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: const EdgeInsets.all(DuskSpacing.space4),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: <Widget>[
                            Text(
                              '发现新版本 ${latest.version}+${latest.build}',
                              key: const Key('update_available_title'),
                              style: DuskTypography.title(colors.brandPrimary),
                            ),
                            const SizedBox(height: DuskSpacing.space1),
                            Text(
                              '标签：${latest.tag} · 发布于 ${latest.publishedAt}',
                              style: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                            ),
                            if (latest.notes.trim().isNotEmpty) ...<Widget>[
                              const SizedBox(height: DuskSpacing.space3),
                              MarkdownBody(data: latest.notes),
                            ],
                            if (_downloading) ...<Widget>[
                              const SizedBox(height: DuskSpacing.space3),
                              LinearProgressIndicator(value: ratio),
                              const SizedBox(height: DuskSpacing.space1),
                              Text(
                                '下载中：${_formatBytes(_received)} / ${_formatBytes(_total)}',
                                style: DuskTypography.caption(
                                  colors.textSecondary,
                                ),
                              ),
                            ],
                            if (_downloadError != null) ...<Widget>[
                              const SizedBox(height: DuskSpacing.space2),
                              Text(
                                _downloadError!,
                                style: DuskTypography.caption(
                                  colors.semanticDanger,
                                ),
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                              TextButton.icon(
                                onPressed: _switchRouteAndRetry,
                                icon: const Icon(Icons.swap_horiz_rounded),
                                label: Text(alternateRouteLabel),
                              ),
                            ],
                            const SizedBox(height: DuskSpacing.space4),
                            if (isAndroid && asset != null) ...<Widget>[
                              DuskPillButton(
                                key: const Key('update_download_button'),
                                label:
                                    _downloadedPath != null
                                        ? '立即安装更新'
                                        : '下载并安装 (${_formatBytes(asset.size.toInt())})',
                                icon: Icons.download_rounded,
                                isLoading: _downloading,
                                expanded: true,
                                onPressed:
                                    _downloading
                                        ? null
                                        : () {
                                          if (_downloadedPath != null) {
                                            _triggerAndroidInstall(
                                              _downloadedPath!,
                                            );
                                          } else {
                                            _downloadAndInstall(asset);
                                          }
                                        },
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                            ],
                            DuskPillButton(
                              key: const Key('update_open_release_button'),
                              label: '前往下载页',
                              icon: Icons.open_in_new_rounded,
                              variant:
                                  isAndroid && asset != null
                                      ? DuskPillButtonVariant.secondary
                                      : DuskPillButtonVariant.primary,
                              expanded: true,
                              onPressed: () => _openReleasePage(latest.htmlUrl),
                            ),
                            const SizedBox(height: DuskSpacing.space2),
                            TextButton(
                              onPressed:
                                  () => ref
                                      .read(updateSettingsProvider.notifier)
                                      .ignoreTag(latest.tag),
                              child: const Text('忽略此版本'),
                            ),
                          ],
                        ),
                      );
                    },
                    loading: () => const SizedBox.shrink(),
                    error:
                        (err, _) => SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space4),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: <Widget>[
                              Text(
                                formatUserFriendlyError(
                                  err,
                                  fallback: '检查更新失败，请检查网络连接或切换线路后重试。',
                                ),
                                style: DuskTypography.bodyCompact(
                                  colors.semanticDanger,
                                ),
                              ),
                              const SizedBox(height: DuskSpacing.space3),
                              DuskPillButton(
                                key: const Key('update_switch_route_retry'),
                                label: alternateRouteLabel,
                                icon: Icons.swap_horiz_rounded,
                                variant: DuskPillButtonVariant.secondary,
                                expanded: true,
                                onPressed: _switchRouteAndRetry,
                              ),
                            ],
                          ),
                        ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

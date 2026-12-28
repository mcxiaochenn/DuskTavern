import 'dart:async';

import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/developer_mode_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/lifecycle.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Signature for subscribing to Rust core heartbeat events.
typedef HeartbeatStreamFactory =
    Stream<CoreHeartbeat> Function({required int intervalMs, int maxTicks});

/// Signature for cancelling an active Rust core job by ID.
typedef CancelJobCallback = Future<bool> Function(String jobId);

/// Overridable stream factory used by the hidden developer diagnostics screen.
final heartbeatStreamFactoryProvider = Provider<HeartbeatStreamFactory>((ref) {
  return ({required int intervalMs, int maxTicks = 0}) {
    return watchHeartbeat(intervalMs: intervalMs, maxTicks: maxTicks);
  };
});

/// Overridable job cancellation handler used by the hidden developer diagnostics screen.
final cancelJobCallbackProvider = Provider<CancelJobCallback>((ref) {
  return (String jobId) => cancelJob(jobId: jobId);
});

enum _HeartbeatRunState { idle, running, stopped, error }

/// Hidden Developer Options screen (`/settings/developer`) housing runtime
/// status inspection, local index maintenance, and heartbeat stream diagnostics.
class DeveloperOptionsScreen extends ConsumerStatefulWidget {
  const DeveloperOptionsScreen({super.key});

  @override
  ConsumerState<DeveloperOptionsScreen> createState() =>
      _DeveloperOptionsScreenState();
}

class _DeveloperOptionsScreenState
    extends ConsumerState<DeveloperOptionsScreen> {
  StreamSubscription<CoreHeartbeat>? _heartbeatSub;
  CancelJobCallback? _activeCancelCallback;
  _HeartbeatRunState _heartbeatState = _HeartbeatRunState.idle;
  CoreHeartbeat? _latestHeartbeat;
  String? _heartbeatError;
  bool _isRefreshingCore = false;
  String? _coreRefreshError;
  bool _isRebuildingIndex = false;
  RebuildStatsDto? _lastRebuildStats;
  String? _rebuildIndexError;

  @override
  void dispose() {
    final sub = _heartbeatSub;
    final jobId = _latestHeartbeat?.jobId;
    final cancelFn = _activeCancelCallback;
    _heartbeatSub = null;
    _activeCancelCallback = null;
    if (sub != null) {
      unawaited(sub.cancel());
      if (jobId != null && cancelFn != null) {
        unawaited(_safeCancelRemoteJob(cancelFn, jobId));
      }
    }
    super.dispose();
  }

  Future<void> _safeCancelRemoteJob(
    CancelJobCallback cancelFn,
    String jobId,
  ) async {
    try {
      await cancelFn(jobId);
    } catch (_) {
      // Best-effort cleanup when leaving developer diagnostics.
    }
  }

  Future<void> _refreshCoreStatus() async {
    if (_isRefreshingCore) {
      return;
    }
    setState(() {
      _isRefreshingCore = true;
      _coreRefreshError = null;
    });
    try {
      await ref.read(coreStatusProvider.notifier).refreshStatus();
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() {
        _coreRefreshError = _formatError(error);
      });
    } finally {
      if (mounted) {
        setState(() {
          _isRefreshingCore = false;
        });
      }
    }
  }

  Future<void> _rebuildLocalIndex() async {
    if (_isRebuildingIndex) {
      return;
    }
    setState(() {
      _isRebuildingIndex = true;
      _rebuildIndexError = null;
    });
    try {
      final stats = await triggerRebuildLocalIndex(ref);
      if (!mounted) {
        return;
      }
      setState(() {
        _lastRebuildStats = stats;
      });
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() {
        _rebuildIndexError = _formatError(error);
      });
    } finally {
      if (mounted) {
        setState(() {
          _isRebuildingIndex = false;
        });
      }
    }
  }

  Future<void> _toggleHeartbeat() async {
    if (_heartbeatState == _HeartbeatRunState.running) {
      await _stopHeartbeat();
      return;
    }
    _startHeartbeat();
  }

  void _startHeartbeat() {
    final streamFactory = ref.read(heartbeatStreamFactoryProvider);
    final cancelFn = ref.read(cancelJobCallbackProvider);
    unawaited(_heartbeatSub?.cancel());
    _activeCancelCallback = cancelFn;

    setState(() {
      _heartbeatState = _HeartbeatRunState.running;
      _heartbeatError = null;
      _latestHeartbeat = null;
    });

    final stream = streamFactory(intervalMs: 1000, maxTicks: 0);
    _heartbeatSub = stream.listen(
      (event) {
        if (!mounted || _heartbeatState != _HeartbeatRunState.running) {
          return;
        }
        setState(() {
          _latestHeartbeat = event;
          _heartbeatState = _HeartbeatRunState.running;
        });
      },
      onError: (Object error) {
        if (!mounted || _heartbeatState != _HeartbeatRunState.running) {
          return;
        }
        _heartbeatSub = null;
        _activeCancelCallback = null;
        setState(() {
          _heartbeatState = _HeartbeatRunState.error;
          _heartbeatError = _formatError(error);
        });
      },
      onDone: () {
        if (!mounted || _heartbeatState != _HeartbeatRunState.running) {
          return;
        }
        _heartbeatSub = null;
        _activeCancelCallback = null;
        setState(() {
          _heartbeatState = _HeartbeatRunState.stopped;
        });
      },
    );
  }

  Future<void> _stopHeartbeat() async {
    final sub = _heartbeatSub;
    final jobId = _latestHeartbeat?.jobId;
    final cancelFn = _activeCancelCallback;
    _heartbeatSub = null;
    _activeCancelCallback = null;
    if (mounted) {
      setState(() {
        _heartbeatState = _HeartbeatRunState.stopped;
      });
    }
    if (jobId != null && cancelFn != null) {
      unawaited(_safeCancelRemoteJob(cancelFn, jobId));
    }
    await sub?.cancel();
  }

  Future<void> _disableDeveloperMode() async {
    await ref.read(developerModeProvider.notifier).setEnabled(false);
    if (!mounted) {
      return;
    }
    ScaffoldMessenger.of(
      context,
    ).showSnackBar(const SnackBar(content: Text('已关闭并隐藏开发者选项')));
    context.go(AppRoutes.settings);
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
    final coreStatus = ref.watch(coreStatusProvider);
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
                        key: const Key('developer_back_button'),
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
                          '开发者选项',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space4,
                      vertical: DuskSpacing.space2,
                    ),
                    child: SwitchListTile(
                      key: const Key('developer_mode_toggle'),
                      contentPadding: EdgeInsets.zero,
                      value: ref.watch(developerModeProvider),
                      onChanged: (value) {
                        if (!value) {
                          unawaited(_disableDeveloperMode());
                        } else {
                          unawaited(
                            ref
                                .read(developerModeProvider.notifier)
                                .setEnabled(true),
                          );
                        }
                      },
                      title: Text(
                        '启用开发者选项',
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                      subtitle: Text(
                        '关闭后将从设置页面隐藏此入口，可在关于页连点版本号重新开启。',
                        style: DuskTypography.caption(colors.textSecondary),
                      ),
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildCoreStatusCard(colors: colors, coreStatus: coreStatus),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildHeartbeatCard(colors: colors),
                  const SizedBox(height: DuskSpacing.space4),
                  const _GlassLabCard(),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildCoreStatusCard({
    required DuskThemeColors colors,
    required AsyncValue<CoreStatus> coreStatus,
  }) {
    final (badgeLabel, badgeFg, badgeTint) = switch (coreStatus) {
      AsyncData(:final value) when value.initialized => (
        '已初始化',
        colors.semanticSuccess,
        colors.semanticSuccessTint,
      ),
      AsyncData() => (
        '未初始化',
        colors.semanticWarning,
        colors.semanticWarningTint,
      ),
      AsyncError() => ('异常', colors.semanticDanger, colors.semanticDangerTint),
      _ => ('初始化中', colors.semanticInfo, colors.semanticInfoTint),
    };

    final details = switch (coreStatus) {
      AsyncData(:final value) => <Widget>[
        _DiagnosticRow(label: '核心版本', value: 'v${value.coreVersion}'),
        _DiagnosticRow(
          label: '设备 ID',
          value: value.deviceId.isEmpty ? '未分配' : value.deviceId,
        ),
        _DiagnosticRow(label: '活跃任务', value: '${value.activeJobs}'),
      ],
      AsyncError(:final error) => <Widget>[
        Text(
          _formatError(error),
          style: DuskTypography.mono(colors.semanticDanger),
        ),
      ],
      _ => <Widget>[
        Text(
          '正在连接核心引擎...',
          style: DuskTypography.bodyCompact(colors.textMuted),
        ),
      ],
    };

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  '核心运行时状态',
                  style: DuskTypography.title(colors.textPrimary),
                ),
              ),
              _StatusBadge(
                label: badgeLabel,
                foreground: badgeFg,
                tint: badgeTint,
                surface: colors.surfaceElevated1,
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space4),
          ...details,
          if (_coreRefreshError != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '刷新失败：$_coreRefreshError',
              style: DuskTypography.mono(colors.semanticDanger),
            ),
          ],
          if (_lastRebuildStats != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            Text(
              '索引已重建：角色 ${_lastRebuildStats!.characters} · 世界书 ${_lastRebuildStats!.worldInfos} · 人设 ${_lastRebuildStats!.personas} · 对话 ${_lastRebuildStats!.chats} · 消息 ${_lastRebuildStats!.messagesIndexed}',
              key: const Key('rebuild_index_stats_text'),
              style: DuskTypography.mono(colors.semanticSuccess),
            ),
          ],
          if (_rebuildIndexError != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '重建索引失败：$_rebuildIndexError',
              style: DuskTypography.mono(colors.semanticDanger),
            ),
          ],
          const SizedBox(height: DuskSpacing.space4),
          Wrap(
            spacing: DuskSpacing.space3,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: const Key('refresh_core_status'),
                label: '刷新状态',
                icon: Icons.refresh,
                variant: DuskPillButtonVariant.secondary,
                isLoading: _isRefreshingCore,
                onPressed: _refreshCoreStatus,
              ),
              DuskPillButton(
                key: const Key('rebuild_local_index_button'),
                label: '重建本地索引',
                icon: Icons.storage_rounded,
                variant: DuskPillButtonVariant.subtle,
                isLoading: _isRebuildingIndex,
                onPressed: _rebuildLocalIndex,
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildHeartbeatCard({required DuskThemeColors colors}) {
    final (badgeLabel, badgeFg, badgeTint) = switch (_heartbeatState) {
      _HeartbeatRunState.idle => (
        '空闲',
        colors.textSecondary,
        colors.borderSubtle,
      ),
      _HeartbeatRunState.running => (
        '运行中',
        colors.semanticInfo,
        colors.semanticInfoTint,
      ),
      _HeartbeatRunState.stopped => (
        '已停止',
        colors.semanticWarning,
        colors.semanticWarningTint,
      ),
      _HeartbeatRunState.error => (
        '错误',
        colors.semanticDanger,
        colors.semanticDangerTint,
      ),
    };
    final isRunning = _heartbeatState == _HeartbeatRunState.running;
    final beat = _latestHeartbeat;

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  '心跳流诊断',
                  style: DuskTypography.title(colors.textPrimary),
                ),
              ),
              _StatusBadge(
                label: badgeLabel,
                foreground: badgeFg,
                tint: badgeTint,
                surface: colors.surfaceElevated1,
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            '用于测试原生引擎与界面之间的实时流式通信及中止控制。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          const SizedBox(height: DuskSpacing.space4),
          _DiagnosticRow(label: 'Job ID', value: beat?.jobId ?? '—'),
          _DiagnosticRow(label: '序号 (seq)', value: beat?.seq.toString() ?? '—'),
          _DiagnosticRow(
            label: '时间戳 (ms)',
            value: beat?.timestampMs.toString() ?? '—',
          ),
          if (_heartbeatError != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              _heartbeatError!,
              style: DuskTypography.mono(colors.semanticDanger),
            ),
          ],
          const SizedBox(height: DuskSpacing.space4),
          DuskPillButton(
            key: const Key('heartbeat_toggle'),
            label: isRunning ? '停止心跳' : '启动心跳',
            icon: isRunning ? Icons.stop_rounded : Icons.play_arrow_rounded,
            variant:
                isRunning
                    ? DuskPillButtonVariant.danger
                    : DuskPillButtonVariant.primary,
            onPressed: _toggleHeartbeat,
          ),
        ],
      ),
    );
  }
}

class _GlassLabCard extends ConsumerStatefulWidget {
  const _GlassLabCard();

  @override
  ConsumerState<_GlassLabCard> createState() => _GlassLabCardState();
}

class _GlassLabCardState extends ConsumerState<_GlassLabCard> {
  GlassStyle _style = GlassStyle.liquid;
  double _refraction = 0.75;
  double _blurStrength = 0.35;
  double _opacity = 0.65;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final backendAsync = ref.watch(liquidGlassBackendProvider);
    final backend = switch (backendAsync) {
      AsyncData(:final value) => value,
      _ => null,
    };
    final shaderStatus =
        backend == null
            ? '检测中…'
            : backend.loadError != null
            ? '加载失败: ${backend.loadError}'
            : backend.shaderReady
            ? 'Impeller 着色器已就绪'
            : backend.shaderFilterSupported
            ? '支持 shader 但未加载'
            : '非 Impeller（FakeLiquid）';

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('玻璃实验室（调试）', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            '在高对比网格与文字上强制以「完整玻璃」预览实时折射、模糊与通透度。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            '后端状态：$shaderStatus',
            style: DuskTypography.mono(colors.brandPrimary),
          ),
          const SizedBox(height: DuskSpacing.space3),
          Wrap(
            spacing: DuskSpacing.space2,
            children: <Widget>[
              DuskOptionPill(
                label: '液态玻璃',
                selected: _style == GlassStyle.liquid,
                onTap: () => setState(() => _style = GlassStyle.liquid),
              ),
              DuskOptionPill(
                label: '毛玻璃',
                selected: _style == GlassStyle.frosted,
                onTap: () => setState(() => _style = GlassStyle.frosted),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space3),
          ClipRRect(
            borderRadius: BorderRadius.circular(DuskRadius.md),
            child: SizedBox(
              height: 132,
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  CustomPaint(
                    painter: _LabGridPainter(
                      primary: colors.brandPrimary,
                      accent: colors.semanticWarning,
                      base: colors.surfaceElevated2,
                    ),
                  ),
                  Center(
                    child: IgnorePointer(
                      child: Text(
                        'REFRACTION • 120Hz',
                        style: DuskTypography.title(
                          colors.textPrimary.withValues(alpha: 0.72),
                        ).copyWith(letterSpacing: 2.0),
                      ),
                    ),
                  ),
                  Center(
                    child: SizedBox(
                      width: 236,
                      height: 70,
                      child: DuskGlassSurface(
                        tier: GlassTier.heavy,
                        quality: GlassQuality.full,
                        styleOverride: _style,
                        refractionOverride: _refraction,
                        blurStrengthOverride: _blurStrength,
                        opacityOverride: _opacity,
                        isPill: true,
                        child: Center(
                          child: Text(
                            _style == GlassStyle.liquid
                                ? 'Liquid Glass'
                                : 'Frosted Glass',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: DuskSpacing.space3),
          Text(
            '折射强度：${(_refraction * 100).round()}%',
            style: DuskTypography.caption(colors.textSecondary),
          ),
          Slider(
            value: _refraction,
            onChanged: (v) => setState(() => _refraction = v),
          ),
          Text(
            '模糊强度：${(_blurStrength * 100).round()}%',
            style: DuskTypography.caption(colors.textSecondary),
          ),
          Slider(
            value: _blurStrength,
            onChanged: (v) => setState(() => _blurStrength = v),
          ),
          Text(
            '通透度：${(_opacity * 100).round()}%',
            style: DuskTypography.caption(colors.textSecondary),
          ),
          Slider(
            value: _opacity,
            onChanged: (v) => setState(() => _opacity = v),
          ),
        ],
      ),
    );
  }
}

class _LabGridPainter extends CustomPainter {
  const _LabGridPainter({
    required this.primary,
    required this.accent,
    required this.base,
  });

  final Color primary;
  final Color accent;
  final Color base;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = base);
    final linePaint =
        Paint()
          ..color = primary.withValues(alpha: 0.45)
          ..strokeWidth = 2;
    for (double x = 0; x < size.width; x += 20) {
      canvas.drawLine(Offset(x, 0), Offset(x, size.height), linePaint);
    }
    for (double y = 0; y < size.height; y += 20) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), linePaint);
    }
    canvas.drawCircle(
      Offset(size.width * 0.25, size.height * 0.5),
      28,
      Paint()..color = accent.withValues(alpha: 0.8),
    );
    canvas.drawCircle(
      Offset(size.width * 0.78, size.height * 0.5),
      32,
      Paint()..color = primary.withValues(alpha: 0.8),
    );
  }

  @override
  bool shouldRepaint(_LabGridPainter oldDelegate) =>
      oldDelegate.primary != primary ||
      oldDelegate.accent != accent ||
      oldDelegate.base != base;
}

class _StatusBadge extends StatelessWidget {
  const _StatusBadge({
    required this.label,
    required this.foreground,
    required this.tint,
    required this.surface,
  });

  final String label;
  final Color foreground;
  final Color tint;
  final Color surface;

  @override
  Widget build(BuildContext context) {
    final bg = Color.alphaBlend(tint, surface);
    return DecoratedBox(
      decoration: ShapeDecoration(color: bg, shape: DuskRadius.pillShape()),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space1,
        ),
        child: Text(label, style: DuskTypography.caption(foreground)),
      ),
    );
  }
}

class _DiagnosticRow extends StatelessWidget {
  const _DiagnosticRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: Row(
        children: <Widget>[
          Text(label, style: DuskTypography.bodyCompact(colors.textSecondary)),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Text(
              value,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              textAlign: TextAlign.end,
              style: DuskTypography.mono(colors.textPrimary),
            ),
          ),
        ],
      ),
    );
  }
}

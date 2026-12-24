import 'dart:async';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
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

/// Overridable stream factory used by the diagnostics section.
final heartbeatStreamFactoryProvider = Provider<HeartbeatStreamFactory>((ref) {
  return ({required int intervalMs, int maxTicks = 0}) {
    return watchHeartbeat(intervalMs: intervalMs, maxTicks: maxTicks);
  };
});

/// Overridable job cancellation handler used by the diagnostics section.
final cancelJobCallbackProvider = Provider<CancelJobCallback>((ref) {
  return (String jobId) => cancelJob(jobId: jobId);
});

enum _HeartbeatRunState { idle, running, stopped, error }

/// Interactive appearance settings and Rust core diagnostics screen.
class SettingsScreen extends ConsumerStatefulWidget {
  const SettingsScreen({super.key});

  @override
  ConsumerState<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends ConsumerState<SettingsScreen> {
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
      // Best-effort cleanup when stopping diagnostics or leaving the screen.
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

  String _formatError(Object error) {
    if (error is DuskError) {
      return '${error.code.name}: ${error.detail}';
    }
    return error.toString();
  }

  @override
  Widget build(BuildContext context) {
    final appearance = ref.watch(appearanceProvider);
    final coreStatus = ref.watch(coreStatusProvider);
    final colors = DuskThemeColors.of(context);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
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
                  Text(
                    '设置与核心诊断',
                    style: DuskTypography.display(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '配置暮光玻璃外观档位，并实时核验 Rust 核心状态与心跳流。',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  _buildConfigurationHubCard(colors: colors),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildAppearanceCard(
                    colors: colors,
                    appearance: appearance,
                    disableAnimations: disableAnimations,
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildCoreStatusCard(colors: colors, coreStatus: coreStatus),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildHeartbeatCard(colors: colors),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildConfigurationHubCard({required DuskThemeColors colors}) {
    final personasCount = switch (ref.watch(personaListProvider)) {
      AsyncData(:final value) => '${value.length} 个人设',
      _ => '管理 {{user}} 与背景设定',
    };
    final providersCount = switch (ref.watch(providerProfilesProvider)) {
      AsyncData(:final value) => '${value.length} 个已配置端点',
      _ => 'OpenAI 兼容 / Gemini / Claude',
    };
    final presetsSubtitle = switch (ref.watch(presetListProvider)) {
      AsyncData(:final value) =>
        value.defaultPreset != null
            ? '${value.presets.length} 个预设 · 默认：${value.defaultPreset!.name}'
            : '${value.presets.length} 个预设（使用内置默认）',
      _ => '温度 / 上下文 / 主系统提示词',
    };

    final personasTile = _SettingsNavTile(
      key: const Key('settings_nav_personas'),
      icon: Icons.person_outline_rounded,
      title: '用户人设管理',
      subtitle: personasCount,
      onTap: () => context.go(AppRoutes.settingsPersonas),
    );
    final providersTile = _SettingsNavTile(
      key: const Key('settings_nav_providers'),
      icon: Icons.key_outlined,
      title: 'LLM 端点与 API 密钥',
      subtitle: providersCount,
      onTap: () => context.go(AppRoutes.settingsProviders),
    );
    final presetsTile = _SettingsNavTile(
      key: const Key('settings_nav_presets'),
      icon: Icons.tune_rounded,
      title: '采样与提示词预设',
      subtitle: presetsSubtitle,
      onTap: () => context.go(AppRoutes.settingsPresets),
    );

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('角色扮演与模型配置', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space3),
          LayoutBuilder(
            builder: (context, constraints) {
              if (constraints.maxWidth >= 520) {
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Row(
                      children: <Widget>[
                        Expanded(child: personasTile),
                        const SizedBox(width: DuskSpacing.space3),
                        Expanded(child: providersTile),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    presetsTile,
                  ],
                );
              }
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  personasTile,
                  const SizedBox(height: DuskSpacing.space2),
                  providersTile,
                  const SizedBox(height: DuskSpacing.space2),
                  presetsTile,
                ],
              );
            },
          ),
        ],
      ),
    );
  }

  Widget _buildAppearanceCard({
    required DuskThemeColors colors,
    required AppearanceState appearance,
    required bool disableAnimations,
  }) {
    final notifier = ref.read(appearanceProvider.notifier);
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : appearance.glassQuality;
    final qualityDesc = switch (effectiveQuality) {
      GlassQuality.full => '完整模糊（8px–20px）+ 1.15x 饱和度提升 + 顶部内高光',
      GlassQuality.balanced => '均衡模糊（6px–12px），关闭饱和度矩阵以降低 GPU 负载',
      GlassQuality.lowOverhead => '低开销模式：已彻底跳过 BackdropFilter 渲染节点',
    };

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('外观与材质', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space4),
          Text('主题模式', style: DuskTypography.subtitle(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              _OptionPill(
                key: const Key('theme_mode_dark'),
                label: '深色',
                selected: appearance.themeMode == ThemeMode.dark,
                onTap: () => notifier.setThemeMode(ThemeMode.dark),
              ),
              _OptionPill(
                key: const Key('theme_mode_light'),
                label: '浅色',
                selected: appearance.themeMode == ThemeMode.light,
                onTap: () => notifier.setThemeMode(ThemeMode.light),
              ),
              _OptionPill(
                key: const Key('theme_mode_system'),
                label: '跟随系统',
                selected: appearance.themeMode == ThemeMode.system,
                onTap: () => notifier.setThemeMode(ThemeMode.system),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space5),
          Text('毛玻璃画质', style: DuskTypography.subtitle(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space2),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              _OptionPill(
                key: const Key('glass_quality_full'),
                label: '完整玻璃',
                selected: appearance.glassQuality == GlassQuality.full,
                onTap: () => notifier.setGlassQuality(GlassQuality.full),
              ),
              _OptionPill(
                key: const Key('glass_quality_balanced'),
                label: '均衡模式',
                selected: appearance.glassQuality == GlassQuality.balanced,
                onTap: () => notifier.setGlassQuality(GlassQuality.balanced),
              ),
              _OptionPill(
                key: const Key('glass_quality_low_overhead'),
                label: '低开销',
                selected: appearance.glassQuality == GlassQuality.lowOverhead,
                onTap: () => notifier.setGlassQuality(GlassQuality.lowOverhead),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space3),
          Text(
            disableAnimations ? '$qualityDesc（系统已开启减弱动态效果，自动降级）' : qualityDesc,
            style: DuskTypography.bodyCompact(colors.textSecondary),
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
          '正在连接 Rust 核心...',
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
              '索引已从 vault/ 全量重建：角色 ${_lastRebuildStats!.characters} · 世界书 ${_lastRebuildStats!.worldInfos} · 人设 ${_lastRebuildStats!.personas} · 对话 ${_lastRebuildStats!.chats} · 消息 ${_lastRebuildStats!.messagesIndexed}',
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
            '通过 FRB StreamSink 按 1s 间隔验证 Rust 异步事件流与协作式取消。',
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

class _SettingsNavTile extends StatelessWidget {
  const _SettingsNavTile({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.onTap,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return SquircleCard(
      borderRadius: DuskRadius.md,
      color: colors.surfaceElevated2,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space3,
      ),
      onTap: onTap,
      child: Row(
        children: <Widget>[
          Icon(icon, color: colors.brandPrimary, size: 22),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(title, style: DuskTypography.subtitle(colors.textPrimary)),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          Icon(Icons.chevron_right_rounded, color: colors.textMuted),
        ],
      ),
    );
  }
}

class _OptionPill extends StatelessWidget {
  const _OptionPill({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final background = selected ? colors.brandPrimary : colors.surfaceElevated2;
    final foreground = selected ? colors.textOnPrimary : colors.textPrimary;
    final border = selected ? Colors.transparent : colors.borderSubtle;

    return Semantics(
      button: true,
      selected: selected,
      child: Material(
        color: background,
        shape: DuskRadius.pillShape(
          side: BorderSide(
            color: border,
            width: 1,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          customBorder: DuskRadius.pillShape(),
          onTap: onTap,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: DuskSpacing.minTouchTarget,
              minWidth: DuskSpacing.minTouchTarget,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space4,
                vertical: DuskSpacing.space2,
              ),
              child: Center(
                widthFactor: 1,
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(foreground),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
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
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          SizedBox(
            width: 96,
            child: Text(
              label,
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
          ),
          Expanded(
            child: SelectableText(
              value,
              style: DuskTypography.mono(colors.textPrimary),
            ),
          ),
        ],
      ),
    );
  }
}

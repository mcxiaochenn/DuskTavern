import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/developer_mode_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_count_badge.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_nav_tile.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

export 'package:dusk_tavern/features/settings/developer_options_screen.dart'
    show
        CancelJobCallback,
        HeartbeatStreamFactory,
        cancelJobCallbackProvider,
        heartbeatStreamFactoryProvider;

/// Clean user-facing Settings hub (`/settings`).
class SettingsScreen extends ConsumerWidget {
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final developerMode = ref.watch(developerModeProvider);
    final colors = DuskThemeColors.of(context);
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
                  Text('设置', style: DuskTypography.display(colors.textPrimary)),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '管理对话偏好、外观效果、数据备份与应用更新。',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  _buildConfigurationHubCard(
                    context: context,
                    ref: ref,
                    colors: colors,
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildAppearanceHubCard(
                    context: context,
                    ref: ref,
                    colors: colors,
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildDataCard(context: context, ref: ref, colors: colors),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildMoreCard(
                    context: context,
                    ref: ref,
                    colors: colors,
                    developerMode: developerMode,
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildConfigurationHubCard({
    required BuildContext context,
    required WidgetRef ref,
    required DuskThemeColors colors,
  }) {
    final personasCount = switch (ref.watch(personaListProvider)) {
      AsyncData(:final value) => '${value.length} 个人设',
      _ => '设置你的称呼与身份背景',
    };
    final providersCount = switch (ref.watch(providerProfilesProvider)) {
      AsyncData(:final value) => '${value.length} 个已配置端点',
      _ => '配置模型接口与密钥',
    };
    final presetsSubtitle = switch (ref.watch(presetListProvider)) {
      AsyncData(:final value) =>
        value.defaultPreset != null
            ? '${value.presets.length} 个预设 · 默认：${value.defaultPreset!.name}'
            : '${value.presets.length} 个预设（使用默认参数）',
      _ => '调节回复风格、思考开关与上下文',
    };

    final personasTile = DuskNavTile(
      key: const Key('settings_nav_personas'),
      icon: Icons.person_outline_rounded,
      title: '用户人设管理',
      subtitle: personasCount,
      onTap: () => context.go(AppRoutes.settingsPersonas),
    );
    final providersTile = DuskNavTile(
      key: const Key('settings_nav_providers'),
      icon: Icons.key_outlined,
      title: '模型与 API 配置',
      subtitle: providersCount,
      onTap: () => context.go(AppRoutes.settingsProviders),
    );
    final presetsTile = DuskNavTile(
      key: const Key('settings_nav_presets'),
      icon: Icons.tune_rounded,
      title: '采样、思考与提示词预设',
      subtitle: presetsSubtitle,
      onTap: () => context.go(AppRoutes.settingsPresets),
    );

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('对话与模型', style: DuskTypography.title(colors.textPrimary)),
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

  Widget _buildAppearanceHubCard({
    required BuildContext context,
    required WidgetRef ref,
    required DuskThemeColors colors,
  }) {
    final theme = ref.watch(themeSettingsProvider);
    final glass = ref.watch(glassSettingsProvider);
    final typo = ref.watch(typographySettingsProvider);
    final modeLabel = switch (theme.mode) {
      ThemeMode.dark => '深色',
      ThemeMode.light => '浅色',
      ThemeMode.system => '跟随系统',
    };
    final glassLabel = glass.style == GlassStyle.liquid ? '液态玻璃' : '毛玻璃';
    final fontLabel = typo.fontId == null ? '系统字体' : '自定义字体';

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('外观与交互', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space3),
          DuskNavTile(
            key: const Key('settings_nav_appearance'),
            icon: Icons.palette_outlined,
            title: '主题、玻璃、排版与手势',
            subtitle: '$modeLabel · $glassLabel · $fontLabel',
            onTap: () => context.go(AppRoutes.settingsAppearance),
          ),
        ],
      ),
    );
  }

  Widget _buildDataCard({
    required BuildContext context,
    required WidgetRef ref,
    required DuskThemeColors colors,
  }) {
    final syncConfig = ref.watch(syncControllerProvider).config;
    final unresolvedConflicts = ref.watch(unresolvedConflictCountProvider);
    final syncSubtitle =
        unresolvedConflicts > 0
            ? '有 $unresolvedConflicts 项冲突待处理'
            : syncConfig.isConfigured
            ? '已配置 · 点击管理同步与设备'
            : '跨设备同步对话、角色卡与设定';
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('数据与用量', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space3),
          DuskNavTile(
            key: const Key('settings_nav_sync'),
            icon: Icons.cloud_sync_outlined,
            title: '多端同步',
            subtitle: syncSubtitle,
            trailing:
                unresolvedConflicts > 0
                    ? Row(
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        DuskCountBadge(
                          key: const Key('settings_sync_conflict_badge'),
                          count: unresolvedConflicts,
                        ),
                        const SizedBox(width: DuskSpacing.space2),
                        Icon(
                          Icons.chevron_right_rounded,
                          color: colors.textMuted,
                        ),
                      ],
                    )
                    : null,
            onTap: () => context.go(AppRoutes.settingsSync),
          ),
          const SizedBox(height: DuskSpacing.space2),
          DuskNavTile(
            key: const Key('settings_nav_usage'),
            icon: Icons.bar_chart_rounded,
            title: '用量统计与消费估算',
            subtitle: 'Token 汇总、趋势图表与模型定价规则',
            onTap: () => context.go(AppRoutes.settingsUsage),
          ),
          const SizedBox(height: DuskSpacing.space2),
          DuskNavTile(
            key: const Key('settings_nav_backup'),
            icon: Icons.archive_outlined,
            title: '备份与恢复',
            subtitle: '导出与恢复本地数据备份',
            onTap: () => context.go(AppRoutes.settingsBackup),
          ),
          const SizedBox(height: DuskSpacing.space2),
          DuskNavTile(
            key: const Key('settings_nav_storage'),
            icon: Icons.storage_rounded,
            title: '存储空间管理',
            subtitle: '查看空间占用、清理缓存与无用附件',
            onTap: () => context.go(AppRoutes.settingsStorage),
          ),
        ],
      ),
    );
  }

  Widget _buildMoreCard({
    required BuildContext context,
    required WidgetRef ref,
    required DuskThemeColors colors,
    required bool developerMode,
  }) {
    final logSubtitle = switch (ref.watch(auditLogPolicyProvider)) {
      AsyncData(:final value) => formatAuditPolicySummary(value),
      _ => '已关闭（可开启脱敏操作记录）',
    };
    final hasUpdate = ref.watch(hasAvailableUpdateProvider);

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('更多', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space3),
          DuskNavTile(
            key: const Key('settings_nav_update'),
            icon: Icons.system_update_rounded,
            title: '软件更新',
            subtitle: hasUpdate ? '发现新版本，点击查看详情' : '检查新版本与更新通道设置',
            showBadge: hasUpdate,
            onTap: () => context.go(AppRoutes.settingsUpdate),
          ),
          const SizedBox(height: DuskSpacing.space2),
          DuskNavTile(
            key: const Key('settings_nav_logs'),
            icon: Icons.receipt_long_outlined,
            title: '变更日志',
            subtitle: logSubtitle,
            onTap: () => context.go(AppRoutes.settingsLogs),
          ),
          const SizedBox(height: DuskSpacing.space2),
          DuskNavTile(
            key: const Key('settings_nav_about'),
            icon: Icons.info_outline_rounded,
            title: '关于暮光酒馆',
            subtitle: '版本 v$kAppVersion · 开源与设备信息',
            onTap: () => context.go(AppRoutes.settingsAbout),
          ),
          if (developerMode) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            DuskNavTile(
              key: const Key('settings_nav_developer'),
              icon: Icons.developer_mode_rounded,
              title: '开发者选项',
              subtitle: '核心状态、心跳流诊断与液态玻璃参数',
              onTap: () => context.go(AppRoutes.settingsDeveloper),
            ),
          ],
        ],
      ),
    );
  }
}

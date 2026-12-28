import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/developer_mode_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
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

/// Clean user-facing Settings screen (`/settings`).
///
/// Runtime status and heartbeat diagnostics are hidden inside
/// `DeveloperOptionsScreen` (`/settings/developer`) and only appear once the
/// user unlocks Developer Options from the About screen.
class SettingsScreen extends ConsumerWidget {
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final appearance = ref.watch(appearanceProvider);
    final developerMode = ref.watch(developerModeProvider);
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
                  Text('设置', style: DuskTypography.display(colors.textPrimary)),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '管理对话偏好、外观效果与应用选项。',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  _buildConfigurationHubCard(
                    context: context,
                    ref: ref,
                    colors: colors,
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildAppearanceCard(
                    ref: ref,
                    colors: colors,
                    appearance: appearance,
                    disableAnimations: disableAnimations,
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _buildDataAndAboutCard(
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
      _ => '调节回复风格与默认提示词',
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
      title: '模型与 API 配置',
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

  Widget _buildAppearanceCard({
    required WidgetRef ref,
    required DuskThemeColors colors,
    required AppearanceState appearance,
    required bool disableAnimations,
  }) {
    final notifier = ref.read(appearanceProvider.notifier);
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : appearance.glassQuality;
    final qualityDesc = switch (effectiveQuality) {
      GlassQuality.full => '完整的毛玻璃模糊与光感效果，视觉最细腻。',
      GlassQuality.balanced => '适度柔和的模糊效果，兼顾观感与流畅度。',
      GlassQuality.lowOverhead => '关闭动态模糊以降低耗电与卡顿，适合长时间对话。',
    };

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('外观与流畅度', style: DuskTypography.title(colors.textPrimary)),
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
          Text('毛玻璃效果', style: DuskTypography.subtitle(colors.textPrimary)),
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
            disableAnimations ? '$qualityDesc（已随系统设置自动关闭动态模糊）' : qualityDesc,
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
        ],
      ),
    );
  }

  Widget _buildDataAndAboutCard({
    required BuildContext context,
    required WidgetRef ref,
    required DuskThemeColors colors,
    required bool developerMode,
  }) {
    final logSubtitle = switch (ref.watch(auditLogPolicyProvider)) {
      AsyncData(:final value) => formatAuditPolicySummary(value),
      _ => '已关闭（可开启脱敏操作记录）',
    };

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('更多', style: DuskTypography.title(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space3),
          _SettingsNavTile(
            key: const Key('settings_nav_logs'),
            icon: Icons.receipt_long_outlined,
            title: '变更日志',
            subtitle: logSubtitle,
            onTap: () => context.go(AppRoutes.settingsLogs),
          ),
          const SizedBox(height: DuskSpacing.space2),
          _SettingsNavTile(
            key: const Key('settings_nav_about'),
            icon: Icons.info_outline_rounded,
            title: '关于暮光酒馆',
            subtitle: '版本 v$kAppVersion · 开源与设备信息',
            onTap: () => context.go(AppRoutes.settingsAbout),
          ),
          if (developerMode) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            _SettingsNavTile(
              key: const Key('settings_nav_developer'),
              icon: Icons.developer_mode_rounded,
              title: '开发者选项',
              subtitle: '核心状态、心跳流诊断与本地索引维护',
              onTap: () => context.go(AppRoutes.settingsDeveloper),
            ),
          ],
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

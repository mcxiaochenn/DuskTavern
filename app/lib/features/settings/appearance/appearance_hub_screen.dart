import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/motion_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_nav_tile.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Hub screen (`/settings/appearance`) grouping theme/UI style, background,
/// glass, typography, motion/gestures, and (on Android) launcher icon.
class AppearanceHubScreen extends ConsumerWidget {
  const AppearanceHubScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final theme = ref.watch(themeSettingsProvider);
    final bg = ref.watch(backgroundSettingsProvider);
    final glass = ref.watch(glassSettingsProvider);
    final typo = ref.watch(typographySettingsProvider);
    final motion = ref.watch(motionSettingsProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final styleLabel =
        theme.uiStyle == UiStyleMode.mochi ? 'Mochi 灵动' : 'Material 3';
    final themeLabel = switch (theme.mode) {
      ThemeMode.dark => '深色',
      ThemeMode.light => '浅色',
      ThemeMode.system => '跟随系统',
    };
    final sourceLabel = switch (theme.source) {
      DuskColorSource.dusklight => '默认',
      DuskColorSource.dynamicSystem => '动态取色',
      DuskColorSource.custom => '自定义',
      DuskColorSource.wallpaper => '壁纸取色',
    };
    final bgLabel = switch (bg.source) {
      BackgroundSource.none => '已关闭',
      BackgroundSource.localFile => '本地图片',
      BackgroundSource.apiDynamic => bg.apiPreset.label,
    };
    final glassLabel = glass.style == GlassStyle.liquid ? '液态玻璃' : '毛玻璃';
    final backLabel = switch (motion.backGesture) {
      BackGestureMode.iosSwipe => '侧滑返回',
      BackGestureMode.predictive => '预测性返回',
      BackGestureMode.system => '系统默认',
    };

    return Scaffold(
      backgroundColor:
          uiStyle.hasBackgroundImage
              ? Colors.transparent
              : colors.surfaceCanvas,
      appBar: AppBar(
        leading: IconButton(
          key: const Key('appearance_back_button'),
          tooltip: '返回设置',
          onPressed: () => context.go(AppRoutes.settings),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('外观与交互'),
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
              child: SquircleCard(
                borderRadius: DuskRadius.lg,
                padding: const EdgeInsets.all(DuskSpacing.space4),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Text(
                      '视觉与阅读体验',
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    DuskNavTile(
                      key: const Key('appearance_nav_theme'),
                      icon: Icons.palette_outlined,
                      title: '主题与配色',
                      subtitle: '$styleLabel · $themeLabel · $sourceLabel',
                      onTap: () => context.push(AppRoutes.appearanceTheme),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    DuskNavTile(
                      key: const Key('appearance_nav_background'),
                      icon: Icons.wallpaper_rounded,
                      title: '背景与壁纸',
                      subtitle:
                          '$bgLabel · 卡片不透明度 ${(bg.cardOpacity * 100).round()}%',
                      onTap: () => context.push(AppRoutes.appearanceBackground),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    DuskNavTile(
                      key: const Key('appearance_nav_glass'),
                      icon: Icons.blur_on_rounded,
                      title: '玻璃材质',
                      subtitle:
                          '$glassLabel · 通透度 ${(glass.opacity * 100).round()}%',
                      onTap: () => context.push(AppRoutes.appearanceGlass),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    DuskNavTile(
                      key: const Key('appearance_nav_typography'),
                      icon: Icons.text_fields_rounded,
                      title: '文字与排版',
                      subtitle:
                          '字号 ${typo.chatFontSize.round()} 号 · 行距 ${typo.lineHeight.toStringAsFixed(1)} 倍 · ${typo.fontId == null ? '系统字体' : '自定义字体'}',
                      onTap: () => context.push(AppRoutes.appearanceTypography),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    DuskNavTile(
                      key: const Key('appearance_nav_motion'),
                      icon: Icons.swipe_right_rounded,
                      title: '动画与手势',
                      subtitle:
                          '$backLabel · 动画${motion.level == MotionLevel.full
                              ? '完整'
                              : motion.level == MotionLevel.reduced
                              ? '精简'
                              : '关闭'}',
                      onTap: () => context.push(AppRoutes.appearanceMotion),
                    ),
                    if (Platform.isAndroid) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space2),
                      DuskNavTile(
                        key: const Key('appearance_nav_icon'),
                        icon: Icons.apps_rounded,
                        title: '应用图标',
                        subtitle: '切换桌面深色 / 浅色启动图标',
                        onTap: () => context.push(AppRoutes.appearanceIcon),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

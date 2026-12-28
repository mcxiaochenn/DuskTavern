import 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_color_picker.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Theme mode, hot-switchable UI style (Mochi / MD3), and Monet palette screen
/// (`/settings/appearance/theme`).
class ThemeSettingsScreen extends ConsumerWidget {
  const ThemeSettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final settings = ref.watch(themeSettingsProvider);
    final notifier = ref.read(themeSettingsProvider.notifier);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return Scaffold(
      backgroundColor:
          uiStyle.hasBackgroundImage
              ? Colors.transparent
              : colors.surfaceCanvas,
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回',
          onPressed: () => context.pop(),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('主题与配色'),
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
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '组件风格（实时热切换）',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space1),
                        Text(
                          'Mochi 风格融合 G2 连续圆角、弹簧按压回弹与液态胶囊质感；Material 3 保留原生波纹与标准几何。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('ui_style_mochi'),
                              label: 'Mochi 灵动',
                              icon: Icons.auto_awesome_rounded,
                              selected: settings.uiStyle == UiStyleMode.mochi,
                              onTap:
                                  () => notifier.setUiStyle(UiStyleMode.mochi),
                            ),
                            DuskOptionPill(
                              key: const Key('ui_style_material3'),
                              label: 'Material 3',
                              icon: Icons.layers_outlined,
                              selected:
                                  settings.uiStyle == UiStyleMode.material3,
                              onTap:
                                  () => notifier.setUiStyle(
                                    UiStyleMode.material3,
                                  ),
                            ),
                          ],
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
                          '主题模式',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('theme_mode_dark'),
                              label: '深色',
                              icon: Icons.dark_mode_outlined,
                              selected: settings.mode == ThemeMode.dark,
                              onTap:
                                  () => notifier.setThemeMode(ThemeMode.dark),
                            ),
                            DuskOptionPill(
                              key: const Key('theme_mode_light'),
                              label: '浅色',
                              icon: Icons.light_mode_outlined,
                              selected: settings.mode == ThemeMode.light,
                              onTap:
                                  () => notifier.setThemeMode(ThemeMode.light),
                            ),
                            DuskOptionPill(
                              key: const Key('theme_mode_system'),
                              label: '跟随系统',
                              icon: Icons.brightness_auto_outlined,
                              selected: settings.mode == ThemeMode.system,
                              onTap:
                                  () => notifier.setThemeMode(ThemeMode.system),
                            ),
                          ],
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
                          '配色来源',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space1),
                        Text(
                          '动态取色基于莫奈色板自动生成，并保证正文文字对比度 ≥ 4.5:1。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('color_source_dusklight'),
                              label: '默认',
                              selected:
                                  settings.source == DuskColorSource.dusklight,
                              onTap:
                                  () => notifier.setColorSource(
                                    DuskColorSource.dusklight,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('color_source_dynamic'),
                              label: '跟随系统取色',
                              selected:
                                  settings.source ==
                                  DuskColorSource.dynamicSystem,
                              onTap:
                                  () => notifier.setColorSource(
                                    DuskColorSource.dynamicSystem,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('color_source_custom'),
                              label: '自定义种子色',
                              selected:
                                  settings.source == DuskColorSource.custom,
                              onTap:
                                  () => notifier.setColorSource(
                                    DuskColorSource.custom,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('color_source_wallpaper'),
                              label: '壁纸取色',
                              selected:
                                  settings.source == DuskColorSource.wallpaper,
                              onTap:
                                  () => notifier.setColorSource(
                                    DuskColorSource.wallpaper,
                                  ),
                            ),
                          ],
                        ),
                        if (settings.source ==
                            DuskColorSource.custom) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          DuskColorPicker(
                            selectedColor: settings.customSeed,
                            onChanged: notifier.setCustomSeed,
                          ),
                        ],
                        const SizedBox(height: DuskSpacing.space5),
                        Text(
                          '莫奈色彩风格',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            for (final variant in DynamicSchemeVariant.values)
                              DuskOptionPill(
                                key: Key('monet_variant_${variant.name}'),
                                label: monetVariantLabel(variant),
                                selected: settings.monetVariant == variant,
                                onTap: () => notifier.setMonetVariant(variant),
                              ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space5),
                        Text(
                          '色彩对比度标准',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            for (final level in MonetContrastLevel.values)
                              DuskOptionPill(
                                key: Key('monet_contrast_${level.name}'),
                                label: level.label,
                                selected: settings.contrastLevel == level,
                                onTap: () => notifier.setContrastLevel(level),
                              ),
                          ],
                        ),
                      ],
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

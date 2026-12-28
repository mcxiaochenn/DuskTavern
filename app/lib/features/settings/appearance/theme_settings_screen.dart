import 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_color_picker.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Theme mode & dynamic color palette screen (`/settings/appearance/theme`).
class ThemeSettingsScreen extends ConsumerWidget {
  const ThemeSettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final settings = ref.watch(themeSettingsProvider);
    final notifier = ref.read(themeSettingsProvider.notifier);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return Scaffold(
      backgroundColor: colors.surfaceCanvas,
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
                          '动态取色保留暮光酒馆原有明度阶梯，并自动保证文字对比度 ≥ 4.5:1。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('color_source_dusklight'),
                              label: '暮光青',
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

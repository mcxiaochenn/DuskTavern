import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Glass material tuning screen (`/settings/appearance/glass`) with live preview.
class GlassSettingsScreen extends ConsumerWidget {
  const GlassSettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final glass = ref.watch(glassSettingsProvider);
    final notifier = ref.read(glassSettingsProvider.notifier);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : glass.quality;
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
        title: const Text('玻璃材质'),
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
                  // Live preview over vibrant gradient (only 1 BackdropFilter node on screen)
                  ClipPath(
                    clipper: DuskRadius.clipper(
                      DuskRadius.squircle(DuskRadius.lg),
                    ),
                    child: Container(
                      height: 156,
                      decoration: BoxDecoration(
                        gradient: LinearGradient(
                          begin: Alignment.topLeft,
                          end: Alignment.bottomRight,
                          colors: <Color>[
                            colors.brandPrimaryDeep,
                            colors.semanticInfo,
                            colors.brandPrimary,
                          ],
                        ),
                      ),
                      child: Stack(
                        children: <Widget>[
                          Positioned(
                            left: 24,
                            top: 20,
                            child: Container(
                              width: 72,
                              height: 72,
                              decoration: BoxDecoration(
                                color: colors.semanticWarning.withValues(
                                  alpha: 0.72,
                                ),
                                shape: BoxShape.circle,
                              ),
                            ),
                          ),
                          Positioned(
                            right: 30,
                            bottom: 18,
                            child: Container(
                              width: 84,
                              height: 84,
                              decoration: BoxDecoration(
                                color: colors.semanticDanger.withValues(
                                  alpha: 0.65,
                                ),
                                shape: BoxShape.circle,
                              ),
                            ),
                          ),
                          Center(
                            child: SizedBox(
                              width: 240,
                              height: 64,
                              child: DuskGlassSurface(
                                key: const Key('glass_preview_surface'),
                                tier: GlassTier.standard,
                                isPill: true,
                                padding: const EdgeInsets.symmetric(
                                  horizontal: DuskSpacing.space4,
                                ),
                                child: Center(
                                  child: Text(
                                    glass.style == GlassStyle.liquid
                                        ? '液态玻璃实时预览'
                                        : '毛玻璃实时预览',
                                    style: DuskTypography.subtitle(
                                      colors.textPrimary,
                                    ),
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ],
                      ),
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
                          '玻璃风格',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('glass_style_frosted'),
                              label: '毛玻璃',
                              selected: glass.style == GlassStyle.frosted,
                              onTap:
                                  () => notifier.setStyle(GlassStyle.frosted),
                            ),
                            DuskOptionPill(
                              key: const Key('glass_style_liquid'),
                              label: '液态玻璃',
                              selected: glass.style == GlassStyle.liquid,
                              onTap: () => notifier.setStyle(GlassStyle.liquid),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Text(
                          '液态玻璃在支持 Impeller 着色器的平台启用边缘折射与色散，其余平台自动降级为仿液态高光描边。',
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                        const SizedBox(height: DuskSpacing.space5),
                        Text(
                          '画质档位',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('glass_quality_full'),
                              label: '完整玻璃',
                              selected: glass.quality == GlassQuality.full,
                              onTap:
                                  () => notifier.setQuality(GlassQuality.full),
                            ),
                            DuskOptionPill(
                              key: const Key('glass_quality_balanced'),
                              label: '均衡模式',
                              selected: glass.quality == GlassQuality.balanced,
                              onTap:
                                  () => notifier.setQuality(
                                    GlassQuality.balanced,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('glass_quality_low_overhead'),
                              label: '低开销',
                              selected:
                                  glass.quality == GlassQuality.lowOverhead,
                              onTap:
                                  () => notifier.setQuality(
                                    GlassQuality.lowOverhead,
                                  ),
                            ),
                          ],
                        ),
                        if (disableAnimations) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            '已随系统「减弱动态效果」自动切换为低开销模式。',
                            style: DuskTypography.caption(
                              colors.semanticWarning,
                            ),
                          ),
                        ],
                        const SizedBox(height: DuskSpacing.space5),
                        _SliderRow(
                          label: '通透度',
                          valueLabel: '${(glass.opacity * 100).round()}%',
                          value: glass.opacity,
                          onChanged: notifier.setOpacity,
                        ),
                        _SliderRow(
                          label: '模糊强度',
                          valueLabel:
                              effectiveQuality == GlassQuality.lowOverhead
                                  ? '已关闭'
                                  : '${DuskGlassSurface.blurSigmaFor(GlassTier.standard, effectiveQuality, blurStrength: glass.blurStrength).toStringAsFixed(1)} px',
                          value: glass.blurStrength,
                          onChanged:
                              effectiveQuality == GlassQuality.lowOverhead
                                  ? null
                                  : notifier.setBlurStrength,
                        ),
                        if (glass.style == GlassStyle.liquid)
                          _SliderRow(
                            label: '折射强度',
                            valueLabel: '${(glass.refraction * 100).round()}%',
                            value: glass.refraction,
                            onChanged:
                                effectiveQuality == GlassQuality.lowOverhead
                                    ? null
                                    : notifier.setRefraction,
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

class _SliderRow extends StatelessWidget {
  const _SliderRow({
    required this.label,
    required this.valueLabel,
    required this.value,
    required this.onChanged,
  });

  final String label;
  final String valueLabel;
  final double value;
  final ValueChanged<double>? onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: <Widget>[
            Text(label, style: DuskTypography.subtitle(colors.textPrimary)),
            Text(valueLabel, style: DuskTypography.mono(colors.textSecondary)),
          ],
        ),
        Slider(value: value, min: 0, max: 1, onChanged: onChanged),
      ],
    );
  }
}

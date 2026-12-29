import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Glass material tuning screen (`/settings/appearance/glass`) with pinned live
/// preview (isolated from scroll overscroll transforms) and one-tap Reset.
class GlassSettingsScreen extends ConsumerWidget {
  const GlassSettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final uiStyle = DuskUiStyleTheme.of(context);
    final glass = ref.watch(glassSettingsProvider);
    final notifier = ref.read(glassSettingsProvider.notifier);
    final backendAsync = ref.watch(liquidGlassBackendProvider);
    final backend = switch (backendAsync) {
      AsyncData(:final value) => value,
      _ => null,
    };
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : glass.quality;
    final backendStatusLabel = _describeBackendStatus(
      glass: glass,
      effectiveQuality: effectiveQuality,
      backend: backend,
    );
    final effectiveBlurPx =
        effectiveQuality == GlassQuality.lowOverhead
            ? 0.0
            : glass.style == GlassStyle.liquid
            ? DuskGlassSurface.liquidBlurSigmaFor(
              glass.opacity,
              quality: effectiveQuality,
            )
            : DuskGlassSurface.blurSigmaFor(
              GlassTier.standard,
              effectiveQuality,
              blurStrength: glass.blurStrength,
            );
    final translucencyLabel =
        effectiveQuality == GlassQuality.lowOverhead
            ? '${(glass.opacity * 100).round()}% · 已关闭模糊'
            : '${(glass.opacity * 100).round()}% · 模糊 ${effectiveBlurPx.toStringAsFixed(1)} px';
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
        title: const Text('玻璃材质'),
        actions: <Widget>[
          TextButton.icon(
            key: const Key('glass_reset_button'),
            onPressed: () async {
              await notifier.resetToDefaults();
              if (!context.mounted) return;
              ScaffoldMessenger.of(context).showSnackBar(
                const SnackBar(content: Text('已重置为默认玻璃参数（通透度 80%）')),
              );
            },
            icon: const Icon(Icons.restart_alt_rounded, size: 18),
            label: const Text('重置'),
          ),
          const SizedBox(width: DuskSpacing.space2),
        ],
      ),
      body: Column(
        children: <Widget>[
          // Pinned outside the scrollable list so overscroll physics never
          // warp the Impeller shader sampling matrix of the live glass preview.
          Padding(
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.pagePaddingHorizontal,
              DuskSpacing.space2,
              DuskSpacing.pagePaddingHorizontal,
              DuskSpacing.space3,
            ),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: DuskSpacing.maxReadingWidth,
                ),
                child: RepaintBoundary(
                  child: ClipPath(
                    clipper: DuskRadius.clipper(
                      uiStyle.cardShape(DuskRadius.lg),
                    ),
                    child: Container(
                      height: 152,
                      decoration: BoxDecoration(
                        gradient: LinearGradient(
                          begin: Alignment.topLeft,
                          end: Alignment.bottomRight,
                          colors:
                              isLight
                                  ? <Color>[
                                    Color.alphaBlend(
                                      colors.brandPrimary.withValues(
                                        alpha: 0.24,
                                      ),
                                      colors.surfaceBase,
                                    ),
                                    Color.alphaBlend(
                                      colors.semanticInfo.withValues(
                                        alpha: 0.28,
                                      ),
                                      colors.surfaceElevated1,
                                    ),
                                    Color.alphaBlend(
                                      colors.brandPrimary.withValues(
                                        alpha: 0.34,
                                      ),
                                      colors.surfaceElevated2,
                                    ),
                                  ]
                                  : <Color>[
                                    colors.brandPrimaryDeep,
                                    colors.semanticInfo,
                                    colors.brandPrimary,
                                  ],
                        ),
                      ),
                      child: Stack(
                        fit: StackFit.expand,
                        children: <Widget>[
                          CustomPaint(
                            painter: _PreviewGridPainter(
                              lineColor: (isLight
                                      ? colors.brandPrimaryDeep
                                      : colors.textOnPrimary)
                                  .withValues(alpha: isLight ? 0.16 : 0.24),
                            ),
                          ),
                          Positioned(
                            left: 20,
                            top: 16,
                            child: Container(
                              width: 78,
                              height: 78,
                              decoration: BoxDecoration(
                                color: colors.semanticWarning.withValues(
                                  alpha: isLight ? 0.58 : 0.85,
                                ),
                                shape: BoxShape.circle,
                              ),
                            ),
                          ),
                          Positioned(
                            right: 26,
                            bottom: 14,
                            child: Container(
                              width: 88,
                              height: 88,
                              decoration: BoxDecoration(
                                color: colors.semanticDanger.withValues(
                                  alpha: isLight ? 0.52 : 0.80,
                                ),
                                shape: BoxShape.circle,
                              ),
                            ),
                          ),
                          Center(
                            child: IgnorePointer(
                              child: FittedBox(
                                fit: BoxFit.scaleDown,
                                child: Text(
                                  'DUSK • LIQUID • GLASS',
                                  maxLines: 1,
                                  style: DuskTypography.display(
                                    (isLight
                                            ? colors.brandPrimaryDeep
                                            : colors.textOnPrimary)
                                        .withValues(
                                          alpha: isLight ? 0.42 : 0.72,
                                        ),
                                  ).copyWith(
                                    fontSize: 28,
                                    letterSpacing: 3.0,
                                    fontWeight: FontWeight.w800,
                                  ),
                                ),
                              ),
                            ),
                          ),
                          Center(
                            child: SizedBox(
                              width: 248,
                              height: 68,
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
                ),
              ),
            ),
          ),
          Expanded(
            child: ListView(
              padding: EdgeInsets.fromLTRB(
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space1,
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
                                onTap:
                                    () => notifier.setStyle(GlassStyle.liquid),
                              ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            '液态玻璃在支持 Impeller 着色器的平台启用边缘折射与色散，其余平台自动降级为仿液态高光描边。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          const SizedBox(height: DuskSpacing.space1),
                          Text(
                            backendStatusLabel,
                            key: const Key('glass_backend_status_label'),
                            style: DuskTypography.caption(
                              backend?.loadError != null
                                  ? colors.semanticWarning
                                  : backend?.shaderReady == true &&
                                      glass.style == GlassStyle.liquid &&
                                      effectiveQuality == GlassQuality.full
                                  ? colors.brandPrimary
                                  : colors.textMuted,
                            ),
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
                                    () =>
                                        notifier.setQuality(GlassQuality.full),
                              ),
                              DuskOptionPill(
                                key: const Key('glass_quality_balanced'),
                                label: '均衡模式',
                                selected:
                                    glass.quality == GlassQuality.balanced,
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
                            sliderKey: const Key('glass_opacity_slider'),
                            label: '通透度',
                            valueLabel: translucencyLabel,
                            value: glass.opacity,
                            leadingHint: '磨砂（强模糊）',
                            trailingHint: '清透（低模糊）',
                            onChanged: notifier.setOpacity,
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            '向右越清透、模糊越轻；向左越厚重磨砂、文字对比度更高。折射强度可在「开发者选项」中微调。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _PreviewGridPainter extends CustomPainter {
  const _PreviewGridPainter({required this.lineColor});

  final Color lineColor;

  @override
  void paint(Canvas canvas, Size size) {
    final paint =
        Paint()
          ..color = lineColor
          ..strokeWidth = 1.4;
    for (double x = 0; x < size.width; x += 22) {
      canvas.drawLine(Offset(x, 0), Offset(x, size.height), paint);
    }
    for (double y = 0; y < size.height; y += 22) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), paint);
    }
  }

  @override
  bool shouldRepaint(_PreviewGridPainter oldDelegate) =>
      oldDelegate.lineColor != lineColor;
}

String _describeBackendStatus({
  required GlassSettings glass,
  required GlassQuality effectiveQuality,
  required LiquidGlassBackendState? backend,
}) {
  if (effectiveQuality == GlassQuality.lowOverhead) {
    return '当前渲染：低开销模式（已跳过 BackdropFilter 动态模糊）';
  }
  if (glass.style != GlassStyle.liquid) {
    return '当前渲染：标准毛玻璃（BackdropFilter 高斯模糊）';
  }
  if (backend == null) {
    return '当前渲染：正在检测液态玻璃着色器后端…';
  }
  if (backend.loadError != null) {
    return '当前渲染：仿液态高光降级（着色器加载失败：${backend.loadError}）';
  }
  if (!backend.shaderFilterSupported) {
    return '当前渲染：仿液态高光降级（当前后端不支持 ImageFilter.shader）';
  }
  if (effectiveQuality != GlassQuality.full) {
    return '当前渲染：仿液态高光降级（均衡档位，切至「完整玻璃」启用真折射）';
  }
  return backend.shaderReady
      ? '当前渲染：Impeller 实时折射着色器已激活'
      : '当前渲染：仿液态高光降级（着色器未就绪）';
}

class _SliderRow extends StatelessWidget {
  const _SliderRow({
    this.sliderKey,
    required this.label,
    required this.valueLabel,
    required this.value,
    this.leadingHint,
    this.trailingHint,
    required this.onChanged,
  });

  final Key? sliderKey;
  final String label;
  final String valueLabel;
  final double value;
  final String? leadingHint;
  final String? trailingHint;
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
        Slider(
          key: sliderKey,
          value: value,
          min: 0,
          max: 1,
          onChanged: onChanged,
        ),
        if (leadingHint != null || trailingHint != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: DuskSpacing.space1),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text(
                  leadingHint ?? '',
                  style: DuskTypography.caption(colors.textMuted),
                ),
                Text(
                  trailingHint ?? '',
                  style: DuskTypography.caption(colors.textMuted),
                ),
              ],
            ),
          ),
      ],
    );
  }
}

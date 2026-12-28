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
                const SnackBar(
                  content: Text('已重置为默认参数（通透度 100% / 模糊 12.0 px / 折射 80%）'),
                ),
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
                          colors: <Color>[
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
                              lineColor: colors.textOnPrimary.withValues(
                                alpha: 0.24,
                              ),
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
                                  alpha: 0.85,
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
                                  alpha: 0.80,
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
                                    colors.textOnPrimary.withValues(
                                      alpha: 0.72,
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
                              valueLabel:
                                  '${(glass.refraction * 100).round()}%',
                              value: glass.refraction,
                              onChanged:
                                  effectiveQuality == GlassQuality.lowOverhead
                                      ? null
                                      : notifier.setRefraction,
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

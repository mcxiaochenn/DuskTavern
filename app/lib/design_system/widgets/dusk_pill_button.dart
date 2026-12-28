import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Visual style variants for [DuskPillButton].
enum DuskPillButtonVariant { primary, secondary, subtle, danger }

/// Capsule action button meeting the 44dp minimum touch target baseline.
class DuskPillButton extends StatelessWidget {
  const DuskPillButton({
    super.key,
    required this.label,
    required this.onPressed,
    this.icon,
    this.variant = DuskPillButtonVariant.primary,
    this.isLoading = false,
    this.expanded = false,
    this.padding = const EdgeInsets.symmetric(
      horizontal: DuskSpacing.space5,
      vertical: DuskSpacing.space2,
    ),
  });

  final String label;
  final VoidCallback? onPressed;
  final IconData? icon;
  final DuskPillButtonVariant variant;
  final bool isLoading;
  final bool expanded;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final interactive = onPressed != null && !isLoading;
    final showDisabledStyle = onPressed == null && !isLoading;

    final subtleBackground = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceBase,
    );

    final (background, foreground, borderColor) = switch (variant) {
      DuskPillButtonVariant.primary => (
        colors.brandPrimary,
        colors.textOnPrimary,
        Colors.transparent,
      ),
      DuskPillButtonVariant.secondary => (
        colors.surfaceElevated2,
        colors.textPrimary,
        colors.borderStrong,
      ),
      DuskPillButtonVariant.subtle => (
        subtleBackground,
        isLight ? colors.brandPrimaryDeep : colors.brandPrimary,
        colors.borderSubtle,
      ),
      DuskPillButtonVariant.danger => (
        colors.semanticDanger,
        colors.textOnPrimary,
        Colors.transparent,
      ),
    };

    final effectiveBackground =
        showDisabledStyle ? colors.surfaceElevated2 : background;
    final effectiveForeground =
        showDisabledStyle ? colors.textMuted : foreground;
    final effectiveBorder =
        showDisabledStyle ? colors.borderSubtle : borderColor;

    final shape = DuskRadius.pillShape(
      side: BorderSide(
        color: effectiveBorder,
        width: 1,
        strokeAlign: BorderSide.strokeAlignInside,
      ),
    );

    final leading =
        isLoading
            ? SizedBox(
              width: 16,
              height: 16,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: effectiveForeground,
              ),
            )
            : icon == null
            ? null
            : Icon(icon, size: 18, color: effectiveForeground);

    final labelWidget = Text(
      label,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: DuskTypography.subtitle(effectiveForeground),
    );

    final inner = Row(
      mainAxisSize: expanded ? MainAxisSize.max : MainAxisSize.min,
      mainAxisAlignment: MainAxisAlignment.center,
      children: <Widget>[
        if (leading != null) ...<Widget>[
          leading,
          const SizedBox(width: DuskSpacing.space2),
        ],
        Flexible(child: labelWidget),
      ],
    );

    final uiStyle = DuskUiStyleTheme.of(context);
    final button = Material(
      color: effectiveBackground,
      shape: shape,
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        customBorder: DuskRadius.pillShape(),
        onTap: interactive ? onPressed : null,
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
            minWidth: DuskSpacing.minTouchTarget,
          ),
          child: Padding(padding: padding, child: inner),
        ),
      ),
    );
    if (interactive && uiStyle.isMochi) {
      return MochiElasticTap(
        onTap: onPressed,
        pressedScale: 0.95,
        child: button,
      );
    }
    return button;
  }
}

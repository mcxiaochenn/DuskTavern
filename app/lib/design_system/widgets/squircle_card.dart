import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:flutter/material.dart';

/// Lightweight non-blurring card safe inside scrollable lists.
///
/// Adapts live to [UiStyleMode] (G2 continuous superellipse + elastic press
/// feedback in Mochi mode vs standard MD3 rounded rectangle + ripple) and
/// honors global wallpaper `cardOpacity`.
class SquircleCard extends StatelessWidget {
  const SquircleCard({
    super.key,
    required this.child,
    this.borderRadius = DuskRadius.md,
    this.padding = const EdgeInsets.all(DuskSpacing.cardPadding),
    this.color,
    this.borderColor,
    this.onTap,
  });

  final Widget child;
  final double borderRadius;
  final EdgeInsetsGeometry padding;
  final Color? color;
  final Color? borderColor;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final clipShape = uiStyle.cardShape(borderRadius);
    final borderShape = uiStyle.cardShape(
      borderRadius,
      side: BorderSide(
        color: borderColor ?? colors.borderSubtle,
        width: 1,
        strokeAlign: BorderSide.strokeAlignInside,
      ),
    );
    final baseColor = color ?? colors.surfaceElevated1;
    final resolvedColor = uiStyle.resolveCardColor(baseColor);
    final padded = Padding(padding: padding, child: child);
    final content =
        onTap == null
            ? padded
            : InkWell(customBorder: clipShape, onTap: onTap, child: padded);

    final card = DecoratedBox(
      position: DecorationPosition.foreground,
      decoration: ShapeDecoration(shape: borderShape),
      child: ClipPath(
        clipper: DuskRadius.clipper(clipShape),
        child: Material(color: resolvedColor, child: content),
      ),
    );

    if (onTap != null && uiStyle.isMochi) {
      return MochiElasticTap(onTap: onTap, pressedScale: 0.98, child: card);
    }
    return card;
  }
}

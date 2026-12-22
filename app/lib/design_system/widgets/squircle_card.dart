import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:flutter/material.dart';

/// Lightweight non-blurring squircle card safe inside scrollable lists.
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
    final clipShape = DuskRadius.squircle(borderRadius);
    final borderShape = DuskRadius.squircle(
      borderRadius,
      side: BorderSide(
        color: borderColor ?? colors.borderSubtle,
        width: 1,
        strokeAlign: BorderSide.strokeAlignInside,
      ),
    );
    final padded = Padding(padding: padding, child: child);
    final content =
        onTap == null
            ? padded
            : Material(
              type: MaterialType.transparency,
              child: InkWell(
                customBorder: clipShape,
                onTap: onTap,
                child: padded,
              ),
            );

    return DecoratedBox(
      position: DecorationPosition.foreground,
      decoration: ShapeDecoration(shape: borderShape),
      child: ClipPath(
        clipper: DuskRadius.clipper(clipShape),
        child: ColoredBox(
          color: color ?? colors.surfaceElevated1,
          child: content,
        ),
      ),
    );
  }
}

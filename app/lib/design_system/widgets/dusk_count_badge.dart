import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Lightweight numeric badge used for pending counts (e.g. unresolved conflicts).
///
/// Renders nothing when [count] is not positive, and never uses a blur layer so
/// it is safe inside scrollable lists and navigation bars.
class DuskCountBadge extends StatelessWidget {
  const DuskCountBadge({super.key, required this.count});

  final int count;

  @override
  Widget build(BuildContext context) {
    if (count <= 0) {
      return const SizedBox.shrink();
    }
    final colors = DuskThemeColors.of(context);
    final label = count > 99 ? '99+' : '$count';
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: DuskSpacing.space2),
      constraints: const BoxConstraints(minWidth: 20, minHeight: 20),
      alignment: Alignment.center,
      decoration: ShapeDecoration(
        color: colors.semanticDanger,
        shape: DuskRadius.pillShape(
          side: BorderSide(color: colors.surfaceBase, width: 1),
        ),
      ),
      child: Text(
        label,
        style: DuskTypography.caption(
          colors.textOnPrimary,
        ).copyWith(fontWeight: FontWeight.w700),
      ),
    );
  }
}

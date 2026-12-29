import 'package:dusk_tavern/design_system/motion/mochi_motion.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Selectable pill chip used in Settings and Appearance submenus.
///
/// Hot-switches between Mochi elastic capsule and Material 3 tonal chip.
class DuskOptionPill extends StatelessWidget {
  const DuskOptionPill({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
    this.icon,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final background = selected ? colors.brandPrimary : colors.surfaceElevated2;
    final foreground = selected ? colors.textOnPrimary : colors.textPrimary;
    final border = selected ? Colors.transparent : colors.borderSubtle;
    final shape =
        uiStyle.isMochi
            ? DuskRadius.pillShape(
              side: BorderSide(
                color: border,
                width: 1,
                strokeAlign: BorderSide.strokeAlignInside,
              ),
            )
            : RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(12),
              side: BorderSide(
                color: border,
                width: 1,
                strokeAlign: BorderSide.strokeAlignInside,
              ),
            );

    final pillBody = Material(
      color: background,
      shape: shape,
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        customBorder: shape,
        onTap: onTap,
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
            minWidth: DuskSpacing.minTouchTarget,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space4,
              vertical: DuskSpacing.space2,
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                if (icon != null) ...<Widget>[
                  Icon(icon, size: 16, color: foreground),
                  const SizedBox(width: DuskSpacing.space1),
                ],
                Flexible(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.subtitle(foreground),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    return Semantics(
      button: true,
      selected: selected,
      child:
          uiStyle.isMochi
              ? MochiElasticTap(
                onTap: onTap,
                pressedScale: 0.94,
                child: pillBody,
              )
              : pillBody,
    );
  }
}

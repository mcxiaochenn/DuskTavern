import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';

/// Shared navigation row card used across Settings and Appearance submenus.
class DuskNavTile extends StatelessWidget {
  const DuskNavTile({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.onTap,
    this.showBadge = false,
    this.trailing,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final VoidCallback onTap;
  final bool showBadge;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return SquircleCard(
      borderRadius: DuskRadius.md,
      color: colors.surfaceElevated2,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space3,
      ),
      onTap: onTap,
      child: Row(
        children: <Widget>[
          Stack(
            clipBehavior: Clip.none,
            children: <Widget>[
              Icon(icon, color: colors.brandPrimary, size: 22),
              if (showBadge)
                Positioned(
                  right: -3,
                  top: -3,
                  child: Container(
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(
                      color: colors.semanticDanger,
                      shape: BoxShape.circle,
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(title, style: DuskTypography.subtitle(colors.textPrimary)),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          trailing ??
              Icon(Icons.chevron_right_rounded, color: colors.textMuted),
        ],
      ),
    );
  }
}

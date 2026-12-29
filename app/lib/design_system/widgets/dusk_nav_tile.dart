import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';

/// Shared navigation row used across Settings and Appearance submenus.
///
/// When [grouped] is true (the default inside [DuskGroupedCard]), renders as a
/// flat inline row with a tinted icon badge and subtle press highlight,
/// avoiding nested card-in-card chrome.
class DuskNavTile extends StatelessWidget {
  const DuskNavTile({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.onTap,
    this.showBadge = false,
    this.trailing,
    this.grouped = true,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final VoidCallback onTap;
  final bool showBadge;
  final Widget? trailing;
  final bool grouped;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final rowContent = Row(
      children: <Widget>[
        Stack(
          clipBehavior: Clip.none,
          children: <Widget>[
            DecoratedBox(
              decoration: ShapeDecoration(
                color: colors.brandTintSubtle,
                shape: DuskRadius.squircle(DuskRadius.sm),
              ),
              child: SizedBox(
                width: 36,
                height: 36,
                child: Center(
                  child: Icon(icon, color: colors.brandPrimary, size: 20),
                ),
              ),
            ),
            if (showBadge)
              Positioned(
                right: -2,
                top: -2,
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
        const SizedBox(width: DuskSpacing.space2),
        trailing ?? Icon(Icons.chevron_right_rounded, color: colors.textMuted),
      ],
    );

    if (grouped) {
      return Material(
        type: MaterialType.transparency,
        child: InkWell(
          onTap: onTap,
          hoverColor: colors.brandTintSubtle.withValues(alpha: 0.6),
          highlightColor: colors.brandTintSubtle,
          splashColor: colors.brandTintSubtle,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: DuskSpacing.minTouchTarget + 16,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space4,
                vertical: DuskSpacing.space3,
              ),
              child: rowContent,
            ),
          ),
        ),
      );
    }

    return SquircleCard(
      borderRadius: DuskRadius.md,
      color: colors.surfaceElevated2,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space3,
      ),
      onTap: onTap,
      child: rowContent,
    );
  }
}

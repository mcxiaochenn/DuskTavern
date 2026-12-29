import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';

/// Clean grouped settings section with an external header above a single
/// continuous-corner card and subtle hairline dividers between rows.
///
/// Eliminates nested "card-inside-card" clutter while staying zero-blur
/// (`AGENTS.md` §4.2).
class DuskGroupedCard extends StatelessWidget {
  const DuskGroupedCard({
    super.key,
    this.title,
    required this.children,
    this.dividerIndent = 64.0,
    this.borderRadius = DuskRadius.lg,
  });

  final String? title;
  final List<Widget> children;
  final double dividerIndent;
  final double borderRadius;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final headerColor =
        hasBg
            ? colors.textPrimary.withValues(alpha: 0.80)
            : colors.textSecondary;

    final card = SquircleCard(
      borderRadius: borderRadius,
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          for (var i = 0; i < children.length; i++) ...<Widget>[
            children[i],
            if (i < children.length - 1)
              Divider(
                height: 1,
                indent: dividerIndent,
                endIndent: DuskSpacing.space4,
                color: colors.borderSubtle,
              ),
          ],
        ],
      ),
    );

    if (title == null || title!.trim().isEmpty) {
      return card;
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.only(
            left: DuskSpacing.space2,
            bottom: DuskSpacing.space2,
          ),
          child: Text(
            title!,
            style: DuskTypography.caption(
              headerColor,
            ).copyWith(fontWeight: FontWeight.w600, letterSpacing: 0.2),
          ),
        ),
        card,
      ],
    );
  }
}

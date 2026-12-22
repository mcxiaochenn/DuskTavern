import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// Dusklight placeholder screen for the world-info lorebook route.
class WorldInfoPlaceholderScreen extends StatelessWidget {
  const WorldInfoPlaceholderScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final iconBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );

    final bottomPadding =
        MediaQuery.paddingOf(context).bottom +
        DuskSpacing.pagePaddingHorizontal;

    return SafeArea(
      bottom: false,
      child: Center(
        child: SingleChildScrollView(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              maxWidth: DuskSpacing.maxReadingWidth,
            ),
            child: SquircleCard(
              borderRadius: DuskRadius.lg,
              padding: const EdgeInsets.all(DuskSpacing.space6),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Container(
                    width: 56,
                    height: 56,
                    decoration: ShapeDecoration(
                      color: iconBg,
                      shape: DuskRadius.squircle(DuskRadius.md),
                    ),
                    child: Icon(
                      Icons.menu_book_outlined,
                      size: 28,
                      color: colors.brandPrimary,
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  Text(
                    '世界书',
                    style: DuskTypography.display(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    '世界书条目编辑与递归关键词匹配引擎将在后续版本接入。',
                    textAlign: TextAlign.center,
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  DuskPillButton(
                    label: '前往设置',
                    icon: Icons.tune,
                    variant: DuskPillButtonVariant.subtle,
                    onPressed: () => context.go(AppRoutes.settings),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

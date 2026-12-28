import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

/// Theme-aware DuskTavern SVG brand mark (`logo_dark.svg` / `logo_light.svg`).
class DuskLogo extends StatelessWidget {
  const DuskLogo({super.key, this.size = 84, this.forceBrightness});

  final double size;
  final Brightness? forceBrightness;

  @override
  Widget build(BuildContext context) {
    final brightness = forceBrightness ?? Theme.of(context).brightness;
    final asset =
        brightness == Brightness.light
            ? 'assets/branding/logo_light.svg'
            : 'assets/branding/logo_dark.svg';
    final colors = DuskThemeColors.of(context);
    return SvgPicture.asset(
      asset,
      width: size,
      height: size,
      placeholderBuilder:
          (_) => SizedBox(
            width: size,
            height: size,
            child: Icon(
              Icons.nightlight_round,
              size: size * 0.5,
              color: colors.brandPrimary,
            ),
          ),
    );
  }
}

/// Reusable empty/spacing helper keeping branding imports tidy.
class DuskBrandSpacer extends StatelessWidget {
  const DuskBrandSpacer({super.key});

  @override
  Widget build(BuildContext context) =>
      const SizedBox(height: DuskSpacing.space3);
}

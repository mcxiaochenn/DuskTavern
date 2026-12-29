import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';

/// Unified floating Dusklight Glass top bar shared across sub-pages.
///
/// Automatically honors global [GlassQuality] from [DuskGlassScope] (skipping
/// `BackdropFilter` entirely in `lowOverhead` mode or reduced-motion).
class DuskFloatingTopBar extends StatelessWidget {
  /// Standard vertical padding above scrollable content inside [DuskSubPageScaffold].
  static double contentTopPadding(
    BuildContext context, {
    double extra = DuskSpacing.space2,
  }) {
    return extra;
  }

  const DuskFloatingTopBar({
    super.key,
    required this.title,
    required this.onBack,
    this.subtitle,
    this.backButtonKey,
    this.backTooltip = '返回',
    this.leading,
    this.actions = const <Widget>[],
    this.maxWidth = DuskSpacing.maxReadingWidth,
    this.quality,
  });

  final String title;
  final String? subtitle;
  final VoidCallback onBack;
  final Key? backButtonKey;
  final String backTooltip;
  final Widget? leading;
  final List<Widget> actions;
  final double maxWidth;
  final GlassQuality? quality;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);

    return SafeArea(
      bottom: false,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space2,
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space2,
        ),
        child: Center(
          child: ConstrainedBox(
            constraints: BoxConstraints(maxWidth: maxWidth),
            child: DuskGlassSurface(
              tier: GlassTier.standard,
              quality: quality,
              borderRadius: DuskRadius.lg,
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space2,
                vertical: DuskSpacing.space1,
              ),
              child: Row(
                children: <Widget>[
                  IconButton(
                    key: backButtonKey,
                    tooltip: backTooltip,
                    constraints: const BoxConstraints(
                      minWidth: DuskSpacing.minTouchTarget,
                      minHeight: DuskSpacing.minTouchTarget,
                    ),
                    onPressed: onBack,
                    icon: Icon(
                      Icons.arrow_back_rounded,
                      color: colors.textPrimary,
                    ),
                  ),
                  if (leading != null) ...<Widget>[
                    const SizedBox(width: DuskSpacing.space1),
                    leading!,
                    const SizedBox(width: DuskSpacing.space3),
                  ] else
                    const SizedBox(width: DuskSpacing.space1),
                  Expanded(
                    child:
                        subtitle == null
                            ? Text(
                              title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: DuskTypography.title(colors.textPrimary),
                            )
                            : Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              mainAxisSize: MainAxisSize.min,
                              children: <Widget>[
                                Text(
                                  title,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: DuskTypography.subtitle(
                                    colors.textPrimary,
                                  ),
                                ),
                                Text(
                                  subtitle!,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: DuskTypography.caption(
                                    colors.textSecondary,
                                  ),
                                ),
                              ],
                            ),
                  ),
                  ...actions,
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Circular floating glass icon button for immersive Hero screens (e.g. About)
/// where a full-width top bar would obscure the hero composition.
class DuskFloatingIconButton extends StatelessWidget {
  const DuskFloatingIconButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onPressed,
    this.buttonKey,
    this.quality,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback onPressed;
  final Key? buttonKey;
  final GlassQuality? quality;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return DuskGlassSurface(
      tier: GlassTier.standard,
      quality: quality,
      isPill: true,
      padding: EdgeInsets.zero,
      child: IconButton(
        key: buttonKey,
        tooltip: tooltip,
        constraints: const BoxConstraints(
          minWidth: DuskSpacing.minTouchTarget,
          minHeight: DuskSpacing.minTouchTarget,
        ),
        onPressed: onPressed,
        icon: Icon(icon, color: colors.textPrimary),
      ),
    );
  }
}

/// Standard sub-page scaffold pairing a transparent wallpaper-aware canvas with
/// a pinned [DuskFloatingTopBar] above the scrollable body (matching
/// `ChatScreen`'s layout) so top-most controls are never obscured by the header
/// while active `BackdropFilter` count stays strictly `<= 1`.
class DuskSubPageScaffold extends StatelessWidget {
  const DuskSubPageScaffold({
    super.key,
    required this.title,
    required this.onBack,
    required this.body,
    this.subtitle,
    this.backButtonKey,
    this.backTooltip = '返回',
    this.leading,
    this.actions = const <Widget>[],
    this.floatingActionButton,
    this.maxWidth = DuskSpacing.maxReadingWidth,
  });

  final String title;
  final String? subtitle;
  final VoidCallback onBack;
  final Key? backButtonKey;
  final String backTooltip;
  final Widget? leading;
  final List<Widget> actions;
  final Widget body;
  final Widget? floatingActionButton;
  final double maxWidth;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;

    return Scaffold(
      backgroundColor: hasBg ? Colors.transparent : colors.surfaceCanvas,
      floatingActionButton: floatingActionButton,
      body: Column(
        children: <Widget>[
          DuskFloatingTopBar(
            title: title,
            subtitle: subtitle,
            onBack: onBack,
            backButtonKey: backButtonKey,
            backTooltip: backTooltip,
            leading: leading,
            actions: actions,
            maxWidth: maxWidth,
          ),
          Expanded(child: body),
        ],
      ),
    );
  }
}

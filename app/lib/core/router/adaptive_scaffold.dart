import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Responsive width breakpoints from `docs/DESIGN_SYSTEM.md` §6.
abstract final class DuskBreakpoints {
  static const double tablet = 600.0;
  static const double desktop = 1024.0;
  static const double tabletRailWidth = 76.0;
  static const double desktopRailWidth = 72.0;
  static const double mobileNavClearance = 88.0;
}

class _NavDestinationSpec {
  const _NavDestinationSpec({
    required this.label,
    required this.icon,
    required this.selectedIcon,
    required this.keyName,
  });

  final String label;
  final IconData icon;
  final IconData selectedIcon;
  final String keyName;
}

const List<_NavDestinationSpec> _destinations = <_NavDestinationSpec>[
  _NavDestinationSpec(
    label: '角色',
    icon: Icons.style_outlined,
    selectedIcon: Icons.style,
    keyName: 'nav_dest_gallery',
  ),
  _NavDestinationSpec(
    label: '对话',
    icon: Icons.chat_bubble_outline,
    selectedIcon: Icons.chat_bubble,
    keyName: 'nav_dest_chat',
  ),
  _NavDestinationSpec(
    label: '世界书',
    icon: Icons.menu_book_outlined,
    selectedIcon: Icons.menu_book,
    keyName: 'nav_dest_world_info',
  ),
  _NavDestinationSpec(
    label: '设置',
    icon: Icons.tune_outlined,
    selectedIcon: Icons.tune,
    keyName: 'nav_dest_settings',
  ),
];

/// Adaptive 3-breakpoint application shell wrapping the `go_router` shell.
///
/// - Mobile (`< 600dp`): bottom floating pill glass navigation bar.
/// - Tablet (`600–1023dp`): collapsible `76dp` navigation rail.
/// - Desktop (`>= 1024dp`): fixed `72dp` navigation rail.
class AdaptiveScaffold extends ConsumerStatefulWidget {
  const AdaptiveScaffold({
    super.key,
    required this.navigationShell,
    this.hideMobileBottomNav = false,
  });

  final StatefulNavigationShell navigationShell;
  final bool hideMobileBottomNav;

  @override
  ConsumerState<AdaptiveScaffold> createState() => _AdaptiveScaffoldState();
}

class _AdaptiveScaffoldState extends ConsumerState<AdaptiveScaffold> {
  bool _tabletRailExpanded = false;

  void _onSelect(int index) {
    final shell = widget.navigationShell;
    shell.goBranch(index, initialLocation: index == shell.currentIndex);
  }

  @override
  Widget build(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width;
    final appearance = ref.watch(appearanceProvider);
    final hasUpdate = ref.watch(hasAvailableUpdateProvider);
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final currentIndex = widget.navigationShell.currentIndex;
    final overlayStyle =
        isLight
            ? SystemUiOverlayStyle.dark.copyWith(
              statusBarColor: Colors.transparent,
              systemNavigationBarColor: Colors.transparent,
              statusBarIconBrightness: Brightness.dark,
              systemNavigationBarIconBrightness: Brightness.dark,
              statusBarBrightness: Brightness.light,
            )
            : SystemUiOverlayStyle.light.copyWith(
              statusBarColor: Colors.transparent,
              systemNavigationBarColor: Colors.transparent,
              statusBarIconBrightness: Brightness.light,
              systemNavigationBarIconBrightness: Brightness.light,
              statusBarBrightness: Brightness.dark,
            );

    if (width < DuskBreakpoints.tablet) {
      final isKeyboardOpen = MediaQuery.viewInsetsOf(context).bottom > 0;
      final hideNav = isKeyboardOpen || widget.hideMobileBottomNav;
      final mediaQuery = MediaQuery.of(context);
      // Keep shell MediaQuery.padding independent of route-level nav hiding so
      // offstage IndexedStack ListViews never receive a padding mutation in the
      // same frame as a branch switch (avoids Flutter RenderSliverPadding
      // relayout assertion). Immersive screens like ChatScreen read viewPadding.
      final adjustedPadding =
          isKeyboardOpen
              ? mediaQuery.padding
              : mediaQuery.padding.copyWith(
                bottom:
                    mediaQuery.padding.bottom +
                    DuskBreakpoints.mobileNavClearance,
              );

      return AnnotatedRegion<SystemUiOverlayStyle>(
        value: overlayStyle,
        child: Scaffold(
          backgroundColor: colors.surfaceCanvas,
          body: Stack(
            children: <Widget>[
              Positioned.fill(
                child: MediaQuery(
                  data: mediaQuery.copyWith(padding: adjustedPadding),
                  child: widget.navigationShell,
                ),
              ),
              if (!hideNav)
                Positioned(
                  left: DuskSpacing.space4,
                  right: DuskSpacing.space4,
                  bottom: DuskSpacing.space3,
                  child: SafeArea(
                    top: false,
                    child: Center(
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 420),
                        child: _MobileFloatingNavBar(
                          key: const Key('mobile_bottom_nav'),
                          currentIndex: currentIndex,
                          quality: appearance.glassQuality,
                          isLight: isLight,
                          hasUpdateBadge: hasUpdate,
                          onSelect: _onSelect,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      );
    }

    final isTablet = width < DuskBreakpoints.desktop;
    final minWidth =
        isTablet
            ? DuskBreakpoints.tabletRailWidth
            : DuskBreakpoints.desktopRailWidth;
    final extended = isTablet && _tabletRailExpanded;
    final activeForeground =
        isLight ? colors.brandPrimaryDeep : colors.brandPrimary;
    final indicatorColor = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated1,
    );

    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: overlayStyle,
      child: Scaffold(
        backgroundColor: colors.surfaceCanvas,
        body: Row(
          children: <Widget>[
            DecoratedBox(
              decoration: BoxDecoration(
                color: colors.surfaceBase,
                border: Border(right: BorderSide(color: colors.borderSubtle)),
              ),
              child: SafeArea(
                right: false,
                child: NavigationRail(
                  key: Key(isTablet ? 'tablet_nav_rail' : 'desktop_nav_rail'),
                  backgroundColor: colors.surfaceBase,
                  selectedIndex: currentIndex,
                  onDestinationSelected: _onSelect,
                  extended: extended,
                  minWidth: minWidth,
                  minExtendedWidth: 184,
                  labelType:
                      extended
                          ? NavigationRailLabelType.none
                          : NavigationRailLabelType.all,
                  indicatorColor: indicatorColor,
                  selectedIconTheme: IconThemeData(color: activeForeground),
                  unselectedIconTheme: IconThemeData(
                    color: colors.textSecondary,
                  ),
                  selectedLabelTextStyle: DuskTypography.caption(
                    activeForeground,
                  ),
                  unselectedLabelTextStyle: DuskTypography.caption(
                    colors.textSecondary,
                  ),
                  leading:
                      isTablet
                          ? Padding(
                            padding: const EdgeInsets.only(
                              top: DuskSpacing.space2,
                              bottom: DuskSpacing.space2,
                            ),
                            child: IconButton(
                              key: const Key('tablet_rail_toggle'),
                              tooltip: extended ? '收起导航' : '展开导航',
                              onPressed: () {
                                setState(() {
                                  _tabletRailExpanded = !_tabletRailExpanded;
                                });
                              },
                              icon: Icon(
                                extended ? Icons.menu_open : Icons.menu,
                                color: colors.textSecondary,
                              ),
                            ),
                          )
                          : const SizedBox(height: DuskSpacing.space3),
                  destinations: <NavigationRailDestination>[
                    for (var i = 0; i < _destinations.length; i++)
                      NavigationRailDestination(
                        icon: _NavIconWithBadge(
                          icon: _destinations[i].icon,
                          keyName: _destinations[i].keyName,
                          showBadge: i == 3 && hasUpdate,
                        ),
                        selectedIcon: _NavIconWithBadge(
                          icon: _destinations[i].selectedIcon,
                          keyName: _destinations[i].keyName,
                          showBadge: i == 3 && hasUpdate,
                        ),
                        label: Text(_destinations[i].label),
                      ),
                  ],
                ),
              ),
            ),
            Expanded(child: widget.navigationShell),
          ],
        ),
      ),
    );
  }
}

class _MobileFloatingNavBar extends StatelessWidget {
  const _MobileFloatingNavBar({
    super.key,
    required this.currentIndex,
    required this.quality,
    required this.isLight,
    required this.hasUpdateBadge,
    required this.onSelect,
  });

  final int currentIndex;
  final GlassQuality quality;
  final bool isLight;
  final bool hasUpdateBadge;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final activeForeground =
        isLight ? colors.brandPrimaryDeep : colors.brandPrimary;
    final activeFill = Color.alphaBlend(
      colors.brandTintSubtle,
      isLight ? colors.surfaceBase : colors.surfaceElevated2,
    );

    return DuskGlassSurface(
      tier: GlassTier.standard,
      quality: quality,
      isPill: true,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space2,
        vertical: DuskSpacing.space1,
      ),
      child: Row(
        children: <Widget>[
          for (var i = 0; i < _destinations.length; i++)
            Expanded(
              child: _MobileNavItem(
                spec: _destinations[i],
                selected: i == currentIndex,
                activeFill: activeFill,
                activeForeground: activeForeground,
                inactiveForeground: colors.textSecondary,
                showBadge: i == 3 && hasUpdateBadge,
                onTap: () => onSelect(i),
              ),
            ),
        ],
      ),
    );
  }
}

class _MobileNavItem extends StatelessWidget {
  const _MobileNavItem({
    required this.spec,
    required this.selected,
    required this.activeFill,
    required this.activeForeground,
    required this.inactiveForeground,
    required this.showBadge,
    required this.onTap,
  });

  final _NavDestinationSpec spec;
  final bool selected;
  final Color activeFill;
  final Color activeForeground;
  final Color inactiveForeground;
  final bool showBadge;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final fg = selected ? activeForeground : inactiveForeground;

    return Semantics(
      button: true,
      selected: selected,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 220),
        curve: Curves.easeOutCubic,
        decoration: ShapeDecoration(
          color: selected ? activeFill : Colors.transparent,
          shape: const StadiumBorder(),
        ),
        child: Material(
          color: Colors.transparent,
          shape: const StadiumBorder(),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            key: Key(spec.keyName),
            customBorder: const StadiumBorder(),
            onTap: onTap,
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                minHeight: DuskSpacing.minTouchTarget,
                minWidth: DuskSpacing.minTouchTarget,
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.space1,
                  vertical: DuskSpacing.space1,
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: <Widget>[
                    _NavIconWithBadge(
                      icon: selected ? spec.selectedIcon : spec.icon,
                      size: 20,
                      color: fg,
                      showBadge: showBadge,
                    ),
                    const SizedBox(height: 2),
                    Text(
                      spec.label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: DuskTypography.caption(fg),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _NavIconWithBadge extends StatelessWidget {
  const _NavIconWithBadge({
    required this.icon,
    this.keyName,
    this.size,
    this.color,
    this.showBadge = false,
  });

  final IconData icon;
  final String? keyName;
  final double? size;
  final Color? color;
  final bool showBadge;

  @override
  Widget build(BuildContext context) {
    final iconWidget = Icon(
      icon,
      key: keyName == null ? null : Key(keyName!),
      size: size,
      color: color,
    );
    if (!showBadge) return iconWidget;
    final colors = DuskThemeColors.of(context);
    return Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        iconWidget,
        Positioned(
          right: -3,
          top: -3,
          child: Container(
            key: const Key('nav_update_badge'),
            width: 8,
            height: 8,
            decoration: BoxDecoration(
              color: colors.semanticDanger,
              shape: BoxShape.circle,
            ),
          ),
        ),
      ],
    );
  }
}

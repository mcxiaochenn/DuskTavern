import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_background_canvas.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_tab_bar.dart';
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

const List<DuskTabDestination> _baseDestinations = <DuskTabDestination>[
  DuskTabDestination(
    label: '角色',
    icon: Icons.style_outlined,
    selectedIcon: Icons.style,
    keyName: 'nav_dest_gallery',
  ),
  DuskTabDestination(
    label: '对话',
    icon: Icons.chat_bubble_outline,
    selectedIcon: Icons.chat_bubble,
    keyName: 'nav_dest_chat',
  ),
  DuskTabDestination(
    label: '世界书',
    icon: Icons.menu_book_outlined,
    selectedIcon: Icons.menu_book,
    keyName: 'nav_dest_world_info',
  ),
  DuskTabDestination(
    label: '设置',
    icon: Icons.tune_outlined,
    selectedIcon: Icons.tune,
    keyName: 'nav_dest_settings',
  ),
];

/// Adaptive 3-breakpoint application shell wrapping the `go_router` shell.
///
/// - Mobile (`< 600dp`): bottom floating liquid-glass pill bar with drag scrubbing.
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

class _AdaptiveScaffoldState extends ConsumerState<AdaptiveScaffold>
    with SingleTickerProviderStateMixin {
  bool _tabletRailExpanded = false;
  late final AnimationController _tabTransitionController;
  int _lastIndex = 0;
  double _slideDirection = 1.0;

  @override
  void initState() {
    super.initState();
    _lastIndex = widget.navigationShell.currentIndex;
    _tabTransitionController = AnimationController(
      vsync: this,
      duration: DuskMotion.short,
      value: 1.0,
    );
  }

  @override
  void didUpdateWidget(covariant AdaptiveScaffold oldWidget) {
    super.didUpdateWidget(oldWidget);
    final nextIndex = widget.navigationShell.currentIndex;
    if (nextIndex != _lastIndex) {
      _slideDirection = nextIndex > _lastIndex ? 1.0 : -1.0;
      _lastIndex = nextIndex;
      final motion = ref.read(motionSettingsProvider);
      final disable = MediaQuery.maybeOf(context)?.disableAnimations ?? false;
      if (motion.level == MotionLevel.off || disable) {
        _tabTransitionController.value = 1.0;
      } else {
        _tabTransitionController.duration =
            motion.level == MotionLevel.reduced
                ? DuskMotion.reducedFade
                : DuskMotion.short;
        _tabTransitionController.forward(from: 0.0);
      }
    }
  }

  @override
  void dispose() {
    _tabTransitionController.dispose();
    super.dispose();
  }

  void _onSelect(int index) {
    final shell = widget.navigationShell;
    shell.goBranch(index, initialLocation: index == shell.currentIndex);
  }

  Widget _buildAnimatedShell(Widget child, MotionLevel motionLevel) {
    if (motionLevel == MotionLevel.off) {
      return child;
    }
    return AnimatedBuilder(
      animation: _tabTransitionController,
      builder: (context, inner) {
        final t = Curves.easeOutCubic.transform(_tabTransitionController.value);
        if (t >= 0.999) return inner!;
        final dx =
            motionLevel == MotionLevel.reduced
                ? 0.0
                : (1.0 - t) * 14.0 * _slideDirection;
        return Opacity(
          opacity: (0.72 + 0.28 * t).clamp(0.0, 1.0),
          child: Transform.translate(offset: Offset(dx, 0), child: inner),
        );
      },
      child: child,
    );
  }

  @override
  Widget build(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width;
    final appearance = ref.watch(appearanceProvider);
    final motion = ref.watch(motionSettingsProvider);
    final hasUpdate = ref.watch(hasAvailableUpdateProvider);
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final currentIndex = widget.navigationShell.currentIndex;
    final destinations = <DuskTabDestination>[
      for (var i = 0; i < _baseDestinations.length; i++)
        DuskTabDestination(
          label: _baseDestinations[i].label,
          icon: _baseDestinations[i].icon,
          selectedIcon: _baseDestinations[i].selectedIcon,
          keyName: _baseDestinations[i].keyName,
          showBadge: i == 3 && hasUpdate,
        ),
    ];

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
        child: DuskBackgroundCanvas(
          child: Scaffold(
            backgroundColor: Colors.transparent,
            body: Stack(
              children: <Widget>[
                Positioned.fill(
                  child: MediaQuery(
                    data: mediaQuery.copyWith(padding: adjustedPadding),
                    child: _buildAnimatedShell(
                      widget.navigationShell,
                      motion.level,
                    ),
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
                          child: DuskLiquidTabBar(
                            key: const Key('mobile_bottom_nav'),
                            destinations: destinations,
                            currentIndex: currentIndex,
                            quality: appearance.glassQuality,
                            isLight: isLight,
                            onSelect: _onSelect,
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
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
    final railBg =
        uiStyle.hasBackgroundImage
            ? uiStyle.resolveCardColor(colors.surfaceBase)
            : colors.surfaceBase;

    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: overlayStyle,
      child: DuskBackgroundCanvas(
        child: Scaffold(
          backgroundColor: Colors.transparent,
          body: Row(
            children: <Widget>[
              DecoratedBox(
                decoration: BoxDecoration(
                  color: railBg,
                  border: Border(right: BorderSide(color: colors.borderSubtle)),
                ),
                child: SafeArea(
                  right: false,
                  child: NavigationRail(
                    key: Key(isTablet ? 'tablet_nav_rail' : 'desktop_nav_rail'),
                    backgroundColor: Colors.transparent,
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
                      for (var i = 0; i < destinations.length; i++)
                        NavigationRailDestination(
                          icon: _RailIconWithBadge(
                            icon: destinations[i].icon,
                            keyName: destinations[i].keyName,
                            showBadge: destinations[i].showBadge,
                          ),
                          selectedIcon: _RailIconWithBadge(
                            icon: destinations[i].selectedIcon,
                            keyName: destinations[i].keyName,
                            showBadge: destinations[i].showBadge,
                          ),
                          label: Text(destinations[i].label),
                        ),
                    ],
                  ),
                ),
              ),
              Expanded(
                child: _buildAnimatedShell(
                  widget.navigationShell,
                  motion.level,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _RailIconWithBadge extends StatelessWidget {
  const _RailIconWithBadge({
    required this.icon,
    this.keyName,
    this.showBadge = false,
  });

  final IconData icon;
  final String? keyName;
  final bool showBadge;

  @override
  Widget build(BuildContext context) {
    final iconWidget = Icon(icon, key: keyName == null ? null : Key(keyName!));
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

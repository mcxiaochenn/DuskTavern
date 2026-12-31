import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_count_badge.dart';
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
    this.branchNavigatorKeys = const <GlobalKey<NavigatorState>>[],
    this.currentUriPath = AppRoutes.gallery,
    this.hideMobileBottomNav = false,
  });

  final StatefulNavigationShell navigationShell;
  final List<GlobalKey<NavigatorState>> branchNavigatorKeys;
  final String currentUriPath;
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
  DateTime? _lastBackPressAt;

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

  /// Shell-level back-navigation guard preventing accidental app exit on
  /// nested pages, cross-branch `context.go` routes, or non-home tabs.
  Future<void> _handleShellBack() async {
    final index = widget.navigationShell.currentIndex;

    // 1. Pop active branch's nested Navigator if it has back history.
    if (index >= 0 && index < widget.branchNavigatorKeys.length) {
      final nav = widget.branchNavigatorKeys[index].currentState;
      if (nav != null && nav.canPop()) {
        await nav.maybePop();
        return;
      }
    }

    // 2. If currently on a deep path whose stack was replaced by `context.go`,
    //    step back cleanly to the branch root instead of exiting the app.
    final path = widget.currentUriPath;
    if (path.startsWith('${AppRoutes.settings}/')) {
      if (mounted) context.go(AppRoutes.settings);
      return;
    }
    if (path.startsWith('${AppRoutes.chat}/')) {
      if (mounted) context.go(AppRoutes.chat);
      return;
    }
    if (path.startsWith('${AppRoutes.gallery}/')) {
      if (mounted) context.go(AppRoutes.gallery);
      return;
    }
    if (path.startsWith('${AppRoutes.worldInfo}/')) {
      if (mounted) context.go(AppRoutes.worldInfo);
      return;
    }

    // 3. On a non-home top-level tab root, return to Gallery (index 0).
    if (index != 0) {
      widget.navigationShell.goBranch(0);
      return;
    }

    // 4. On Gallery root, require a second back within 2s before exiting.
    final now = DateTime.now();
    if (_lastBackPressAt != null &&
        now.difference(_lastBackPressAt!) < const Duration(seconds: 2)) {
      await SystemNavigator.pop();
      return;
    }
    _lastBackPressAt = now;
    if (mounted) {
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          const SnackBar(
            duration: Duration(seconds: 2),
            content: Text('再返回一次退出暮光酒馆'),
          ),
        );
    }
  }

  Widget _buildAnimatedShell(Widget child, MotionLevel motionLevel) {
    // Always keep a constant widget tree shape (Opacity -> Transform.translate)
    // so the 4-branch IndexedStack is never unmounted/remounted on tab switch.
    return AnimatedBuilder(
      animation: _tabTransitionController,
      builder: (context, inner) {
        final t =
            motionLevel == MotionLevel.off
                ? 1.0
                : Curves.easeOutCubic.transform(_tabTransitionController.value);
        final dx =
            motionLevel != MotionLevel.full
                ? 0.0
                : (1.0 - t) * 14.0 * _slideDirection;
        return Opacity(
          opacity: (0.76 + 0.24 * t).clamp(0.0, 1.0),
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
    final unresolvedConflicts = ref.watch(unresolvedConflictCountProvider);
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
          badgeCount: i == 3 ? unresolvedConflicts : 0,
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

    final Widget scaffold;
    if (width < DuskBreakpoints.tablet) {
      final isKeyboardOpen = MediaQuery.viewInsetsOf(context).bottom > 0;
      final hideNav = isKeyboardOpen || widget.hideMobileBottomNav;
      final mediaQuery = MediaQuery.of(context);
      final adjustedPadding =
          hideNav
              ? mediaQuery.padding
              : mediaQuery.padding.copyWith(
                bottom:
                    mediaQuery.padding.bottom +
                    DuskBreakpoints.mobileNavClearance,
              );

      scaffold = Scaffold(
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
      );
    } else {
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

      scaffold = Scaffold(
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
                          badgeCount: destinations[i].badgeCount,
                        ),
                        selectedIcon: _RailIconWithBadge(
                          icon: destinations[i].selectedIcon,
                          keyName: destinations[i].keyName,
                          showBadge: destinations[i].showBadge,
                          badgeCount: destinations[i].badgeCount,
                        ),
                        label: Text(destinations[i].label),
                      ),
                  ],
                ),
              ),
            ),
            Expanded(
              child: _buildAnimatedShell(widget.navigationShell, motion.level),
            ),
          ],
        ),
      );
    }

    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) {
          _handleShellBack();
        }
      },
      child: AnnotatedRegion<SystemUiOverlayStyle>(
        value: overlayStyle,
        child: scaffold,
      ),
    );
  }
}

class _RailIconWithBadge extends StatelessWidget {
  const _RailIconWithBadge({
    required this.icon,
    this.keyName,
    this.showBadge = false,
    this.badgeCount = 0,
  });

  final IconData icon;
  final String? keyName;
  final bool showBadge;
  final int badgeCount;

  @override
  Widget build(BuildContext context) {
    final iconWidget = Icon(icon, key: keyName == null ? null : Key(keyName!));
    if (badgeCount <= 0 && !showBadge) return iconWidget;
    final colors = DuskThemeColors.of(context);
    // Pending conflicts and a new version can apply at the same time, so the
    // update dot moves to the left corner instead of being dropped.
    final dotOnLeft = badgeCount > 0;
    return Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        iconWidget,
        if (badgeCount > 0)
          Positioned(
            right: -8,
            top: -6,
            child: DuskCountBadge(
              key: const Key('nav_conflict_badge'),
              count: badgeCount,
            ),
          ),
        if (showBadge)
          Positioned(
            left: dotOnLeft ? -3 : null,
            right: dotOnLeft ? null : -3,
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

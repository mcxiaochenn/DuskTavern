import 'package:dusk_tavern/core/providers/appearance/motion_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Descriptor for a single action entry inside [DuskPopupMenuButton].
@immutable
class DuskMenuItem<T> {
  const DuskMenuItem({
    required this.value,
    required this.label,
    required this.icon,
    this.isDanger = false,
    this.dividerBefore = false,
    this.itemKey,
  });

  final T value;
  final String label;
  final IconData icon;
  final bool isDanger;
  final bool dividerBefore;
  final Key? itemKey;
}

/// Anchored Dusklight Glass floating popover menu that replaces raw Material
/// [PopupMenuButton] menus and prevents unwanted soft-keyboard focus rebound
/// when dismissed by tapping the barrier.
Future<T?> showDuskGlassMenu<T>({
  required BuildContext context,
  required Rect anchorRect,
  required List<DuskMenuItem<T>> items,
  GlassQuality? quality,
  Duration? transitionDuration,
  Key? menuKey,
}) async {
  if (items.isEmpty) {
    return null;
  }

  // Unfocus any previously focused TextField *before* pushing the popup route
  // so Flutter's underlying FocusScope never restores IME focus on dismiss.
  FocusManager.instance.primaryFocus?.unfocus();

  final navigator = Navigator.of(context, rootNavigator: false);
  final resolvedDuration = transitionDuration ?? DuskMotion.short;

  final result = await navigator.push<T>(
    _DuskGlassMenuRoute<T>(
      anchorRect: anchorRect,
      items: items,
      quality: quality,
      duration: resolvedDuration,
      barrierLabel: MaterialLocalizations.of(context).modalBarrierDismissLabel,
      menuKey: menuKey,
    ),
  );

  // Guard against any late focus restoration after dismissing by barrier tap.
  if (result == null) {
    FocusManager.instance.primaryFocus?.unfocus();
  }

  return result;
}

/// Dusklight Glass popup menu trigger button.
///
/// Honors active glass quality (frosted / liquid / lowOverhead), renders
/// leading semantic icons, anchors cleanly beneath the trigger without
/// overlapping top bar titles, and prevents keyboard focus rebound on dismiss.
class DuskPopupMenuButton<T> extends ConsumerWidget {
  const DuskPopupMenuButton({
    super.key,
    required this.items,
    required this.onSelected,
    this.tooltip,
    this.icon,
    this.child,
    this.enabled = true,
    this.quality,
    this.menuKey,
    this.onOpened,
    this.onCanceled,
  }) : assert(
         icon != null || child != null,
         'Either icon or child must be provided.',
       );

  final List<DuskMenuItem<T>> items;
  final ValueChanged<T> onSelected;
  final String? tooltip;
  final Widget? icon;
  final Widget? child;
  final bool enabled;
  final GlassQuality? quality;
  final Key? menuKey;
  final VoidCallback? onOpened;
  final VoidCallback? onCanceled;

  Future<void> _openMenu(BuildContext context, WidgetRef ref) async {
    if (!enabled || items.isEmpty) {
      return;
    }

    FocusManager.instance.primaryFocus?.unfocus();
    onOpened?.call();

    final renderBox = context.findRenderObject() as RenderBox?;
    final overlayBox =
        Overlay.maybeOf(context)?.context.findRenderObject() as RenderBox?;
    if (renderBox == null || !renderBox.hasSize) {
      return;
    }

    final topLeft =
        overlayBox != null
            ? renderBox.localToGlobal(Offset.zero, ancestor: overlayBox)
            : renderBox.localToGlobal(Offset.zero);
    final anchorRect = topLeft & renderBox.size;

    final motion = ref.read(motionSettingsProvider);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final duration =
        disableAnimations || motion.level == MotionLevel.off
            ? Duration.zero
            : motion.level == MotionLevel.reduced
            ? DuskMotion.reducedFade
            : DuskMotion.short;

    final selected = await showDuskGlassMenu<T>(
      context: context,
      anchorRect: anchorRect,
      items: items,
      quality: quality,
      transitionDuration: duration,
      menuKey: menuKey,
    );

    if (selected != null) {
      onSelected(selected);
    } else {
      onCanceled?.call();
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final trigger =
        child != null
            ? Material(
              type: MaterialType.transparency,
              shape: const StadiumBorder(),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                customBorder: const StadiumBorder(),
                onTap: enabled ? () => _openMenu(context, ref) : null,
                child: child,
              ),
            )
            : IconButton(
              tooltip: tooltip,
              constraints: const BoxConstraints(
                minWidth: DuskSpacing.minTouchTarget,
                minHeight: DuskSpacing.minTouchTarget,
              ),
              onPressed: enabled ? () => _openMenu(context, ref) : null,
              icon: icon!,
            );

    if (child != null && tooltip != null && tooltip!.isNotEmpty) {
      return Tooltip(message: tooltip!, child: trigger);
    }
    return trigger;
  }
}

class _DuskGlassMenuRoute<T> extends PopupRoute<T> {
  _DuskGlassMenuRoute({
    required this.anchorRect,
    required this.items,
    required this.duration,
    required this.barrierLabel,
    this.quality,
    this.menuKey,
  });

  final Rect anchorRect;
  final List<DuskMenuItem<T>> items;
  final Duration duration;
  final GlassQuality? quality;
  final Key? menuKey;

  @override
  final String barrierLabel;

  @override
  Color? get barrierColor => Colors.transparent;

  @override
  bool get barrierDismissible => true;

  @override
  Duration get transitionDuration => duration;

  @override
  Duration get reverseTransitionDuration =>
      duration == Duration.zero ? Duration.zero : DuskMotion.reducedFade;

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) {
    final media = MediaQuery.of(context);
    final screenSize = media.size;
    final padding = media.padding;
    final openBelow =
        anchorRect.bottom + 8 + 180 <= screenSize.height - padding.bottom;
    final alignRight = anchorRect.center.dx >= screenSize.width * 0.5;
    final alignment = Alignment(
      alignRight ? 1.0 : -1.0,
      openBelow ? -1.0 : 1.0,
    );

    final curved = CurvedAnimation(
      parent: animation,
      curve: DuskMotion.decelerate,
      reverseCurve: Curves.easeIn,
    );

    return FocusScope(
      canRequestFocus: false,
      child: MediaQuery.removePadding(
        context: context,
        removeTop: true,
        removeBottom: true,
        removeLeft: true,
        removeRight: true,
        child: CustomSingleChildLayout(
          delegate: _DuskMenuPositionDelegate(
            anchorRect: anchorRect,
            safePadding: padding,
          ),
          child: FadeTransition(
            opacity: curved,
            child: ScaleTransition(
              scale: Tween<double>(begin: 0.92, end: 1.0).animate(curved),
              alignment: alignment,
              child: _DuskGlassMenuPanel<T>(
                menuKey: menuKey,
                items: items,
                quality: quality,
                onSelect: (value) => Navigator.of(context).pop<T>(value),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _DuskMenuPositionDelegate extends SingleChildLayoutDelegate {
  const _DuskMenuPositionDelegate({
    required this.anchorRect,
    required this.safePadding,
  });

  final Rect anchorRect;
  final EdgeInsets safePadding;

  static const double _edgeMargin = 12.0;
  static const double _anchorGap = 8.0;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final maxW = (constraints.maxWidth - _edgeMargin * 2).clamp(160.0, 260.0);
    final maxH = (constraints.maxHeight -
            safePadding.top -
            safePadding.bottom -
            _edgeMargin * 2)
        .clamp(120.0, 480.0);
    return BoxConstraints(minWidth: 176.0, maxWidth: maxW, maxHeight: maxH);
  }

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    final minX = safePadding.left + _edgeMargin;
    final maxX = (size.width -
            safePadding.right -
            _edgeMargin -
            childSize.width)
        .clamp(minX, size.width);

    // Prefer right-aligned to the trigger button when trigger is on right half.
    final preferRight = anchorRect.center.dx >= size.width * 0.5;
    final rawX =
        preferRight ? anchorRect.right - childSize.width : anchorRect.left;
    final dx = rawX.clamp(minX, maxX);

    final minY = safePadding.top + _edgeMargin;
    final maxY = (size.height -
            safePadding.bottom -
            _edgeMargin -
            childSize.height)
        .clamp(minY, size.height);

    final belowY = anchorRect.bottom + _anchorGap;
    final aboveY = anchorRect.top - _anchorGap - childSize.height;
    final double dy;
    if (belowY + childSize.height <=
        size.height - safePadding.bottom - _edgeMargin) {
      dy = belowY;
    } else if (aboveY >= minY) {
      dy = aboveY;
    } else {
      dy = belowY.clamp(minY, maxY);
    }

    return Offset(dx, dy);
  }

  @override
  bool shouldRelayout(_DuskMenuPositionDelegate oldDelegate) {
    return anchorRect != oldDelegate.anchorRect ||
        safePadding != oldDelegate.safePadding;
  }
}

class _DuskGlassMenuPanel<T> extends StatelessWidget {
  const _DuskGlassMenuPanel({
    required this.items,
    required this.onSelect,
    this.quality,
    this.menuKey,
  });

  final List<DuskMenuItem<T>> items;
  final ValueChanged<T> onSelect;
  final GlassQuality? quality;
  final Key? menuKey;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);

    return DuskGlassSurface(
      key: menuKey ?? const Key('dusk_glass_popup_menu'),
      tier: GlassTier.heavy,
      quality: quality,
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space2),
      child: IntrinsicWidth(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            for (var i = 0; i < items.length; i++) ...<Widget>[
              if (items[i].dividerBefore && i > 0)
                Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space3,
                    vertical: DuskSpacing.space1,
                  ),
                  child: Divider(height: 1, color: colors.borderSubtle),
                ),
              _DuskGlassMenuTile<T>(
                item: items[i],
                onTap: () => onSelect(items[i].value),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _DuskGlassMenuTile<T> extends StatelessWidget {
  const _DuskGlassMenuTile({required this.item, required this.onTap});

  final DuskMenuItem<T> item;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final fg = item.isDanger ? colors.semanticDanger : colors.textPrimary;
    final iconFg = item.isDanger ? colors.semanticDanger : colors.textSecondary;

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: DuskSpacing.space2),
      child: Material(
        type: MaterialType.transparency,
        shape: DuskRadius.squircle(DuskRadius.sm),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          key: item.itemKey,
          customBorder: DuskRadius.squircle(DuskRadius.sm),
          hoverColor:
              item.isDanger
                  ? colors.semanticDangerTint
                  : colors.brandTintSubtle,
          highlightColor:
              item.isDanger
                  ? colors.semanticDangerTint
                  : colors.brandTintSubtle,
          onTap: onTap,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: DuskSpacing.minTouchTarget,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space3,
                vertical: DuskSpacing.space2,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Icon(item.icon, size: 18, color: iconFg),
                  const SizedBox(width: DuskSpacing.space3),
                  Flexible(
                    child: Text(
                      item.label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: DuskTypography.bodyCompact(
                        fg,
                      ).copyWith(fontWeight: FontWeight.w500),
                    ),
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

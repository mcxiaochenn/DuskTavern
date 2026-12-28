import 'dart:io';
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Full-bleed wallpaper canvas rendered behind the app shell when a local or
/// API-cached background image is active.
///
/// Uses a single [RepaintBoundary] + static [ImageFiltered] (never a per-item
/// `BackdropFilter`) so scrolling lists stay locked at high refresh rates.
class DuskBackgroundCanvas extends ConsumerWidget {
  const DuskBackgroundCanvas({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final bg = ref.watch(backgroundSettingsProvider);
    final glass = ref.watch(glassSettingsProvider);
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;

    final imagePath = bg.activeImagePath;
    if (!bg.hasActiveImage || imagePath == null) {
      return ColoredBox(color: colors.surfaceCanvas, child: child);
    }

    final file = File(imagePath);
    if (!file.existsSync()) {
      return ColoredBox(color: colors.surfaceCanvas, child: child);
    }

    final effectiveBlur =
        disableAnimations || glass.quality == GlassQuality.lowOverhead
            ? 0.0
            : bg.blurSigma;

    Widget imageLayer = Image.file(
      file,
      key: ValueKey<String>(imagePath),
      fit: BoxFit.cover,
      width: double.infinity,
      height: double.infinity,
      filterQuality: FilterQuality.medium,
      errorBuilder: (_, _, _) => ColoredBox(color: colors.surfaceCanvas),
    );

    if (effectiveBlur > 0.1) {
      imageLayer = ImageFiltered(
        imageFilter: ImageFilter.blur(
          sigmaX: effectiveBlur,
          sigmaY: effectiveBlur,
          tileMode: TileMode.clamp,
        ),
        child: imageLayer,
      );
    }

    final overlayBase =
        isLight ? colors.surfaceCanvas : const Color(0xFF000000);

    return Stack(
      fit: StackFit.expand,
      children: <Widget>[
        RepaintBoundary(
          child: Stack(
            fit: StackFit.expand,
            children: <Widget>[
              ColoredBox(color: colors.surfaceCanvas),
              imageLayer,
              if (bg.overlayOpacity > 0.001)
                ColoredBox(
                  color: overlayBase.withValues(alpha: bg.overlayOpacity),
                ),
            ],
          ),
        ),
        child,
      ],
    );
  }
}

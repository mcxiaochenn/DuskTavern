import 'dart:io';
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Full-bleed wallpaper canvas mounted once at the root of [MaterialApp.builder],
/// underneath the entire navigation stack so route transitions never cause
/// wallpaper rebuilds or flicker.
///
/// Caches its [FileImage] instance and enables `gaplessPlayback: true` to keep
/// frames seamless across rebuilds, theme updates, and wallpaper swaps.
class DuskBackgroundCanvas extends ConsumerStatefulWidget {
  const DuskBackgroundCanvas({super.key, required this.child});

  final Widget child;

  @override
  ConsumerState<DuskBackgroundCanvas> createState() =>
      _DuskBackgroundCanvasState();
}

class _DuskBackgroundCanvasState extends ConsumerState<DuskBackgroundCanvas> {
  String? _cachedPath;
  FileImage? _cachedProvider;
  bool _cachedExists = false;

  FileImage? _resolveProvider(String? path) {
    if (path == null || path.isEmpty) {
      _cachedPath = null;
      _cachedProvider = null;
      _cachedExists = false;
      return null;
    }
    if (path == _cachedPath) {
      return _cachedExists ? _cachedProvider : null;
    }
    _cachedPath = path;
    final file = File(path);
    _cachedExists = file.existsSync();
    _cachedProvider = _cachedExists ? FileImage(file) : null;
    return _cachedProvider;
  }

  @override
  Widget build(BuildContext context) {
    final bg = ref.watch(backgroundSettingsProvider);
    final glass = ref.watch(glassSettingsProvider);
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;

    final provider =
        bg.hasActiveImage ? _resolveProvider(bg.activeImagePath) : null;
    if (provider == null) {
      return ColoredBox(color: colors.surfaceCanvas, child: widget.child);
    }

    final effectiveBlur =
        disableAnimations || glass.quality == GlassQuality.lowOverhead
            ? 0.0
            : bg.blurSigma;

    Widget imageLayer = Image(
      image: provider,
      fit: BoxFit.cover,
      width: double.infinity,
      height: double.infinity,
      gaplessPlayback: true,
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
        widget.child,
      ],
    );
  }
}

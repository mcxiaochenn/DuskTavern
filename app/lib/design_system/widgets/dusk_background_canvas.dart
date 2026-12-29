import 'dart:io';
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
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
    final downloadState = ref.watch(wallpaperDownloadStateProvider);
    final progressOverlay = _WallpaperDownloadProgressOverlay(
      state: downloadState,
    );

    if (provider == null) {
      if (!downloadState.isDownloading) {
        return ColoredBox(color: colors.surfaceCanvas, child: widget.child);
      }
      return Stack(
        fit: StackFit.expand,
        children: <Widget>[
          ColoredBox(color: colors.surfaceCanvas, child: widget.child),
          progressOverlay,
        ],
      );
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
              // Subtle top-edge gradient scrim protecting status bar, page headers,
              // subtitles, and hero metadata from losing contrast on busy wallpapers.
              DecoratedBox(
                key: const Key('wallpaper_top_scrim'),
                decoration: BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    stops: const <double>[0.0, 0.14, 0.30],
                    colors: <Color>[
                      overlayBase.withValues(alpha: isLight ? 0.56 : 0.50),
                      overlayBase.withValues(alpha: isLight ? 0.24 : 0.20),
                      overlayBase.withValues(alpha: 0.0),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
        widget.child,
        progressOverlay,
      ],
    );
  }
}

class _WallpaperDownloadProgressOverlay extends StatelessWidget {
  const _WallpaperDownloadProgressOverlay({required this.state});

  final WallpaperDownloadState state;

  @override
  Widget build(BuildContext context) {
    if (!state.isDownloading) {
      return const SizedBox.shrink();
    }
    final colors = DuskThemeColors.of(context);
    final topInset = MediaQuery.paddingOf(context).top;
    final progress = state.progress;
    final percentLabel =
        progress != null ? ' ${(progress * 100).round()}%' : '';

    return Positioned(
      top: topInset + DuskSpacing.space2,
      left: DuskSpacing.space4,
      right: DuskSpacing.space4,
      child: IgnorePointer(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 320),
            child: DecoratedBox(
              key: const Key('wallpaper_download_progress_overlay'),
              decoration: ShapeDecoration(
                color: colors.surfaceElevated1.withValues(alpha: 0.90),
                shape: DuskRadius.squircle(
                  DuskRadius.md,
                  side: BorderSide(color: colors.borderStrong),
                ),
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.space3,
                  vertical: DuskSpacing.space2,
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: <Widget>[
                        Text(
                          '${state.label ?? '正在获取新壁纸…'}$percentLabel',
                          style: DuskTypography.caption(colors.textPrimary),
                        ),
                        Icon(
                          Icons.downloading_rounded,
                          size: 14,
                          color: colors.brandPrimary,
                        ),
                      ],
                    ),
                    const SizedBox(height: 6),
                    ClipRRect(
                      borderRadius: BorderRadius.circular(999),
                      child: LinearProgressIndicator(
                        key: const Key('wallpaper_download_progress_bar'),
                        value: progress,
                        minHeight: 3.5,
                        backgroundColor: colors.surfaceElevated3,
                        valueColor: AlwaysStoppedAnimation<Color>(
                          colors.brandPrimary,
                        ),
                      ),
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

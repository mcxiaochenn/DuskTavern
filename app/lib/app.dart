import 'dart:async';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/backup_storage_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/font_loader_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/motion/dusk_page_transitions.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_background_canvas.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dynamic_color/dynamic_color.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Root application widget wired with hot-switchable Mochi / MD3 design system,
/// Monet dynamic color presets, wallpaper canvas, tunable liquid/frosted glass
/// scope, typography scaling, and `go_router`.
class DuskTavernApp extends ConsumerStatefulWidget {
  const DuskTavernApp({super.key});

  @override
  ConsumerState<DuskTavernApp> createState() => _DuskTavernAppState();
}

class _DuskTavernAppState extends ConsumerState<DuskTavernApp> {
  Timer? _startupBackupTimer;
  Timer? _startupUpdateTimer;
  Timer? _startupSyncTimer;
  bool _startupTasksScheduled = false;

  bool get _isRuntimeApp =>
      !kIsWeb && !Platform.environment.containsKey('FLUTTER_TEST');

  @override
  void initState() {
    super.initState();
    // Schedule best-effort cold-start wallpaper prefetch without relying on
    // MediaQuery above MaterialApp (read physical view size directly).
    if (_isRuntimeApp) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        final physicalSize = View.maybeOf(context)?.physicalSize;
        final preferPortrait =
            physicalSize != null && !physicalSize.isEmpty
                ? physicalSize.height >= physicalSize.width
                : defaultPreferPortraitWallpaper;
        unawaited(
          ref
              .read(backgroundSettingsProvider.notifier)
              .onAppColdStart(preferPortrait: preferPortrait)
              .catchError((_) {}),
        );
        final status = ref.read(coreStatusProvider);
        if (status case AsyncData(:final value) when value.initialized) {
          _scheduleCoreReadyTasks();
        }
      });
    }
  }

  void _scheduleCoreReadyTasks() {
    if (_startupTasksScheduled || !mounted) return;
    _startupTasksScheduled = true;

    // Reload any user/system custom font into Flutter's in-memory FontLoader.
    unawaited(
      ref
          .read(fontActivationProvider.notifier)
          .restorePersistedFontIfNeeded()
          .catchError((_) {}),
    );

    if (!_isRuntimeApp) return;

    _startupBackupTimer = Timer(const Duration(seconds: 30), () {
      if (!mounted) return;
      unawaited(
        ref
            .read(backupStorageRepositoryProvider)
            .runAutoBackupIfDue()
            .then((_) {})
            .catchError((_) {}),
      );
    });
    _startupUpdateTimer = Timer(const Duration(seconds: 4), () {
      if (!mounted) return;
      unawaited(
        ref
            .read(updateCheckProvider.notifier)
            .checkNow(force: false)
            .then((_) {})
            .catchError((_) {}),
      );
    });
    _startupSyncTimer = Timer(const Duration(seconds: 6), () {
      if (!mounted) return;
      unawaited(
        ref
            .read(syncControllerProvider.notifier)
            .triggerStartupSync()
            .catchError((_) {}),
      );
    });
  }

  @override
  void dispose() {
    _startupBackupTimer?.cancel();
    _startupUpdateTimer?.cancel();
    _startupSyncTimer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // Trigger idempotent Rust core initialization at startup regardless of
    // which route is opened first (see docs/ARCHITECTURE.md §4.1), and fire
    // core-dependent boot tasks as soon as initialization finishes.
    ref.listen<AsyncValue<CoreStatus>>(coreStatusProvider, (_, next) {
      if (next case AsyncData(:final value) when value.initialized) {
        _scheduleCoreReadyTasks();
      }
    });
    final themeSettings = ref.watch(themeSettingsProvider);
    final backgroundSettings = ref.watch(backgroundSettingsProvider);
    final glassSettings = ref.watch(glassSettingsProvider);
    if (glassSettings.style == GlassStyle.liquid) {
      // Pre-warm shader / record silent fallback diagnostic on startup.
      ref.listen<AsyncValue<LiquidGlassBackendState>>(
        liquidGlassBackendProvider,
        (_, _) {},
      );
    }
    final typoSettings = ref.watch(typographySettingsProvider);
    final motionSettings = ref.watch(motionSettingsProvider);
    final router = ref.watch(appRouterProvider);
    final transitionsTheme = buildDuskPageTransitionsTheme(
      motionSettings.backGesture,
      motionSettings.swipeZone,
      motionSettings.level,
      uiStyle: themeSettings.uiStyle,
    );
    final globalFont =
        typoSettings.fontScope == FontScope.global
            ? typoSettings.fontFamilyOverride
            : null;
    final hasBgImage = backgroundSettings.hasActiveImage;

    return DynamicColorBuilder(
      builder: (lightDynamic, darkDynamic) {
        final DuskThemeColors? lightColors;
        final DuskThemeColors? darkColors;

        switch (themeSettings.source) {
          case DuskColorSource.dusklight:
            if (themeSettings.monetVariant == DynamicSchemeVariant.tonalSpot &&
                themeSettings.contrastLevel == MonetContrastLevel.standard) {
              lightColors = null;
              darkColors = null;
            } else {
              lightColors = DuskPalette.fromSeed(
                kDuskSeedPresets.first.color,
                Brightness.light,
                variant: themeSettings.monetVariant,
                contrastLevel: themeSettings.contrastLevel,
              );
              darkColors = DuskPalette.fromSeed(
                kDuskSeedPresets.first.color,
                Brightness.dark,
                variant: themeSettings.monetVariant,
                contrastLevel: themeSettings.contrastLevel,
              );
            }
          case DuskColorSource.dynamicSystem:
            lightColors =
                lightDynamic != null
                    ? DuskPalette.fromSeed(
                      lightDynamic.primary,
                      Brightness.light,
                      variant: themeSettings.monetVariant,
                      contrastLevel: themeSettings.contrastLevel,
                    )
                    : null;
            darkColors =
                darkDynamic != null
                    ? DuskPalette.fromSeed(
                      darkDynamic.primary,
                      Brightness.dark,
                      variant: themeSettings.monetVariant,
                      contrastLevel: themeSettings.contrastLevel,
                    )
                    : null;
          case DuskColorSource.custom:
            lightColors = DuskPalette.fromSeed(
              themeSettings.customSeed,
              Brightness.light,
              variant: themeSettings.monetVariant,
              contrastLevel: themeSettings.contrastLevel,
            );
            darkColors = DuskPalette.fromSeed(
              themeSettings.customSeed,
              Brightness.dark,
              variant: themeSettings.monetVariant,
              contrastLevel: themeSettings.contrastLevel,
            );
          case DuskColorSource.wallpaper:
            final wallpaperSeed =
                backgroundSettings.extractedSeedColor ??
                themeSettings.customSeed;
            lightColors = DuskPalette.fromSeed(
              wallpaperSeed,
              Brightness.light,
              variant: themeSettings.monetVariant,
              contrastLevel: themeSettings.contrastLevel,
            );
            darkColors = DuskPalette.fromSeed(
              wallpaperSeed,
              Brightness.dark,
              variant: themeSettings.monetVariant,
              contrastLevel: themeSettings.contrastLevel,
            );
        }

        return DuskGlassScope(
          settings: glassSettings,
          child: MaterialApp.router(
            title: 'DuskTavern',
            debugShowCheckedModeBanner: false,
            scrollBehavior: DuskScrollBehavior(uiStyle: themeSettings.uiStyle),
            theme: DuskTheme.light(
              colors: lightColors,
              fontFamily: globalFont,
              pageTransitionsTheme: transitionsTheme,
              uiStyle: themeSettings.uiStyle,
              cardOpacity: backgroundSettings.cardOpacity,
              hasBackgroundImage: hasBgImage,
            ),
            darkTheme: DuskTheme.dark(
              colors: darkColors,
              fontFamily: globalFont,
              pageTransitionsTheme: transitionsTheme,
              uiStyle: themeSettings.uiStyle,
              cardOpacity: backgroundSettings.cardOpacity,
              hasBackgroundImage: hasBgImage,
            ),
            themeMode: themeSettings.mode,
            routerConfig: router,
            builder: (context, child) {
              final mq = MediaQuery.of(context);
              final isLight = Theme.of(context).brightness == Brightness.light;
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
              final scaled = mq.copyWith(
                textScaler: TextScaler.linear(
                  mq.textScaler.scale(1.0) * typoSettings.uiTextScale,
                ),
              );
              return AnnotatedRegion<SystemUiOverlayStyle>(
                value: overlayStyle,
                child: MediaQuery(
                  data: scaled,
                  child: DuskBackgroundCanvas(
                    child: child ?? const SizedBox.shrink(),
                  ),
                ),
              );
            },
          ),
        );
      },
    );
  }
}

/// Legacy compatibility helper ensuring appearance facade imports stay clean.
final legacyAppearanceBridgeProvider = Provider<AppearanceState>((ref) {
  return ref.watch(appearanceProvider);
});

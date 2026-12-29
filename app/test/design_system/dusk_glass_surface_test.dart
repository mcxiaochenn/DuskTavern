import 'dart:math' as math;
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

double _linearize(double c) {
  return c <= 0.04045
      ? c / 12.92
      : math.pow((c + 0.055) / 1.055, 2.4).toDouble();
}

double _relativeLuminance(Color color) {
  return 0.2126 * _linearize(color.r) +
      0.7152 * _linearize(color.g) +
      0.0722 * _linearize(color.b);
}

double _contrastRatio(Color fg, Color bg) {
  final l1 = _relativeLuminance(fg);
  final l2 = _relativeLuminance(bg);
  final lighter = math.max(l1, l2);
  final darker = math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

void _expectAaContrast(Color fg, Color bg, String label) {
  final ratio = _contrastRatio(fg, bg);
  expect(
    ratio,
    greaterThanOrEqualTo(4.5),
    reason: '$label contrast is ${ratio.toStringAsFixed(2)}:1 (< 4.5:1)',
  );
}

Widget _wrap({
  required Widget child,
  ThemeData? theme,
  Color? surfaceBackground,
  bool disableAnimations = false,
}) {
  return MaterialApp(
    theme: theme ?? DuskTheme.dark(),
    home: MediaQuery(
      data: MediaQueryData(disableAnimations: disableAnimations),
      child: Scaffold(
        backgroundColor: surfaceBackground,
        body: Center(child: child),
      ),
    ),
  );
}

void main() {
  group('DuskGlassSurface blur and saturation matrix', () {
    test('matches DESIGN_SYSTEM.md §5.1 / §5.2 sigma values', () {
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.none, GlassQuality.full),
        0,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.subtle, GlassQuality.full),
        8,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.standard, GlassQuality.full),
        14,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.heavy, GlassQuality.full),
        20,
      );

      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.none, GlassQuality.balanced),
        0,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.subtle, GlassQuality.balanced),
        6,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(
          GlassTier.standard,
          GlassQuality.balanced,
        ),
        9,
      );
      expect(
        DuskGlassSurface.blurSigmaFor(GlassTier.heavy, GlassQuality.balanced),
        12,
      );

      for (final tier in GlassTier.values) {
        expect(
          DuskGlassSurface.blurSigmaFor(tier, GlassQuality.lowOverhead),
          0,
        );
        expect(
          DuskGlassSurface.imageFilterFor(tier, GlassQuality.lowOverhead),
          isNull,
        );
      }
    });

    test('saturationBoostMatrix matches Rec. 709 at s=1.15', () {
      const s = 1.15;
      const invS = 1.0 - s;
      const r = 0.2126 * invS;
      const g = 0.7152 * invS;
      const b = 0.0722 * invS;
      const expected = <double>[
        r + s,
        g,
        b,
        0,
        0,
        r,
        g + s,
        b,
        0,
        0,
        r,
        g,
        b + s,
        0,
        0,
        0,
        0,
        0,
        1,
        0,
      ];

      final actual = DuskGlassSurface.saturationBoostMatrix;
      expect(actual.length, 20);
      for (var i = 0; i < 20; i++) {
        expect(actual[i], closeTo(expected[i], 1e-5));
      }
    });
  });

  group('DuskGlassSurface widget rendering', () {
    testWidgets('full composes saturation matrix over sigma=14 blur', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          child: const DuskGlassSurface(
            tier: GlassTier.standard,
            quality: GlassQuality.full,
            child: Text('glass'),
          ),
        ),
      );

      final surfaceFinder = find.byType(DuskGlassSurface);
      expect(
        find.descendant(
          of: surfaceFinder,
          matching: find.byType(RepaintBoundary),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(of: surfaceFinder, matching: find.byType(ClipPath)),
        findsOneWidget,
      );
      final backdropFinder = find.descendant(
        of: surfaceFinder,
        matching: find.byType(BackdropFilter),
      );
      expect(backdropFinder, findsOneWidget);

      final filter = tester.widget<BackdropFilter>(backdropFinder).filter;
      final expectedFilter = ImageFilter.compose(
        outer: const ColorFilter.matrix(DuskGlassSurface.saturationBoostMatrix),
        inner: ImageFilter.blur(sigmaX: 14, sigmaY: 14),
      );
      expect(filter, equals(expectedFilter));
    });

    testWidgets('balanced uses plain ImageFilter.blur without saturation', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          child: const DuskGlassSurface(
            tier: GlassTier.standard,
            quality: GlassQuality.balanced,
            child: Text('balanced'),
          ),
        ),
      );

      final backdropFinder = find.byType(BackdropFilter);
      expect(backdropFinder, findsOneWidget);
      final filter = tester.widget<BackdropFilter>(backdropFinder).filter;
      expect(filter, equals(ImageFilter.blur(sigmaX: 9, sigmaY: 9)));
    });

    testWidgets('lowOverhead skips BackdropFilter node completely', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          child: const DuskGlassSurface(
            tier: GlassTier.heavy,
            quality: GlassQuality.lowOverhead,
            child: Text('solid'),
          ),
        ),
      );

      expect(find.byType(BackdropFilter), findsNothing);
      final surfaceFinder = find.byType(DuskGlassSurface);
      expect(
        find.descendant(
          of: surfaceFinder,
          matching: find.byType(RepaintBoundary),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(of: surfaceFinder, matching: find.byType(ClipPath)),
        findsOneWidget,
      );
    });

    testWidgets('GlassTier.none skips BackdropFilter even in full mode', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          child: const DuskGlassSurface(
            tier: GlassTier.none,
            quality: GlassQuality.full,
            child: Text('bubble'),
          ),
        ),
      );

      expect(find.byType(BackdropFilter), findsNothing);
    });

    testWidgets('disableAnimations auto-degrades full to skip BackdropFilter', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          disableAnimations: true,
          child: const DuskGlassSurface(
            tier: GlassTier.standard,
            quality: GlassQuality.full,
            child: Text('reduced'),
          ),
        ),
      );

      expect(find.byType(BackdropFilter), findsNothing);
    });

    testWidgets('light theme lowOverhead renders pill without BackdropFilter', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(
          theme: DuskTheme.light(),
          child: const DuskGlassSurface(
            tier: GlassTier.standard,
            quality: GlassQuality.lowOverhead,
            isPill: true,
            padding: EdgeInsets.all(DuskSpacing.space3),
            child: Text('pill'),
          ),
        ),
      );

      expect(find.byType(BackdropFilter), findsNothing);
      expect(find.byType(DuskLiquidGlassBox), findsNothing);
      expect(find.text('pill'), findsOneWidget);
    });

    test(
      'liquidGlassSettingsFor maps unified translucency & iOS optical bounds',
      () {
        final clear = DuskGlassSurface.liquidGlassSettingsFor(
          tintColor: const Color(0xFFFFFFFF),
          opacity: 1.0,
          refraction: 0.55,
          isLight: true,
        );
        expect(clear.glassColor.a, closeTo(0.08, 1e-4));
        expect(clear.blur, closeTo(1.5, 1e-4));
        expect(clear.thickness, closeTo(12.6, 1e-4));
        expect(clear.refractiveIndex, closeTo(1.198, 1e-3));
        expect(clear.chromaticAberration, closeTo(0.044, 1e-3));

        final defaultIos = DuskGlassSurface.liquidGlassSettingsFor(
          tintColor: const Color(0xFFFFFFFF),
          opacity: GlassSettings.defaultOpacity,
          refraction: GlassSettings.defaultRefraction,
          isLight: true,
        );
        expect(defaultIos.blur, closeTo(3.6, 1e-4));
        expect(defaultIos.glassColor.a, greaterThan(clear.glassColor.a));

        final dense = DuskGlassSurface.liquidGlassSettingsFor(
          tintColor: const Color(0xFF000000),
          opacity: 0.0,
          refraction: 0.0,
          isLight: false,
        );
        expect(dense.glassColor.a, closeTo(0.48, 1e-4));
        expect(dense.blur, closeTo(12.0, 1e-4));
        expect(dense.refractiveIndex, closeTo(1.0, 1e-4));
        expect(dense.chromaticAberration, closeTo(0.0, 1e-4));

        final balancedLiquid = DuskGlassSurface.liquidGlassSettingsFor(
          tintColor: const Color(0xFF000000),
          opacity: 0.0,
          refraction: 0.55,
          isLight: false,
          quality: GlassQuality.balanced,
        );
        expect(balancedLiquid.blur, closeTo(9.0, 1e-4));

        final lens = DuskGlassSurface.liquidLensSettingsFor(
          refraction: GlassSettings.defaultRefraction,
          isLight: false,
        );
        expect(lens.blur, closeTo(0.0, 1e-6));
        expect(lens.refractiveIndex, greaterThan(1.3));
        expect(lens.chromaticAberration, greaterThan(0.15));
        expect(lens.lightIntensity, greaterThanOrEqualTo(0.85));

        final lensHalf = DuskGlassSurface.liquidLensSettingsFor(
          refraction: GlassSettings.defaultRefraction,
          isLight: false,
          visibility: 0.5,
        );
        expect(lensHalf.blur, closeTo(0.0, 1e-6));
        expect(lensHalf.thickness, closeTo(lens.thickness * 0.5, 1e-4));
        expect(lensHalf.refractiveIndex, greaterThan(1.0));
        expect(lensHalf.refractiveIndex, lessThan(lens.refractiveIndex));

        final lensZero = DuskGlassSurface.liquidLensSettingsFor(
          refraction: GlassSettings.defaultRefraction,
          isLight: false,
          visibility: 0.0,
        );
        expect(lensZero.blur, closeTo(0.0, 1e-6));
        expect(lensZero.thickness, closeTo(0.0, 1e-4));
        expect(lensZero.refractiveIndex, closeTo(1.0, 1e-4));
        expect(lensZero.chromaticAberration, closeTo(0.0, 1e-4));
      },
    );

    testWidgets(
      'liquid style uses DuskLiquidGlassBox in full/balanced and skips it in lowOverhead',
      (tester) async {
        await tester.pumpWidget(
          _wrap(
            child: const DuskGlassSurface(
              tier: GlassTier.standard,
              quality: GlassQuality.full,
              styleOverride: GlassStyle.liquid,
              isPill: true,
              child: Text('liquid-full'),
            ),
          ),
        );
        final fullBox = tester.widget<DuskLiquidGlassBox>(
          find.byType(DuskLiquidGlassBox),
        );
        expect(fullBox.fake, isFalse);
        expect(fullBox.isPill, isTrue);
        expect(find.text('liquid-full'), findsOneWidget);

        await tester.pumpWidget(
          _wrap(
            child: const DuskGlassSurface(
              tier: GlassTier.standard,
              quality: GlassQuality.balanced,
              styleOverride: GlassStyle.liquid,
              isPill: true,
              child: Text('liquid-balanced'),
            ),
          ),
        );
        final balancedBox = tester.widget<DuskLiquidGlassBox>(
          find.byType(DuskLiquidGlassBox),
        );
        expect(balancedBox.fake, isTrue);
        expect(find.byType(BackdropFilter), findsOneWidget);

        await tester.pumpWidget(
          _wrap(
            child: const DuskGlassSurface(
              tier: GlassTier.standard,
              quality: GlassQuality.lowOverhead,
              styleOverride: GlassStyle.liquid,
              isPill: true,
              child: Text('liquid-low'),
            ),
          ),
        );
        expect(find.byType(DuskLiquidGlassBox), findsNothing);
        expect(find.byType(BackdropFilter), findsNothing);
      },
    );
  });

  group('WCAG 2.1 AA contrast verification', () {
    test('dark theme meets §2.4 baseline & opaque ColorScheme contracts', () {
      final theme = DuskTheme.dark();
      final c = theme.extension<DuskThemeColors>()!;
      final scheme = theme.colorScheme;

      _expectAaContrast(c.textPrimary, c.surfaceElevated3, 'dark primary/e3');
      _expectAaContrast(
        c.textSecondary,
        c.surfaceElevated3,
        'dark secondary/e3',
      );
      _expectAaContrast(c.textMuted, c.surfaceElevated3, 'dark muted/e3');
      _expectAaContrast(c.textOnPrimary, c.brandPrimary, 'dark onPrimary');
      _expectAaContrast(c.semanticDanger, c.surfaceElevated3, 'dark danger/e3');

      expect(scheme.primaryContainer.a, 1.0);
      expect(scheme.errorContainer.a, 1.0);
      _expectAaContrast(
        scheme.onPrimaryContainer,
        scheme.primaryContainer,
        'dark primaryContainer',
      );
      _expectAaContrast(
        scheme.onErrorContainer,
        scheme.errorContainer,
        'dark errorContainer',
      );
    });

    test('light theme meets §2.4 baseline & opaque ColorScheme contracts', () {
      final theme = DuskTheme.light();
      final c = theme.extension<DuskThemeColors>()!;
      final scheme = theme.colorScheme;

      _expectAaContrast(c.textPrimary, c.surfaceElevated3, 'light primary/e3');
      _expectAaContrast(
        c.textSecondary,
        c.surfaceElevated3,
        'light secondary/e3',
      );
      _expectAaContrast(c.textMuted, c.surfaceElevated3, 'light muted/e3');
      _expectAaContrast(c.textOnPrimary, c.brandPrimary, 'light onPrimary');
      _expectAaContrast(
        c.textOnPrimary,
        c.brandPrimaryHover,
        'light onPrimaryHover',
      );
      _expectAaContrast(
        c.brandSecondary,
        c.surfaceElevated1,
        'light secondary/e1',
      );

      _expectAaContrast(c.semanticSuccess, c.surfaceBase, 'light success/base');
      _expectAaContrast(c.semanticWarning, c.surfaceBase, 'light warning/base');
      _expectAaContrast(c.semanticDanger, c.surfaceBase, 'light danger/base');
      _expectAaContrast(c.semanticInfo, c.surfaceBase, 'light info/base');

      _expectAaContrast(
        c.semanticSuccess,
        Color.alphaBlend(c.semanticSuccessTint, c.surfaceBase),
        'light success/tint',
      );
      _expectAaContrast(
        c.semanticWarning,
        Color.alphaBlend(c.semanticWarningTint, c.surfaceBase),
        'light warning/tint',
      );
      _expectAaContrast(
        c.semanticDanger,
        Color.alphaBlend(c.semanticDangerTint, c.surfaceBase),
        'light danger/tint',
      );
      _expectAaContrast(
        c.semanticInfo,
        Color.alphaBlend(c.semanticInfoTint, c.surfaceBase),
        'light info/tint',
      );

      expect(scheme.primaryContainer.a, 1.0);
      expect(scheme.errorContainer.a, 1.0);
      _expectAaContrast(
        scheme.onPrimaryContainer,
        scheme.primaryContainer,
        'light primaryContainer',
      );
      _expectAaContrast(
        scheme.onErrorContainer,
        scheme.errorContainer,
        'light errorContainer',
      );
    });

    testWidgets(
      'DuskPillButton variants meet AA contrast on all 5 official surfaces',
      (tester) async {
        final themes = <(String, ThemeData)>[
          ('dark', DuskTheme.dark()),
          ('light', DuskTheme.light()),
        ];

        for (final (themeName, theme) in themes) {
          final c = theme.extension<DuskThemeColors>()!;
          final surfaces = <(String, Color)>[
            ('canvas', c.surfaceCanvas),
            ('base', c.surfaceBase),
            ('elevated1', c.surfaceElevated1),
            ('elevated2', c.surfaceElevated2),
            ('elevated3', c.surfaceElevated3),
          ];

          for (final (surfaceName, surfaceColor) in surfaces) {
            for (final variant in DuskPillButtonVariant.values) {
              await tester.pumpWidget(
                _wrap(
                  theme: theme,
                  surfaceBackground: surfaceColor,
                  child: DuskPillButton(
                    label: 'Action',
                    variant: variant,
                    onPressed: () {},
                  ),
                ),
              );

              final material = tester.widget<Material>(
                find.descendant(
                  of: find.byType(DuskPillButton),
                  matching: find.byType(Material),
                ),
              );
              final label = tester.widget<Text>(find.text('Action'));
              final bg = Color.alphaBlend(material.color!, surfaceColor);
              final fg = label.style!.color!;
              _expectAaContrast(
                fg,
                bg,
                '$themeName ${variant.name} on $surfaceName',
              );
            }
          }
        }
      },
    );

    testWidgets(
      'DuskPillButton loading and disabled states preserve AA contrast',
      (tester) async {
        final themes = <(String, ThemeData)>[
          ('dark', DuskTheme.dark()),
          ('light', DuskTheme.light()),
        ];

        for (final (themeName, theme) in themes) {
          for (final variant in DuskPillButtonVariant.values) {
            await tester.pumpWidget(
              _wrap(
                theme: theme,
                child: DuskPillButton(
                  label: 'Action',
                  variant: variant,
                  isLoading: true,
                  onPressed: () {},
                ),
              ),
            );
            final loadMat = tester.widget<Material>(
              find.descendant(
                of: find.byType(DuskPillButton),
                matching: find.byType(Material),
              ),
            );
            final loadLabel = tester.widget<Text>(find.text('Action'));
            final spinner = tester.widget<CircularProgressIndicator>(
              find.byType(CircularProgressIndicator),
            );
            expect(
              find.descendant(
                of: find.byType(DuskPillButton),
                matching: find.byType(Opacity),
              ),
              findsNothing,
            );
            _expectAaContrast(
              loadLabel.style!.color!,
              loadMat.color!,
              '$themeName loading ${variant.name} label',
            );
            _expectAaContrast(
              spinner.color!,
              loadMat.color!,
              '$themeName loading ${variant.name} spinner',
            );

            await tester.pumpWidget(
              _wrap(
                theme: theme,
                child: DuskPillButton(
                  label: 'Action',
                  variant: variant,
                  onPressed: null,
                ),
              ),
            );
            final disMat = tester.widget<Material>(
              find.descendant(
                of: find.byType(DuskPillButton),
                matching: find.byType(Material),
              ),
            );
            final disLabel = tester.widget<Text>(find.text('Action'));
            _expectAaContrast(
              disLabel.style!.color!,
              disMat.color!,
              '$themeName disabled ${variant.name} label',
            );
          }
        }
      },
    );
  });

  group('DuskRadius, SquircleCard, and DuskPillButton', () {
    test('squircle applies 2.3x ContinuousRectangleBorder factor', () {
      final shape = DuskRadius.squircle(DuskRadius.md);
      expect(
        shape.borderRadius,
        BorderRadius.circular(DuskRadius.md * DuskRadius.squircleFactor),
      );
    });

    testWidgets('SquircleCard clips child, draws foreground border, and taps', (
      tester,
    ) async {
      await tester.pumpWidget(
        _wrap(child: const SquircleCard(child: Text('static-card'))),
      );
      final staticCard = find.byType(SquircleCard);
      expect(find.byType(BackdropFilter), findsNothing);
      final staticClip = find.descendant(
        of: staticCard,
        matching: find.byType(ClipPath),
      );
      expect(staticClip, findsOneWidget);
      final clipper = tester.widget<ClipPath>(staticClip).clipper;
      expect(clipper, isA<ShapeBorderClipper>());
      expect(
        (clipper as ShapeBorderClipper).shape,
        DuskRadius.squircle(DuskRadius.md),
      );

      final borderBox = tester.widget<DecoratedBox>(
        find.descendant(of: staticCard, matching: find.byType(DecoratedBox)),
      );
      expect(borderBox.position, DecorationPosition.foreground);

      var tapped = false;
      await tester.pumpWidget(
        _wrap(
          child: SquircleCard(
            onTap: () => tapped = true,
            child: const Text('card'),
          ),
        ),
      );
      await tester.tap(find.text('card'));
      expect(tapped, isTrue);
    });

    testWidgets('DuskPillButton enforces 44dp min height and loading state', (
      tester,
    ) async {
      var clicks = 0;
      await tester.pumpWidget(
        _wrap(
          child: DuskPillButton(
            label: 'Send',
            icon: Icons.send,
            onPressed: () => clicks++,
          ),
        ),
      );

      final size = tester.getSize(find.byType(DuskPillButton));
      expect(size.height, greaterThanOrEqualTo(DuskSpacing.minTouchTarget));
      expect(find.byType(BackdropFilter), findsNothing);

      await tester.tap(find.text('Send'));
      expect(clicks, 1);

      await tester.pumpWidget(
        _wrap(
          child: DuskPillButton(
            label: 'Sending',
            isLoading: true,
            onPressed: () => clicks++,
          ),
        ),
      );
      await tester.tap(find.text('Sending'));
      expect(clicks, 1);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
    });
  });
}

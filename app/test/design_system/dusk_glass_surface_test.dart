import 'dart:ui';

import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

Widget _wrap({
  required Widget child,
  ThemeData? theme,
  bool disableAnimations = false,
}) {
  return MaterialApp(
    theme: theme ?? DuskTheme.dark(),
    home: MediaQuery(
      data: MediaQueryData(disableAnimations: disableAnimations),
      child: Scaffold(body: Center(child: child)),
    ),
  );
}

void main() {
  group('DuskGlassSurface blur matrix', () {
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
  });

  group('DuskGlassSurface widget rendering', () {
    testWidgets('full renders RepaintBoundary, ClipPath, and BackdropFilter', (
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
      expect(filter, isNot(equals(ImageFilter.blur(sigmaX: 14, sigmaY: 14))));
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
      expect(find.text('pill'), findsOneWidget);
    });
  });

  group('DuskThemeColors WCAG baseline tokens', () {
    test('dark theme matches finalized WCAG AA tokens', () {
      final colors = DuskTheme.dark().extension<DuskThemeColors>()!;
      expect(colors.brandPrimary, const Color(0xFF13C097));
      expect(colors.textSecondary, const Color(0xFFA4BEB5));
      expect(colors.textMuted, const Color(0xFF85A097));
      expect(colors.textOnPrimary, const Color(0xFF041510));
    });

    test('light theme matches finalized WCAG AA tokens', () {
      final colors = DuskTheme.light().extension<DuskThemeColors>()!;
      expect(colors.brandPrimary, const Color(0xFF007E58));
      expect(colors.brandPrimaryHover, const Color(0xFF00724F));
      expect(colors.brandPrimaryDeep, const Color(0xFF00694B));
      expect(colors.brandSecondary, const Color(0xFF147B5E));
      expect(colors.textMuted, const Color(0xFF516961));
      expect(colors.semanticSuccess, const Color(0xFF046C4B));
      expect(colors.semanticWarning, const Color(0xFFA14A07));
      expect(colors.semanticDanger, const Color(0xFFC81E1E));
      expect(colors.semanticInfo, const Color(0xFF0369A1));
    });
  });

  group('DuskRadius, SquircleCard, and DuskPillButton', () {
    test('squircle applies 2.3x ContinuousRectangleBorder factor', () {
      final shape = DuskRadius.squircle(DuskRadius.md);
      expect(
        shape.borderRadius,
        BorderRadius.circular(DuskRadius.md * DuskRadius.squircleFactor),
      );
    });

    testWidgets('SquircleCard contains no BackdropFilter and handles tap', (
      tester,
    ) async {
      var tapped = false;
      await tester.pumpWidget(
        _wrap(
          child: SquircleCard(
            onTap: () => tapped = true,
            child: const Text('card'),
          ),
        ),
      );

      expect(find.byType(BackdropFilter), findsNothing);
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

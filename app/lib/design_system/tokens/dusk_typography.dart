import 'package:flutter/material.dart';

/// Typography scale tokens from `docs/DESIGN_SYSTEM.md` §4.
abstract final class DuskTypography {
  static const String monoFontFamily = 'SFMono-Regular';
  static const List<String> monoFontFallback = <String>[
    'JetBrains Mono',
    'Cascadia Code',
    'Roboto Mono',
    'monospace',
  ];

  static TextStyle display(Color color) {
    return TextStyle(
      fontSize: 24,
      height: 32 / 24,
      fontWeight: FontWeight.w600,
      color: color,
    );
  }

  static TextStyle title(Color color) {
    return TextStyle(
      fontSize: 18,
      height: 26 / 18,
      fontWeight: FontWeight.w600,
      color: color,
    );
  }

  static TextStyle subtitle(Color color) {
    return TextStyle(
      fontSize: 15,
      height: 22 / 15,
      fontWeight: FontWeight.w600,
      color: color,
    );
  }

  static TextStyle body(Color color) {
    return TextStyle(
      fontSize: 15,
      height: 24 / 15,
      fontWeight: FontWeight.w400,
      color: color,
    );
  }

  static TextStyle bodyCompact(Color color) {
    return TextStyle(
      fontSize: 14,
      height: 20 / 14,
      fontWeight: FontWeight.w400,
      color: color,
    );
  }

  static TextStyle caption(Color color) {
    return TextStyle(
      fontSize: 12,
      height: 16 / 12,
      fontWeight: FontWeight.w500,
      color: color,
    );
  }

  static TextStyle mono(Color color) {
    return TextStyle(
      fontSize: 13,
      height: 20 / 13,
      fontWeight: FontWeight.w400,
      fontFamily: monoFontFamily,
      fontFamilyFallback: monoFontFallback,
      fontFeatures: const <FontFeature>[FontFeature.tabularFigures()],
      color: color,
    );
  }

  static TextTheme buildTextTheme({
    required Color primary,
    required Color secondary,
    required Color muted,
  }) {
    final displayStyle = display(primary);
    final titleStyle = title(primary);
    final subtitleStyle = subtitle(primary);
    final bodyStyle = body(primary);
    final compactStyle = bodyCompact(secondary);
    final captionStyle = caption(muted);

    return TextTheme(
      displaySmall: displayStyle,
      headlineMedium: displayStyle,
      titleLarge: titleStyle,
      titleMedium: subtitleStyle,
      bodyLarge: bodyStyle,
      bodyMedium: compactStyle,
      bodySmall: captionStyle,
      labelLarge: subtitleStyle,
      labelMedium: captionStyle,
      labelSmall: captionStyle,
    );
  }
}

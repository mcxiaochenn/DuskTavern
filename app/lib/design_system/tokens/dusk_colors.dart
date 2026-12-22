import 'package:flutter/painting.dart';

/// Dark theme palette tokens from `docs/DESIGN_SYSTEM.md` §2.1, §2.3, §5.
abstract final class DuskDarkColors {
  static const brandPrimary = Color(0xFF13C097);
  static const brandPrimaryHover = Color(0xFF1ED4A9);
  static const brandPrimaryDeep = Color(0xFF0E9474);
  static const brandSecondary = Color(0xFF5AD6BC);
  static const brandTintSubtle = Color.fromRGBO(19, 192, 151, 0.14);

  static const surfaceCanvas = Color(0xFF050B08);
  static const surfaceBase = Color(0xFF0A1410);
  static const surfaceElevated1 = Color(0xFF101E19);
  static const surfaceElevated2 = Color(0xFF162922);
  static const surfaceElevated3 = Color(0xFF1E362D);

  static const glassFill = Color.fromRGBO(16, 30, 25, 0.68);
  static const glassFillHeavy = Color.fromRGBO(10, 20, 16, 0.78);
  static const glassFillLowOverhead = Color.fromRGBO(14, 27, 22, 0.94);
  static const glassTopHighlight = Color.fromRGBO(210, 255, 244, 0.14);
  static const glassShadow = Color.fromRGBO(0, 0, 0, 0.36);

  static const borderSubtle = Color.fromRGBO(165, 214, 198, 0.10);
  static const borderStrong = Color.fromRGBO(165, 214, 198, 0.22);

  static const textPrimary = Color(0xFFEAF6F1);
  static const textSecondary = Color(0xFFA4BEB5);
  static const textMuted = Color(0xFF85A097);
  static const textOnPrimary = Color(0xFF041510);

  static const semanticSuccess = Color(0xFF34D399);
  static const semanticSuccessTint = Color.fromRGBO(52, 211, 153, 0.14);
  static const semanticWarning = Color(0xFFFBBF24);
  static const semanticWarningTint = Color.fromRGBO(251, 191, 36, 0.14);
  static const semanticDanger = Color(0xFFF87171);
  static const semanticDangerTint = Color.fromRGBO(248, 113, 113, 0.15);
  static const semanticInfo = Color(0xFF38BDF8);
  static const semanticInfoTint = Color.fromRGBO(56, 189, 248, 0.14);
}

/// Light theme palette tokens from `docs/DESIGN_SYSTEM.md` §2.2, §2.3, §5.
abstract final class DuskLightColors {
  static const brandPrimary = Color(0xFF007E58);
  static const brandPrimaryHover = Color(0xFF00724F);
  static const brandPrimaryDeep = Color(0xFF00694B);
  static const brandSecondary = Color(0xFF147B5E);
  static const brandTintSubtle = Color.fromRGBO(0, 126, 88, 0.10);

  static const surfaceCanvas = Color(0xFFEAF5F0);
  static const surfaceBase = Color(0xFFF2FAF6);
  static const surfaceElevated1 = Color(0xFFFFFFFF);
  static const surfaceElevated2 = Color(0xFFE1F0E9);
  static const surfaceElevated3 = Color(0xFFD5E9E0);

  static const glassFill = Color.fromRGBO(242, 250, 246, 0.72);
  static const glassFillHeavy = Color.fromRGBO(255, 255, 255, 0.82);
  static const glassFillLowOverhead = Color.fromRGBO(246, 252, 249, 0.95);
  static const glassTopHighlight = Color.fromRGBO(255, 255, 255, 0.85);
  static const glassShadow = Color.fromRGBO(5, 28, 20, 0.08);

  static const borderSubtle = Color.fromRGBO(11, 20, 17, 0.08);
  static const borderStrong = Color.fromRGBO(11, 20, 17, 0.16);

  static const textPrimary = Color(0xFF0B1411);
  static const textSecondary = Color(0xFF3D564E);
  static const textMuted = Color(0xFF516961);
  static const textOnPrimary = Color(0xFFFFFFFF);

  static const semanticSuccess = Color(0xFF046C4B);
  static const semanticSuccessTint = Color.fromRGBO(4, 108, 75, 0.10);
  static const semanticWarning = Color(0xFFA14A07);
  static const semanticWarningTint = Color.fromRGBO(161, 74, 7, 0.10);
  static const semanticDanger = Color(0xFFC81E1E);
  static const semanticDangerTint = Color.fromRGBO(200, 30, 30, 0.10);
  static const semanticInfo = Color(0xFF0369A1);
  static const semanticInfoTint = Color.fromRGBO(3, 105, 161, 0.10);
}

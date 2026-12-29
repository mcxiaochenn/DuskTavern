import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/fonts.dart' as rust_fonts;
import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const int kMaxImportFontBytes =
    40 * 1024 * 1024; // 40 MB (matches Rust MAX_FONT_BYTES)

/// Gateway wrapping Rust font APIs (overridable in widget tests).
abstract class FontRepository {
  Future<List<rust_fonts.FontFaceDto>> listSystemFonts();
  Future<List<rust_fonts.FontFaceDto>> listUserFonts();
  Future<rust_fonts.FontFaceDto> importFont({
    required Uint8List bytes,
    required String fileName,
  });
  Future<bool> deleteUserFont(String id);
  Future<Uint8List> getFontBytes(String id);
}

class RustFontRepository implements FontRepository {
  @override
  Future<List<rust_fonts.FontFaceDto>> listSystemFonts() =>
      rust_fonts.listSystemFonts();

  @override
  Future<List<rust_fonts.FontFaceDto>> listUserFonts() =>
      rust_fonts.listUserFonts();

  @override
  Future<rust_fonts.FontFaceDto> importFont({
    required Uint8List bytes,
    required String fileName,
  }) => rust_fonts.importFont(bytes: bytes, fileName: fileName);

  @override
  Future<bool> deleteUserFont(String id) => rust_fonts.deleteUserFont(id: id);

  @override
  Future<Uint8List> getFontBytes(String id) => rust_fonts.getFontBytes(id: id);
}

final fontRepositoryProvider = Provider<FontRepository>(
  (ref) => RustFontRepository(),
);

final systemFontsProvider = FutureProvider<List<rust_fonts.FontFaceDto>>((ref) {
  return ref.watch(fontRepositoryProvider).listSystemFonts();
});

class UserFontsNotifier extends AsyncNotifier<List<rust_fonts.FontFaceDto>> {
  @override
  Future<List<rust_fonts.FontFaceDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    return ref.watch(fontRepositoryProvider).listUserFonts();
  }

  Future<rust_fonts.FontFaceDto?> pickAndImportFont() async {
    final result = await FilePicker.platform.pickFiles(
      type: FileType.custom,
      allowedExtensions: const <String>['ttf', 'otf', 'ttc'],
      withData: false,
    );
    if (!ref.mounted || result == null || result.files.isEmpty) {
      return null;
    }
    final file = result.files.first;
    Uint8List? bytes;
    if (file.path != null && file.path!.isNotEmpty) {
      final diskFile = File(file.path!);
      final length = await diskFile.length();
      if (length > kMaxImportFontBytes) {
        throw ArgumentError('字体文件过大，请选择不超过 40 MB 的字体文件。');
      }
      bytes = await diskFile.readAsBytes();
    } else if (file.bytes != null) {
      if (file.bytes!.length > kMaxImportFontBytes) {
        throw ArgumentError('字体文件过大，请选择不超过 40 MB 的字体文件。');
      }
      bytes = file.bytes;
    }
    if (!ref.mounted || bytes == null || bytes.isEmpty) {
      return null;
    }
    final imported = await ref
        .read(fontRepositoryProvider)
        .importFont(bytes: bytes, fileName: file.name);
    if (!ref.mounted) {
      return imported;
    }
    ref.invalidateSelf();
    await future;
    return imported;
  }

  Future<void> deleteFont(String id) async {
    await ref.read(fontRepositoryProvider).deleteUserFont(id);
    if (!ref.mounted) {
      return;
    }
    final typo = ref.read(typographySettingsProvider);
    if (typo.fontId == id) {
      await ref
          .read(typographySettingsProvider.notifier)
          .update(typo.copyWith(clearFontId: true, clearFontFamily: true));
    }
    if (!ref.mounted) {
      return;
    }
    ref.invalidateSelf();
    await future;
  }
}

final userFontsProvider =
    AsyncNotifierProvider<UserFontsNotifier, List<rust_fonts.FontFaceDto>>(
      UserFontsNotifier.new,
    );

/// Loads font bytes via Flutter [FontLoader] and returns the registered family name.
class FontActivationNotifier extends Notifier<Set<String>> {
  @override
  Set<String> build() => <String>{};

  static String familyNameForId(String fontId) {
    final safeHash = fontId.replaceAll(RegExp(r'[^a-zA-Z0-9_]'), '_');
    return 'DuskFont_$safeHash';
  }

  Future<String> _ensureRegistered(String fontId) async {
    final familyName = familyNameForId(fontId);
    if (!state.contains(familyName)) {
      final bytes = await ref.read(fontRepositoryProvider).getFontBytes(fontId);
      final loader = FontLoader(familyName)
        ..addFont(Future<ByteData>.value(ByteData.sublistView(bytes)));
      await loader.load();
      if (!ref.mounted) {
        return familyName;
      }
      state = <String>{...state, familyName};
    }
    return familyName;
  }

  Future<String> loadAndActivate(rust_fonts.FontFaceDto face) async {
    final familyName = await _ensureRegistered(face.id);
    if (!ref.mounted) {
      return familyName;
    }
    final typo = ref.read(typographySettingsProvider);
    await ref
        .read(typographySettingsProvider.notifier)
        .update(typo.copyWith(fontId: face.id, fontFamilyOverride: familyName));
    return familyName;
  }

  /// Reloads the persisted custom/system font into Flutter's in-memory [FontLoader]
  /// on cold start once the native Rust core is initialized.
  Future<void> restorePersistedFontIfNeeded() async {
    final typo = ref.read(typographySettingsProvider);
    final fontId = typo.fontId;
    if (fontId == null || fontId.trim().isEmpty) {
      return;
    }
    final expectedFamily = familyNameForId(fontId);
    if (state.contains(expectedFamily)) {
      return;
    }
    try {
      await ref.read(coreStatusProvider.future);
      if (!ref.mounted) return;
      final loadedFamily = await _ensureRegistered(fontId);
      if (!ref.mounted) return;
      final latestTypo = ref.read(typographySettingsProvider);
      if (latestTypo.fontId == fontId &&
          latestTypo.fontFamilyOverride != loadedFamily) {
        await ref
            .read(typographySettingsProvider.notifier)
            .update(latestTypo.copyWith(fontFamilyOverride: loadedFamily));
      }
    } catch (err) {
      logSilentDiagnostic(
        ref,
        category: 'appearance',
        action: 'restore_font_fallback',
        detail: '冷启动重新加载已选字体失败（$err），已回退系统默认字体',
        outcome: 'fallback',
      );
    }
  }

  Future<void> clearToSystemDefault() async {
    final typo = ref.read(typographySettingsProvider);
    await ref
        .read(typographySettingsProvider.notifier)
        .update(typo.copyWith(clearFontId: true, clearFontFamily: true));
  }
}

final fontActivationProvider =
    NotifierProvider<FontActivationNotifier, Set<String>>(
      FontActivationNotifier.new,
    );

import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/src/rust/api/fonts.dart' as rust_fonts;
import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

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
  Future<List<rust_fonts.FontFaceDto>> build() {
    return ref.watch(fontRepositoryProvider).listUserFonts();
  }

  Future<rust_fonts.FontFaceDto?> pickAndImportFont() async {
    final result = await FilePicker.platform.pickFiles(
      type: FileType.custom,
      allowedExtensions: const <String>['ttf', 'otf', 'ttc'],
      withData: true,
    );
    if (result == null || result.files.isEmpty) {
      return null;
    }
    final file = result.files.first;
    Uint8List? bytes = file.bytes;
    if (bytes == null && file.path != null) {
      bytes = await File(file.path!).readAsBytes();
    }
    if (bytes == null || bytes.isEmpty) {
      return null;
    }
    final imported = await ref
        .read(fontRepositoryProvider)
        .importFont(bytes: bytes, fileName: file.name);
    ref.invalidateSelf();
    await future;
    return imported;
  }

  Future<void> deleteFont(String id) async {
    await ref.read(fontRepositoryProvider).deleteUserFont(id);
    final typo = ref.read(typographySettingsProvider);
    if (typo.fontId == id) {
      await ref
          .read(typographySettingsProvider.notifier)
          .update(typo.copyWith(clearFontId: true, clearFontFamily: true));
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

  Future<String> loadAndActivate(rust_fonts.FontFaceDto face) async {
    final safeHash = face.id.replaceAll(RegExp(r'[^a-zA-Z0-9_]'), '_');
    final familyName = 'DuskFont_$safeHash';
    if (!state.contains(familyName)) {
      final bytes = await ref
          .read(fontRepositoryProvider)
          .getFontBytes(face.id);
      final loader = FontLoader(familyName)
        ..addFont(Future<ByteData>.value(ByteData.sublistView(bytes)));
      await loader.load();
      state = <String>{...state, familyName};
    }
    final typo = ref.read(typographySettingsProvider);
    await ref
        .read(typographySettingsProvider.notifier)
        .update(typo.copyWith(fontId: face.id, fontFamilyOverride: familyName));
    return familyName;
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

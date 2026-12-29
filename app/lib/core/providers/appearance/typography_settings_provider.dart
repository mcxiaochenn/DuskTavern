import 'dart:convert';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kTypographySettingsKey = 'appearance.typography_v2';

enum ChatLayoutStyle { bubble, flat }

enum ChatWidth { narrow, standard, wide }

enum FontScope { global, chatOnly }

@immutable
class TypographySettings {
  const TypographySettings({
    this.fontId,
    this.fontFamilyOverride,
    this.fontScope = FontScope.chatOnly,
    this.chatFontSize = 15.0,
    this.uiTextScale = 1.0,
    this.lineHeight = 1.6,
    this.paragraphSpacing = 8.0,
    this.letterSpacing = 0.0,
    this.layout = ChatLayoutStyle.bubble,
    this.width = ChatWidth.standard,
    this.showAvatars = true,
    this.showTokenBadges = true,
    this.narrationColor,
    this.actionColor,
    this.speechColor,
    this.thoughtColor,
  });

  final String? fontId;
  final String? fontFamilyOverride;
  final FontScope fontScope;
  final double chatFontSize;
  final double uiTextScale;
  final double lineHeight;
  final double paragraphSpacing;
  final double letterSpacing;
  final ChatLayoutStyle layout;
  final ChatWidth width;
  final bool showAvatars;
  final bool showTokenBadges;
  final Color? narrationColor;
  final Color? actionColor;
  final Color? speechColor;
  final Color? thoughtColor;

  double get maxReadingWidthDp => switch (width) {
    ChatWidth.narrow => 560.0,
    ChatWidth.standard => 760.0,
    ChatWidth.wide => 960.0,
  };

  TypographySettings copyWith({
    String? fontId,
    bool clearFontId = false,
    String? fontFamilyOverride,
    bool clearFontFamily = false,
    FontScope? fontScope,
    double? chatFontSize,
    double? uiTextScale,
    double? lineHeight,
    double? paragraphSpacing,
    double? letterSpacing,
    ChatLayoutStyle? layout,
    ChatWidth? width,
    bool? showAvatars,
    bool? showTokenBadges,
    Color? narrationColor,
    bool clearNarrationColor = false,
    Color? actionColor,
    bool clearActionColor = false,
    Color? speechColor,
    bool clearSpeechColor = false,
    Color? thoughtColor,
    bool clearThoughtColor = false,
  }) {
    return TypographySettings(
      fontId: clearFontId ? null : (fontId ?? this.fontId),
      fontFamilyOverride:
          clearFontFamily
              ? null
              : (fontFamilyOverride ?? this.fontFamilyOverride),
      fontScope: fontScope ?? this.fontScope,
      chatFontSize: (chatFontSize ?? this.chatFontSize).clamp(13.0, 22.0),
      uiTextScale: (uiTextScale ?? this.uiTextScale).clamp(0.9, 1.2),
      lineHeight: (lineHeight ?? this.lineHeight).clamp(1.2, 2.2),
      paragraphSpacing: (paragraphSpacing ?? this.paragraphSpacing).clamp(
        0.0,
        16.0,
      ),
      letterSpacing: (letterSpacing ?? this.letterSpacing).clamp(-0.5, 1.5),
      layout: layout ?? this.layout,
      width: width ?? this.width,
      showAvatars: showAvatars ?? this.showAvatars,
      showTokenBadges: showTokenBadges ?? this.showTokenBadges,
      narrationColor:
          clearNarrationColor ? null : (narrationColor ?? this.narrationColor),
      actionColor: clearActionColor ? null : (actionColor ?? this.actionColor),
      speechColor: clearSpeechColor ? null : (speechColor ?? this.speechColor),
      thoughtColor:
          clearThoughtColor ? null : (thoughtColor ?? this.thoughtColor),
    );
  }

  Map<String, dynamic> toJson() => <String, dynamic>{
    'font_id': fontId,
    'font_family': fontFamilyOverride,
    'font_scope': fontScope.name,
    'chat_font_size': chatFontSize,
    'ui_text_scale': uiTextScale,
    'line_height': lineHeight,
    'paragraph_spacing': paragraphSpacing,
    'letter_spacing': letterSpacing,
    'layout': layout.name,
    'width': width.name,
    'show_avatars': showAvatars,
    'show_token_badges': showTokenBadges,
    'narration_color': narrationColor?.toARGB32(),
    'action_color': actionColor?.toARGB32(),
    'speech_color': speechColor?.toARGB32(),
    'thought_color': thoughtColor?.toARGB32(),
  };

  factory TypographySettings.fromJson(Map<String, dynamic> json) {
    FontScope parseScope(String? r) => FontScope.values.firstWhere(
      (e) => e.name == r,
      orElse: () => FontScope.chatOnly,
    );
    ChatLayoutStyle parseLayout(String? r) => ChatLayoutStyle.values.firstWhere(
      (e) => e.name == r,
      orElse: () => ChatLayoutStyle.bubble,
    );
    ChatWidth parseWidth(String? r) => ChatWidth.values.firstWhere(
      (e) => e.name == r,
      orElse: () => ChatWidth.standard,
    );
    Color? parseColor(Object? v) => v is int ? Color(v) : null;

    return TypographySettings(
      fontId: json['font_id'] as String?,
      fontFamilyOverride: json['font_family'] as String?,
      fontScope: parseScope(json['font_scope'] as String?),
      chatFontSize: ((json['chat_font_size'] as num?)?.toDouble() ?? 15.0)
          .clamp(13.0, 22.0),
      uiTextScale: ((json['ui_text_scale'] as num?)?.toDouble() ?? 1.0).clamp(
        0.9,
        1.2,
      ),
      lineHeight: ((json['line_height'] as num?)?.toDouble() ?? 1.6).clamp(
        1.2,
        2.2,
      ),
      paragraphSpacing: ((json['paragraph_spacing'] as num?)?.toDouble() ?? 8.0)
          .clamp(0.0, 16.0),
      letterSpacing: ((json['letter_spacing'] as num?)?.toDouble() ?? 0.0)
          .clamp(-0.5, 1.5),
      layout: parseLayout(json['layout'] as String?),
      width: parseWidth(json['width'] as String?),
      showAvatars: json['show_avatars'] as bool? ?? true,
      showTokenBadges: json['show_token_badges'] as bool? ?? true,
      narrationColor: parseColor(json['narration_color']),
      actionColor: parseColor(json['action_color']),
      speechColor: parseColor(json['speech_color']),
      thoughtColor: parseColor(json['thought_color']),
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is TypographySettings &&
            runtimeType == other.runtimeType &&
            fontId == other.fontId &&
            fontFamilyOverride == other.fontFamilyOverride &&
            fontScope == other.fontScope &&
            chatFontSize == other.chatFontSize &&
            uiTextScale == other.uiTextScale &&
            lineHeight == other.lineHeight &&
            paragraphSpacing == other.paragraphSpacing &&
            letterSpacing == other.letterSpacing &&
            layout == other.layout &&
            width == other.width &&
            showAvatars == other.showAvatars &&
            showTokenBadges == other.showTokenBadges &&
            narrationColor == other.narrationColor &&
            actionColor == other.actionColor &&
            speechColor == other.speechColor &&
            thoughtColor == other.thoughtColor;
  }

  @override
  int get hashCode => Object.hash(
    fontId,
    fontFamilyOverride,
    fontScope,
    chatFontSize,
    uiTextScale,
    lineHeight,
    paragraphSpacing,
    letterSpacing,
    layout,
    width,
    showAvatars,
    showTokenBadges,
    narrationColor,
    actionColor,
    speechColor,
    thoughtColor,
  );
}

class TypographySettingsNotifier extends Notifier<TypographySettings> {
  @override
  TypographySettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    final raw = prefs?.getString(kTypographySettingsKey);
    if (raw == null || raw.isEmpty) {
      return const TypographySettings();
    }
    try {
      final decoded = jsonDecode(raw) as Map<String, dynamic>;
      return TypographySettings.fromJson(decoded);
    } catch (_) {
      return const TypographySettings();
    }
  }

  Future<void> update(TypographySettings next) async {
    state = next;
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kTypographySettingsKey, jsonEncode(next.toJson()));
  }

  Future<void> reset() => update(const TypographySettings());
}

final typographySettingsProvider =
    NotifierProvider<TypographySettingsNotifier, TypographySettings>(
      TypographySettingsNotifier.new,
    );

import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/features/chat/widgets/message_bubble.dart';
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
// ignore: depend_on_referenced_packages
import 'package:markdown/markdown.dart' as md;

final RegExp _kMacroPattern = RegExp(r'\{\{[^{}\n]{1,64}\}\}');

/// Display-only Markdown inline syntax recognizing `{{char}}`, `{{user}}`, and
/// other template macros without mutating stored character card text.
class MacroInlineSyntax extends md.InlineSyntax {
  MacroInlineSyntax() : super(r'\{\{[^{}\n]{1,64}\}\}');

  @override
  bool onMatch(md.InlineParser parser, Match match) {
    final text = match[0];
    if (text == null || text.isEmpty) {
      return false;
    }
    parser.addNode(md.Element.text('macro', text));
    return true;
  }
}

class _MacroElementBuilder extends MarkdownElementBuilder {
  _MacroElementBuilder({required this.colors, required this.isLight});

  final DuskThemeColors colors;
  final bool isLight;

  @override
  Widget? visitElementAfterWithContext(
    BuildContext context,
    md.Element element,
    TextStyle? preferredStyle,
    TextStyle? parentStyle,
  ) {
    return Text.rich(
      WidgetSpan(
        alignment: PlaceholderAlignment.middle,
        child: _MacroBadge(
          label: element.textContent,
          colors: colors,
          isLight: isLight,
        ),
      ),
    );
  }
}

class _MacroBadge extends StatelessWidget {
  const _MacroBadge({
    required this.label,
    required this.colors,
    required this.isLight,
  });

  final String label;
  final DuskThemeColors colors;
  final bool isLight;

  @override
  Widget build(BuildContext context) {
    final fg = isLight ? colors.brandPrimaryDeep : colors.brandSecondary;
    final bg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 2),
      child: DecoratedBox(
        decoration: ShapeDecoration(
          color: bg,
          shape: DuskRadius.squircle(
            6,
            side: BorderSide(
              color: colors.brandPrimary.withValues(alpha: 0.25),
            ),
          ),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
          child: Text(
            label,
            style: DuskTypography.mono(fg).copyWith(
              fontSize: 12.5,
              height: 1.35,
              fontWeight: FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }
}

/// Lightweight rich preview for character card greetings and descriptions.
///
/// - When [enableMarkdown] is true, renders Markdown (italic `*actions*`,
///   bold, blockquotes, lists) alongside inline `{{char}}` / `{{user}}` macro
///   badges.
/// - When [enableMarkdown] is false, preserves exact whitespace/newlines while
///   highlighting `{{...}}` macros as crisp monospace badges.
class DuskRichPreview extends StatelessWidget {
  const DuskRichPreview({
    super.key,
    required this.text,
    this.enableMarkdown = true,
  });

  final String text;
  final bool enableMarkdown;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final bodyStyle = DuskTypography.body(colors.textPrimary);

    if (!enableMarkdown) {
      return Text.rich(
        TextSpan(
          style: bodyStyle,
          children: _buildMacroSpans(
            text: text,
            colors: colors,
            isLight: isLight,
          ),
        ),
      );
    }

    final codeForeground =
        isLight ? colors.brandPrimaryDeep : colors.brandSecondary;
    final blockquoteBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceBase,
    );

    return MarkdownBody(
      data: text,
      selectable: false,
      softLineBreak: true,
      inlineSyntaxes: <md.InlineSyntax>[
        MacroInlineSyntax(),
        DialogueQuoteSyntax(),
      ],
      builders: <String, MarkdownElementBuilder>{
        'macro': _MacroElementBuilder(colors: colors, isLight: isLight),
      },
      styleSheet: MarkdownStyleSheet(
        p: bodyStyle,
        pPadding: const EdgeInsets.only(bottom: DuskSpacing.space2),
        h1: DuskTypography.display(colors.textPrimary),
        h2: DuskTypography.title(colors.textPrimary),
        h3: DuskTypography.subtitle(colors.textPrimary),
        strong: bodyStyle.copyWith(fontWeight: FontWeight.w600),
        em: bodyStyle.copyWith(
          fontStyle: FontStyle.italic,
          color: colors.textSecondary,
        ),
        code: DuskTypography.mono(
          codeForeground,
        ).copyWith(backgroundColor: Colors.transparent),
        codeblockDecoration: ShapeDecoration(
          color: colors.surfaceCanvas,
          shape: DuskRadius.squircle(
            DuskRadius.sm,
            side: BorderSide(color: colors.borderSubtle),
          ),
        ),
        codeblockPadding: const EdgeInsets.all(DuskSpacing.space3),
        blockquote: DuskTypography.bodyCompact(colors.textSecondary),
        blockquoteDecoration: BoxDecoration(
          color: blockquoteBg,
          border: Border(
            left: BorderSide(color: colors.brandPrimary, width: 3),
          ),
        ),
        blockquotePadding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        listBullet: bodyStyle.copyWith(color: colors.brandPrimary),
        blockSpacing: DuskSpacing.space2,
      ),
      imageBuilder: (uri, title, alt) => MarkdownSafeImagePlaceholder(alt: alt),
    );
  }

  List<InlineSpan> _buildMacroSpans({
    required String text,
    required DuskThemeColors colors,
    required bool isLight,
  }) {
    final spans = <InlineSpan>[];
    var cursor = 0;
    for (final match in _kMacroPattern.allMatches(text)) {
      if (match.start > cursor) {
        spans.add(TextSpan(text: text.substring(cursor, match.start)));
      }
      spans.add(
        WidgetSpan(
          alignment: PlaceholderAlignment.middle,
          child: _MacroBadge(
            label: match.group(0)!,
            colors: colors,
            isLight: isLight,
          ),
        ),
      );
      cursor = match.end;
    }
    if (cursor < text.length) {
      spans.add(TextSpan(text: text.substring(cursor)));
    }
    return spans;
  }
}

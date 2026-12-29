import 'dart:async';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

Directory _resolveFeaturesDir() {
  final direct = Directory('lib/features');
  if (direct.existsSync()) return direct;
  final fromRepoRoot = Directory('app/lib/features');
  if (fromRepoRoot.existsSync()) return fromRepoRoot;
  throw StateError(
    'Unable to locate app/lib/features from ${Directory.current.path}',
  );
}

/// Extracts quoted string literals on a single source line while ignoring
/// pure code symbols and line comments.
Iterable<String> _extractStringLiterals(String line) sync* {
  final trimmed = line.trimLeft();
  if (trimmed.startsWith('//') ||
      trimmed.startsWith('import ') ||
      trimmed.startsWith('export ') ||
      trimmed.startsWith('part ')) {
    return;
  }
  final literalPattern = RegExp(
    r"'(?:\\.|[^'\\])*'|"
    r'"(?:\\.|[^"\\])*"',
  );
  for (final m in literalPattern.allMatches(line)) {
    yield m.group(0)!;
  }
}

void main() {
  group('AGENTS.md §7 UI Copy Hygiene Guardrail', () {
    const allowedDiagnosticFiles = <String>{
      'developer_options_screen.dart',
      'audit_log_screen.dart',
    };

    final forbiddenUnitPattern = RegExp(r'(?:\d|\})\s*(?:px|dp|sp|Hz)\b');
    final forbiddenJargonPatterns = <RegExp>[
      RegExp(r'\bImpeller\b'),
      RegExp(r'\bBackdropFilter\b'),
      RegExp(r'ImageFilter\.shader'),
      RegExp(r'\bFragmentShader\b'),
      RegExp(r'\bFakeLiquid\b'),
      RegExp(r'\bSQLite\b'),
      RegExp(r'\bVACUUM\b'),
      RegExp(r'\bSHA256\b'),
      RegExp(r'docs/[A-Za-z0-9_.-]+\.md'),
      RegExp(r'4\.5:1'),
      RegExp(r'HTTP 429'),
      RegExp(r'当前渲染：'),
      RegExp(r'着色器'),
      RegExp(r'共享轴转场'),
      RegExp(r'孤立附件'),
      RegExp(r'派生索引'),
      RegExp(r'G2 连续圆角'),
      RegExp(r'\bdusk_core\b'),
    ];

    test(
      'end-user feature screens contain no engineering units or internal tech jargon',
      () {
        final featuresDir = _resolveFeaturesDir();
        final violations = <String>[];

        for (final entity in featuresDir.listSync(recursive: true)) {
          if (entity is! File || !entity.path.endsWith('.dart')) continue;
          final normalized = entity.path.replaceAll('\\', '/');
          final baseName = normalized.split('/').last;
          if (allowedDiagnosticFiles.contains(baseName)) continue;

          final lines = entity.readAsLinesSync();
          for (var i = 0; i < lines.length; i++) {
            final line = lines[i];
            for (final literal in _extractStringLiterals(line)) {
              if (forbiddenUnitPattern.hasMatch(literal)) {
                violations.add('$normalized:${i + 1}: forbidden unit $literal');
              }
              for (final pattern in forbiddenJargonPatterns) {
                if (pattern.hasMatch(literal)) {
                  violations.add(
                    '$normalized:${i + 1}: forbidden jargon (${pattern.pattern}) in $literal',
                  );
                }
              }
            }
          }
        }

        expect(
          violations,
          isEmpty,
          reason:
              'Found developer units or internal jargon in end-user UI copy:\n'
              '${violations.join('\n')}',
        );
      },
    );
  });

  group('User-friendly error formatting & silent fallback logging', () {
    test(
      'formatUserFriendlyError hides raw exceptions and technical noise',
      () {
        expect(
          formatUserFriendlyError(const SocketException('Connection refused')),
          '网络连接失败，请检查网络后重试。',
        );
        expect(
          formatUserFriendlyError(TimeoutException('timed out')),
          '连接超时，请稍后再试。',
        );
        expect(
          formatUserFriendlyError(
            const DuskError(
              code: DuskErrorCode.rateLimited,
              messageKey: 'error.rate_limit',
              detail: 'HTTP 429 Too Many Requests',
              retryable: true,
            ),
          ),
          '请求过于频繁，请稍后再试。',
        );
        final unknown = formatUserFriendlyError(
          StateError('Null check operator used on a null value'),
          fallback: '操作未能完成，请稍后重试。',
        );
        expect(unknown, '操作未能完成，请稍后重试。');
        expect(unknown, isNot(contains('Null check')));
      },
    );

    test(
      'LiquidGlassBackendNotifier falls back silently and logs diagnostic entry',
      () async {
        DuskDiagnosticLog.clearForTest();
        LiquidGlassBackendNotifier.resetFallbackLogFlagForTest();

        final container = ProviderContainer();
        addTearDown(container.dispose);

        final backend = await container.read(liquidGlassBackendProvider.future);
        expect(backend.shaderFilterSupported, isFalse);
        expect(backend.shaderReady, isFalse);

        final logs = DuskDiagnosticLog.entries;
        expect(
          logs.any(
            (e) =>
                e.category == 'system' &&
                e.action == 'liquid_glass_fallback' &&
                e.outcome == 'fallback',
          ),
          isTrue,
        );
      },
    );
  });
}

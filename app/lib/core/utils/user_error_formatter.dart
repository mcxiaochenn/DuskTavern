import 'dart:async';
import 'dart:io';

import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// In-memory diagnostic entry retained for developer inspection and bug reports
/// even when the user has not enabled persistent change logging.
@immutable
class DuskDiagnosticEntry {
  const DuskDiagnosticEntry({
    required this.timestamp,
    required this.category,
    required this.action,
    required this.detail,
    required this.outcome,
    this.errorCode,
  });

  final DateTime timestamp;
  final String category;
  final String action;
  final String detail;
  final String outcome;
  final String? errorCode;
}

/// Process-wide ring buffer holding recent silent fallback & error diagnostics.
abstract final class DuskDiagnosticLog {
  static const int _maxEntries = 64;
  static final List<DuskDiagnosticEntry> _entries = <DuskDiagnosticEntry>[];

  static List<DuskDiagnosticEntry> get entries =>
      List<DuskDiagnosticEntry>.unmodifiable(_entries);

  static void record(DuskDiagnosticEntry entry) {
    if (_entries.length >= _maxEntries) {
      _entries.removeAt(0);
    }
    _entries.add(entry);
    if (kDebugMode) {
      debugPrint(
        '[DuskDiag/${entry.category}/${entry.action}] '
        '(${entry.outcome}${entry.errorCode != null ? ':${entry.errorCode}' : ''}) '
        '${entry.detail}',
      );
    }
  }

  @visibleForTesting
  static void clearForTest() => _entries.clear();
}

/// Silently records a diagnostic or fallback event into both the in-memory ring
/// buffer and (when initialized) the sanitized local audit log, without showing
/// technical messages to end users.
void logSilentDiagnostic(
  Ref ref, {
  required String category,
  required String action,
  required String detail,
  String outcome = 'fallback',
  String? errorCode,
}) {
  DuskDiagnosticLog.record(
    DuskDiagnosticEntry(
      timestamp: DateTime.now(),
      category: category,
      action: action,
      detail: detail,
      outcome: outcome,
      errorCode: errorCode,
    ),
  );
  recordClientAuditLog(
    ref,
    category: category,
    action: action,
    summary: detail,
    outcome: outcome,
    errorCode: errorCode,
  );
}

/// Widget-side variant of [logSilentDiagnostic] for [ConsumerState] / [WidgetRef]
/// callers when handling recoverable UI errors silently.
void logSilentWidgetError(
  WidgetRef ref, {
  required String category,
  required String action,
  required Object error,
  String? contextSummary,
}) {
  final prefix =
      contextSummary != null && contextSummary.isNotEmpty
          ? '$contextSummary：'
          : '';
  final detail = '$prefix${_summarizeRawError(error)}';
  final code = error is DuskError ? error.code.name : null;
  DuskDiagnosticLog.record(
    DuskDiagnosticEntry(
      timestamp: DateTime.now(),
      category: category,
      action: action,
      detail: detail,
      outcome: 'error',
      errorCode: code,
    ),
  );
  // Best-effort forward to local audit log if widget & native core are alive.
  if (!ref.context.mounted) {
    return;
  }
  final coreState = ref.read(coreStatusProvider);
  if (coreState case AsyncData(:final value) when value.initialized) {
    final repo = ref.read(auditLogRepositoryProvider);
    unawaited(
      repo
          .appendClientLog(
            ClientAuditLogInputDto(
              category: category,
              action: action,
              summary: detail,
              changedFields: const <String>[],
              outcome: 'error',
              errorCode: code,
            ),
          )
          .catchError((_) => false),
    );
  }
}

String _summarizeRawError(Object error) {
  if (error is DuskError) {
    final detail = error.detail.trim();
    return detail.isEmpty ? error.code.name : '${error.code.name}: $detail';
  }
  return error.toString();
}

/// Translates any runtime exception into a concise, plain-language Chinese
/// message suitable for end-user SnackBars, dialogs, and error banners.
///
/// Never exposes raw exception class names, stack traces, internal error codes,
/// or technical jargon (per `AGENTS.md` §7).
String formatUserFriendlyError(
  Object error, {
  String fallback = '操作未能完成，请稍后重试。',
}) {
  if (error is DuskError) {
    return switch (error.code) {
      DuskErrorCode.authFailed => '身份验证未通过，请检查模型配置中的 API 密钥。',
      DuskErrorCode.rateLimited => '请求过于频繁，请稍后再试。',
      DuskErrorCode.networkTimeout => '连接超时，请检查网络后重试。',
      DuskErrorCode.networkUnreachable => '无法连接到服务器，请检查网络设置。',
      DuskErrorCode.notFound => '未找到相关内容，可能已被删除或移动。',
      DuskErrorCode.invalidInput => '输入内容有误，请检查后重试。',
      DuskErrorCode.formatUnsupported ||
      DuskErrorCode.formatCorrupted => '文件格式不受支持或已损坏，请检查后重试。',
      DuskErrorCode.ioFailure => '文件读写失败，请检查设备存储空间或权限。',
      DuskErrorCode.cancelled => '操作已取消。',
      DuskErrorCode.providerError => '模型服务暂时不可用，请稍后再试。',
      _ => fallback,
    };
  }
  if (error is SocketException) {
    return '网络连接失败，请检查网络后重试。';
  }
  if (error is TimeoutException) {
    return '连接超时，请稍后再试。';
  }
  if (error is HttpException) {
    return '网络请求未能完成，请稍后再试。';
  }
  if (error is FileSystemException) {
    return '文件访问失败，请检查存储空间或文件是否完好。';
  }
  if (error is FormatException) {
    final msg = error.message.trim();
    if (msg.isNotEmpty && _isPlainChineseHint(msg)) {
      return msg;
    }
    return '文件或数据格式不受支持，请检查后重试。';
  }
  if (error is ArgumentError) {
    final msg = error.message?.toString().trim();
    if (msg != null && msg.isNotEmpty && _isPlainChineseHint(msg)) {
      return msg;
    }
    return '填写的内容格式不正确，请检查后重试。';
  }
  if (error is PlatformException) {
    return fallback;
  }
  return fallback;
}

bool _isPlainChineseHint(String text) {
  final hasChinese = RegExp(r'[\u4e00-\u9fff]').hasMatch(text);
  final hasTechNoise = RegExp(
    r'Exception|Error:|StackTrace|0x[0-9a-fA-F]+|HTTP \d{3}|SQLite|Impeller|Skia|BackdropFilter|FragmentShader|SHA256|dusk_core|panic|\b(?:px|dp|sp|ms|Hz|IOR|sigma|alpha)\b',
  ).hasMatch(text);
  return hasChinese && !hasTechNoise && text.length <= 60;
}

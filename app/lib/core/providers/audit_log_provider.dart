import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/logs.dart' as rust_logs;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for the sanitized local audit log (`local/logs/`).
abstract class AuditLogRepository {
  Future<AuditLogPolicyDto> getPolicy();

  Future<AuditLogPolicyDto> updatePolicy(AuditLogPolicyDto policy);

  Future<AuditLogPageDto> listLogs({
    String? category,
    int limit = 100,
    int offset = 0,
  });

  Future<bool> appendClientLog(ClientAuditLogInputDto entry);

  Future<AuditLogPruneResultDto> pruneLogs();

  Future<int> clearLogs();

  Future<String> exportJsonl();
}

/// Production [AuditLogRepository] backed by Rust `dusk_core`.
class RustAuditLogRepository implements AuditLogRepository {
  const RustAuditLogRepository();

  @override
  Future<AuditLogPolicyDto> getPolicy() => rust_logs.getAuditLogPolicy();

  @override
  Future<AuditLogPolicyDto> updatePolicy(AuditLogPolicyDto policy) =>
      rust_logs.updateAuditLogPolicy(policy: policy);

  @override
  Future<AuditLogPageDto> listLogs({
    String? category,
    int limit = 100,
    int offset = 0,
  }) =>
      rust_logs.listAuditLogs(category: category, limit: limit, offset: offset);

  @override
  Future<bool> appendClientLog(ClientAuditLogInputDto entry) =>
      rust_logs.appendClientAuditLog(entry: entry);

  @override
  Future<AuditLogPruneResultDto> pruneLogs() => rust_logs.pruneAuditLogs();

  @override
  Future<int> clearLogs() => rust_logs.clearAuditLogs();

  @override
  Future<String> exportJsonl() => rust_logs.exportAuditLogsJsonl();
}

/// Overridable platform saver for exporting sanitized JSONL logs.
abstract class AuditLogFileExporter {
  Future<String?> saveJsonl({
    required String suggestedFileName,
    required String jsonlContent,
  });
}

/// Production [AuditLogFileExporter] powered by `file_picker`.
class FilePickerAuditLogExporter implements AuditLogFileExporter {
  const FilePickerAuditLogExporter();

  @override
  Future<String?> saveJsonl({
    required String suggestedFileName,
    required String jsonlContent,
  }) async {
    final bytes = Uint8List.fromList(utf8.encode(jsonlContent));
    final outputPath = await FilePicker.platform.saveFile(
      dialogTitle: '导出变更日志',
      fileName: suggestedFileName,
      type: FileType.custom,
      allowedExtensions: const <String>['jsonl', 'txt'],
      bytes: bytes,
    );
    if (outputPath == null || outputPath.trim().isEmpty) {
      return null;
    }
    if (!kIsWeb && !Platform.isAndroid && !Platform.isIOS) {
      await File(outputPath).writeAsBytes(bytes, flush: true);
    }
    return outputPath;
  }
}

/// Overridable repository provider for local audit logs.
final auditLogRepositoryProvider = Provider<AuditLogRepository>((ref) {
  return const RustAuditLogRepository();
});

/// Overridable file saver provider for exporting audit logs.
final auditLogFileExporterProvider = Provider<AuditLogFileExporter>((ref) {
  return const FilePickerAuditLogExporter();
});

/// Active category filter in the Audit Log viewer (`null` means all categories).
class AuditLogCategoryFilterNotifier extends Notifier<String?> {
  @override
  String? build() => null;

  void select(String? category) {
    final normalized = category?.trim();
    state = (normalized == null || normalized.isEmpty) ? null : normalized;
  }
}

final auditLogCategoryFilterProvider =
    NotifierProvider<AuditLogCategoryFilterNotifier, String?>(
      AuditLogCategoryFilterNotifier.new,
    );

/// Hand-written Riverpod 3.x notifier managing the audit log policy.
class AuditLogPolicyNotifier extends AsyncNotifier<AuditLogPolicyDto> {
  @override
  Future<AuditLogPolicyDto> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(auditLogRepositoryProvider);
    return repo.getPolicy();
  }

  Future<void> refresh() async {
    try {
      await ensureCoreReadyForRefresh(ref);
    } catch (error, stackTrace) {
      if (!ref.mounted) {
        return;
      }
      state = AsyncError(error, stackTrace);
      return;
    }
    if (!ref.mounted) {
      return;
    }
    final repo = ref.read(auditLogRepositoryProvider);
    final next = await AsyncValue.guard(repo.getPolicy);
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  Future<AuditLogPolicyDto> savePolicy(AuditLogPolicyDto policy) async {
    final repo = ref.read(auditLogRepositoryProvider);
    final updated = await repo.updatePolicy(policy);
    if (ref.mounted) {
      state = AsyncData(updated);
      ref.invalidate(auditLogListProvider);
    }
    return updated;
  }
}

final auditLogPolicyProvider =
    AsyncNotifierProvider<AuditLogPolicyNotifier, AuditLogPolicyDto>(
      AuditLogPolicyNotifier.new,
    );

/// Hand-written Riverpod 3.x notifier loading filtered sanitized audit logs.
class AuditLogListNotifier extends AsyncNotifier<AuditLogPageDto> {
  @override
  Future<AuditLogPageDto> build() async {
    await ref.watch(coreStatusProvider.future);
    final category = ref.watch(auditLogCategoryFilterProvider);
    final repo = ref.watch(auditLogRepositoryProvider);
    return repo.listLogs(category: category, limit: 200, offset: 0);
  }

  Future<void> refresh() async {
    try {
      await ensureCoreReadyForRefresh(ref);
    } catch (error, stackTrace) {
      if (!ref.mounted) {
        return;
      }
      state = AsyncError(error, stackTrace);
      return;
    }
    if (!ref.mounted) {
      return;
    }
    final category = ref.read(auditLogCategoryFilterProvider);
    final repo = ref.read(auditLogRepositoryProvider);
    final next = await AsyncValue.guard(
      () => repo.listLogs(category: category, limit: 200, offset: 0),
    );
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  Future<AuditLogPruneResultDto> pruneNow() async {
    final repo = ref.read(auditLogRepositoryProvider);
    final res = await repo.pruneLogs();
    await refresh();
    return res;
  }

  Future<int> clearAll() async {
    final repo = ref.read(auditLogRepositoryProvider);
    final removed = await repo.clearLogs();
    await refresh();
    return removed;
  }

  Future<String> exportJsonl() {
    final repo = ref.read(auditLogRepositoryProvider);
    return repo.exportJsonl();
  }
}

final auditLogListProvider =
    AsyncNotifierProvider<AuditLogListNotifier, AuditLogPageDto>(
      AuditLogListNotifier.new,
    );

/// Best-effort client-side sanitized change logger for Flutter-managed settings.
///
/// Never throws and never blocks UI state updates (safe in pure Dart unit tests
/// without native Rust libraries loaded).
void recordClientAuditLog(
  Ref ref, {
  required String category,
  required String action,
  String? targetId,
  required String summary,
  List<String> changedFields = const <String>[],
  String outcome = 'success',
  String? errorCode,
}) {
  if (!ref.mounted) {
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
              targetId: targetId,
              summary: summary,
              changedFields: changedFields,
              outcome: outcome,
              errorCode: errorCode,
            ),
          )
          .catchError((_) => false),
    );
  }
}

/// Concise human-readable summary of an [AuditLogPolicyDto].
String formatAuditPolicySummary(AuditLogPolicyDto policy) {
  if (!policy.enabled) {
    return '已关闭（不记录变更日志）';
  }
  final parts = <String>[];
  if (policy.retentionDays != null) {
    final d = policy.retentionDays!;
    if (d == 7) {
      parts.add('保留近 1 周');
    } else if (d == 30) {
      parts.add('保留近 1 个月');
    } else if (d == 90) {
      parts.add('保留近 3 个月');
    } else {
      parts.add('保留近 $d 天');
    }
  }
  if (policy.maxEntries != null) {
    parts.add('最多 ${policy.maxEntries} 条');
  }
  if (parts.isEmpty) {
    return '已开启 · 不自动清理';
  }
  return '已开启 · ${parts.join('，')}';
}

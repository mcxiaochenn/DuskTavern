import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/backup.dart' as rust_backup;
import 'package:dusk_tavern/src/rust/api/storage.dart' as rust_storage;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Repository wrapping Rust backup & storage APIs.
abstract class BackupStorageRepository {
  Future<BackupCreateResultDto> createBackup(BackupOptionsDto opts);
  Stream<BackupProgressDto> streamCreateBackup(BackupOptionsDto opts);
  Future<BackupManifestDto> inspectBackup(String path);
  Future<RestoreReportDto> restoreBackup(String path, RestoreModeDto mode);
  Future<AutoBackupPolicyDto> getAutoBackupPolicy();
  Future<AutoBackupPolicyDto> setAutoBackupPolicy(AutoBackupPolicyDto policy);
  Future<BackupCreateResultDto?> runAutoBackupIfDue();
  Future<List<LocalBackupItemDto>> listLocalBackups();
  Future<int> deleteLocalBackups(List<String> paths);
  Future<String> exportChat(String chatId, ChatExportFormatDto format);
  Future<StorageReportDto> getStorageReport();
  Future<int> clearStorageCache(CacheKindDto kind);
  Future<int> vacuumLocalIndex();
  Future<GcReportDto> gcOrphanBlobs({required bool dryRun});
}

class RustBackupStorageRepository implements BackupStorageRepository {
  @override
  Future<BackupCreateResultDto> createBackup(BackupOptionsDto opts) =>
      rust_backup.createBackup(opts: opts);

  @override
  Stream<BackupProgressDto> streamCreateBackup(BackupOptionsDto opts) =>
      rust_backup.streamCreateBackup(opts: opts);

  @override
  Future<BackupManifestDto> inspectBackup(String path) =>
      rust_backup.inspectBackup(path: path);

  @override
  Future<RestoreReportDto> restoreBackup(String path, RestoreModeDto mode) =>
      rust_backup.restoreBackup(path: path, mode: mode);

  @override
  Future<AutoBackupPolicyDto> getAutoBackupPolicy() =>
      rust_backup.getAutoBackupPolicy();

  @override
  Future<AutoBackupPolicyDto> setAutoBackupPolicy(AutoBackupPolicyDto policy) =>
      rust_backup.setAutoBackupPolicy(policy: policy);

  @override
  Future<BackupCreateResultDto?> runAutoBackupIfDue() =>
      rust_backup.runAutoBackupIfDue();

  @override
  Future<List<LocalBackupItemDto>> listLocalBackups() =>
      rust_backup.listLocalBackups();

  @override
  Future<int> deleteLocalBackups(List<String> paths) =>
      rust_backup.deleteLocalBackups(paths: paths);

  @override
  Future<String> exportChat(String chatId, ChatExportFormatDto format) =>
      rust_backup.exportChat(chatId: chatId, format: format);

  @override
  Future<StorageReportDto> getStorageReport() =>
      rust_storage.getStorageReport();

  @override
  Future<int> clearStorageCache(CacheKindDto kind) async {
    final freed = await rust_storage.clearStorageCache(kind: kind);
    return freed.toInt();
  }

  @override
  Future<int> vacuumLocalIndex() async {
    final freed = await rust_storage.vacuumLocalIndex();
    return freed.toInt();
  }

  @override
  Future<GcReportDto> gcOrphanBlobs({required bool dryRun}) =>
      rust_storage.gcOrphanBlobs(dryRun: dryRun);
}

final backupStorageRepositoryProvider = Provider<BackupStorageRepository>(
  (ref) => RustBackupStorageRepository(),
);

final localBackupsProvider = FutureProvider<List<LocalBackupItemDto>>((
  ref,
) async {
  await ref.watch(coreStatusProvider.future);
  return ref.watch(backupStorageRepositoryProvider).listLocalBackups();
});

final autoBackupPolicyProvider = FutureProvider<AutoBackupPolicyDto>((
  ref,
) async {
  await ref.watch(coreStatusProvider.future);
  return ref.watch(backupStorageRepositoryProvider).getAutoBackupPolicy();
});

final storageReportProvider = FutureProvider<StorageReportDto>((ref) async {
  await ref.watch(coreStatusProvider.future);
  return ref.watch(backupStorageRepositoryProvider).getStorageReport();
});

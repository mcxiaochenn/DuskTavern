import 'dart:convert';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/backup_storage_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/update_provider.dart';
import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_menu.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:share_plus/share_plus.dart';

String _formatBytes(int bytes) {
  if (bytes >= 1024 * 1024 * 1024) {
    return '${(bytes / (1024 * 1024 * 1024)).toStringAsFixed(2)} GB';
  }
  if (bytes >= 1024 * 1024) {
    return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
  }
  if (bytes >= 1024) {
    return '${(bytes / 1024).toStringAsFixed(1)} KB';
  }
  return '$bytes B';
}

/// Full backup & restore screen (`/settings/backup`) for `.dtbak` archives,
/// auto-backup scheduling, and local backup management.
class BackupScreen extends ConsumerStatefulWidget {
  const BackupScreen({super.key});

  @override
  ConsumerState<BackupScreen> createState() => _BackupScreenState();
}

class _BackupScreenState extends ConsumerState<BackupScreen> {
  bool _includeCharacters = true;
  bool _includePersonas = true;
  bool _includeWorldInfo = true;
  bool _includePresets = true;
  bool _includeChats = true;
  bool _includeBlobs = true;
  bool _includeUsage = false;
  bool _includeSettings = true;
  bool _includeProviderProfiles = false;

  bool _limitCharacters = false;
  final Set<String> _selectedCharacterIds = <String>{};

  bool _isCreating = false;
  bool _isRestoring = false;
  int? _draftKeepCount;
  String? _progressStage;
  int _progressDone = 0;
  int _progressTotal = 0;

  BackupScopeDto _buildScope() => BackupScopeDto(
    characters: _includeCharacters,
    personas: _includePersonas,
    worldInfo: _includeWorldInfo,
    presets: _includePresets,
    chats: _includeChats,
    blobs: _includeBlobs,
    usage: _includeUsage,
    settings: _includeSettings,
    providerProfiles: _includeProviderProfiles,
  );

  String? _serializeAppSettings() {
    if (!_includeSettings) return null;
    final prefs = ref.read(sharedPreferencesProvider);
    if (prefs == null) return null;
    final map = <String, Object?>{};
    for (final key in prefs.getKeys()) {
      if (key.startsWith('appearance.') || key.startsWith('update.')) {
        map[key] = prefs.get(key);
      }
    }
    return jsonEncode(map);
  }

  /// Exports provider profile metadata strictly WITHOUT any API keys.
  String? _serializeProviderProfilesWithoutKeys() {
    if (!_includeProviderProfiles) return null;
    final profilesAsync = ref.read(providerProfilesProvider);
    final profiles = switch (profilesAsync) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final sanitized = profiles.map((p) => p.toMetadataJson()).toList();
    return jsonEncode(sanitized);
  }

  Future<void> _restoreAppSettings(String? rawJson) async {
    if (rawJson == null || rawJson.trim().isEmpty) return;
    final prefs = ref.read(sharedPreferencesProvider);
    if (prefs == null) return;
    try {
      final decoded = jsonDecode(rawJson);
      if (decoded is! Map<String, dynamic>) return;
      for (final entry in decoded.entries) {
        final key = entry.key;
        if (!key.startsWith('appearance.') && !key.startsWith('update.')) {
          continue;
        }
        final val = entry.value;
        if (val is bool) {
          await prefs.setBool(key, val);
        } else if (val is int) {
          await prefs.setInt(key, val);
        } else if (val is double) {
          await prefs.setDouble(key, val);
        } else if (val is String) {
          await prefs.setString(key, val);
        } else if (val is List) {
          await prefs.setStringList(key, val.whereType<String>().toList());
        }
      }
      ref.invalidate(themeSettingsProvider);
      ref.invalidate(glassSettingsProvider);
      ref.invalidate(typographySettingsProvider);
      ref.invalidate(motionSettingsProvider);
      ref.invalidate(backgroundSettingsProvider);
      ref.invalidate(updateSettingsProvider);
      ref.invalidate(galleryFilterProvider);
    } catch (_) {
      // Ignore malformed optional settings payload.
    }
  }

  /// Restores non-sensitive provider profile metadata from backup without
  /// touching or overwriting any locally stored secret API keys.
  Future<int> _restoreProviderProfilesWithoutKeys(String? rawJson) async {
    if (rawJson == null || rawJson.trim().isEmpty) return 0;
    try {
      final decoded = jsonDecode(rawJson);
      if (decoded is! List) return 0;
      final store = ref.read(credentialStoreProvider);
      var restoredCount = 0;
      for (final item in decoded) {
        final profile = ProviderProfile.fromMetadataJson(item);
        if (profile == null) continue;
        // `apiKey: null, clearApiKey: false` preserves any existing local key.
        await store.saveProfile(profile);
        restoredCount += 1;
      }
      if (restoredCount > 0) {
        ref.invalidate(providerProfilesProvider);
      }
      return restoredCount;
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'restore_provider_profiles',
        error: err,
        contextSummary: '恢复模型端点配置失败',
      );
      return 0;
    }
  }

  Future<void> _createBackup() async {
    if (_isCreating) return;
    final messenger = ScaffoldMessenger.of(context);
    setState(() {
      _isCreating = true;
      _progressStage = '正在准备备份…';
      _progressDone = 0;
      _progressTotal = 0;
    });

    final opts = BackupOptionsDto(
      scope: _buildScope(),
      characterIds:
          _includeCharacters &&
                  _limitCharacters &&
                  _selectedCharacterIds.isNotEmpty
              ? _selectedCharacterIds.toList()
              : null,
      appSettingsJson: _serializeAppSettings(),
      providerProfilesJson: _serializeProviderProfilesWithoutKeys(),
    );

    String? resultPath;
    String? errorMsg;

    try {
      await for (final evt in ref
          .read(backupStorageRepositoryProvider)
          .streamCreateBackup(opts)) {
        if (!mounted) break;
        if (evt.error != null) {
          logSilentWidgetError(
            ref,
            category: 'system',
            action: 'create_backup',
            error: evt.error!,
            contextSummary: '创建备份失败',
          );
          errorMsg = formatUserFriendlyError(
            evt.error!,
            fallback: '创建备份失败，请检查存储空间后重试。',
          );
          break;
        }
        setState(() {
          _progressStage = evt.stage;
          _progressDone = evt.processed;
          _progressTotal = evt.total;
        });
        if (evt.done && evt.resultPath != null) {
          resultPath = evt.resultPath;
        }
      }
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'create_backup',
        error: err,
        contextSummary: '创建备份失败',
      );
      errorMsg = formatUserFriendlyError(err, fallback: '创建备份失败，请稍后重试。');
    }

    if (!mounted) return;
    setState(() {
      _isCreating = false;
      _progressStage = null;
    });

    if (errorMsg != null) {
      messenger.showSnackBar(SnackBar(content: Text(errorMsg)));
      return;
    }

    ref.invalidate(localBackupsProvider);
    if (resultPath != null) {
      messenger.showSnackBar(
        SnackBar(
          content: const Text('备份已创建'),
          action: SnackBarAction(
            label: '分享',
            onPressed: () => _shareFile(resultPath!),
          ),
        ),
      );
    }
  }

  Future<void> _shareFile(String path) async {
    try {
      await Share.shareXFiles(<XFile>[XFile(path)], text: 'DuskTavern 备份文件');
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'share_backup',
        error: err,
        contextSummary: '分享备份失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '无法分享备份文件，请稍后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _saveCopy(String path, String name) async {
    try {
      final bytes = await File(path).readAsBytes();
      final saved = await FilePicker.platform.saveFile(
        dialogTitle: '保存备份副本',
        fileName: name,
        bytes: bytes,
      );
      if (saved != null && mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('已保存备份副本')));
      }
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'export_backup',
        error: err,
        contextSummary: '导出备份失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '导出备份失败，请检查存储空间后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _pickAndRestore() async {
    final result = await FilePicker.platform.pickFiles(
      dialogTitle: '选择 .dtbak 备份文件',
      type: FileType.any,
      allowMultiple: false,
      withData: false,
    );
    if (result == null || result.files.isEmpty) return;
    final path = result.files.first.path;
    if (path == null || path.isEmpty) return;
    await _inspectAndConfirmRestore(path);
  }

  Future<void> _inspectAndConfirmRestore(String path) async {
    final messenger = ScaffoldMessenger.of(context);
    BackupManifestDto manifest;
    try {
      manifest = await ref
          .read(backupStorageRepositoryProvider)
          .inspectBackup(path);
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'inspect_backup',
        error: err,
        contextSummary: '读取备份清单失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '无法读取所选备份文件，请确认文件完整。'),
          ),
        ),
      );
      return;
    }

    if (!mounted) return;
    final mode = await showModalBottomSheet<RestoreModeDto>(
      context: context,
      isScrollControlled: true,
      builder: (ctx) => _RestoreInspectSheet(manifest: manifest),
    );
    if (mode == null || !mounted) return;

    if (mode == RestoreModeDto.replace) {
      final confirmed = await _confirmReplaceDialog();
      if (!confirmed || !mounted) return;
    }

    setState(() => _isRestoring = true);
    try {
      final report = await ref
          .read(backupStorageRepositoryProvider)
          .restoreBackup(path, mode);
      await _restoreAppSettings(report.appSettingsJson);
      final restoredProfiles = await _restoreProviderProfilesWithoutKeys(
        report.providerProfilesJson,
      );
      ref.invalidate(galleryProvider);
      ref.invalidate(chatListProvider);
      ref.invalidate(personaListProvider);
      ref.invalidate(worldInfoListProvider);
      ref.invalidate(presetListProvider);
      ref.invalidate(providerProfilesProvider);
      ref.invalidate(usageSummaryProvider);
      ref.invalidate(localBackupsProvider);
      ref.invalidate(storageReportProvider);

      if (!mounted) return;
      final conflictText =
          report.conflicts > 0 ? '，保留冲突副本 ${report.conflicts} 项' : '';
      final profileHint =
          restoredProfiles > 0
              ? '（已恢复 $restoredProfiles 个接口配置，请按需补填 API Key）'
              : '';
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            '恢复完成：新增 ${report.added}、更新 ${report.updated}、跳过 ${report.skipped}$conflictText$profileHint',
          ),
        ),
      );
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'restore_backup',
        error: err,
        contextSummary: '恢复备份失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '恢复备份失败，请确认备份文件完好后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() => _isRestoring = false);
      }
    }
  }

  Future<bool> _confirmReplaceDialog() async {
    final result = await showDialog<bool>(
      context: context,
      builder: (_) => const _ConfirmReplaceBackupDialog(),
    );
    return result == true;
  }

  Future<void> _deleteBackup(LocalBackupItemDto item) async {
    final messenger = ScaffoldMessenger.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder:
          (ctx) => AlertDialog(
            title: const Text('删除备份'),
            content: Text('确定删除“${item.name}”吗？此操作无法撤销。'),
            actions: <Widget>[
              TextButton(
                onPressed: () => Navigator.of(ctx).pop(false),
                child: const Text('取消'),
              ),
              DuskPillButton(
                label: '删除',
                variant: DuskPillButtonVariant.danger,
                onPressed: () => Navigator.of(ctx).pop(true),
              ),
            ],
          ),
    );
    if (confirmed != true || !mounted) return;
    try {
      await ref.read(backupStorageRepositoryProvider).deleteLocalBackups(
        <String>[item.path],
      );
      if (!mounted) return;
      ref.invalidate(localBackupsProvider);
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'delete_backup',
        error: err,
        contextSummary: '删除备份失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '删除备份失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _updateAutoPolicy(AutoBackupPolicyDto next) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      await ref.read(backupStorageRepositoryProvider).setAutoBackupPolicy(next);
      if (!mounted) return;
      setState(() => _draftKeepCount = null);
      ref.invalidate(autoBackupPolicyProvider);
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'update_auto_backup_policy',
        error: err,
        contextSummary: '更新自动备份设置失败',
      );
      if (!mounted) return;
      setState(() => _draftKeepCount = null);
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '保存自动备份设置失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final galleryAsync = ref.watch(galleryProvider);
    final policyAsync = ref.watch(autoBackupPolicyProvider);
    final localBackupsAsync = ref.watch(localBackupsProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final progressRatio =
        _progressTotal > 0
            ? (_progressDone / _progressTotal).clamp(0.0, 1.0)
            : null;

    return DuskSubPageScaffold(
      title: '备份与恢复',
      backTooltip: '返回设置',
      onBack: () => context.go(AppRoutes.settings),
      body: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskFloatingTopBar.contentTopPadding(context),
          DuskSpacing.pagePaddingHorizontal,
          bottomPadding,
        ),
        children: <Widget>[
          Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  _sectionLabel(colors, '创建备份 (.dtbak)'),
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space4),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '选择要打包的数据范围。备份不会包含任何 API Key 或密钥凭据。',
                          style: DuskTypography.bodyCompact(
                            colors.textSecondary,
                          ),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            _scopeChip('角色卡', _includeCharacters, (v) {
                              setState(() => _includeCharacters = v);
                            }),
                            _scopeChip('用户人设', _includePersonas, (v) {
                              setState(() => _includePersonas = v);
                            }),
                            _scopeChip('世界书', _includeWorldInfo, (v) {
                              setState(() => _includeWorldInfo = v);
                            }),
                            _scopeChip('预设', _includePresets, (v) {
                              setState(() => _includePresets = v);
                            }),
                            _scopeChip('对话记录', _includeChats, (v) {
                              setState(() => _includeChats = v);
                            }),
                            _scopeChip('图片附件', _includeBlobs, (v) {
                              setState(() => _includeBlobs = v);
                            }),
                            _scopeChip('用量记录', _includeUsage, (v) {
                              setState(() => _includeUsage = v);
                            }),
                            _scopeChip('外观设置', _includeSettings, (v) {
                              setState(() => _includeSettings = v);
                            }),
                            _scopeChip('接口配置(无Key)', _includeProviderProfiles, (
                              v,
                            ) {
                              setState(() => _includeProviderProfiles = v);
                            }),
                          ],
                        ),
                        if (_includeCharacters) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space2),
                          SwitchListTile.adaptive(
                            contentPadding: EdgeInsets.zero,
                            title: Text(
                              '仅导出指定角色卡',
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                            ),
                            value: _limitCharacters,
                            onChanged: (v) {
                              setState(() => _limitCharacters = v);
                            },
                          ),
                          if (_limitCharacters)
                            galleryAsync.when(
                              data:
                                  (chars) =>
                                      chars.isEmpty
                                          ? Text(
                                            '暂无角色卡',
                                            style: DuskTypography.caption(
                                              colors.textMuted,
                                            ),
                                          )
                                          : Wrap(
                                            spacing: DuskSpacing.space2,
                                            runSpacing: DuskSpacing.space1,
                                            children:
                                                chars.map((c) {
                                                  final selected =
                                                      _selectedCharacterIds
                                                          .contains(c.id);
                                                  return DuskOptionPill(
                                                    label: c.name,
                                                    selected: selected,
                                                    onTap: () {
                                                      setState(() {
                                                        if (selected) {
                                                          _selectedCharacterIds
                                                              .remove(c.id);
                                                        } else {
                                                          _selectedCharacterIds
                                                              .add(c.id);
                                                        }
                                                      });
                                                    },
                                                  );
                                                }).toList(),
                                          ),
                              loading: () => const LinearProgressIndicator(),
                              error:
                                  (e, _) => Text(
                                    formatUserFriendlyError(
                                      e,
                                      fallback: '角色列表加载失败，请稍后重试。',
                                    ),
                                    style: DuskTypography.caption(
                                      colors.semanticDanger,
                                    ),
                                  ),
                            ),
                        ],
                        if (_isCreating) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space3),
                          LinearProgressIndicator(value: progressRatio),
                          const SizedBox(height: DuskSpacing.space1),
                          Text(
                            _progressTotal > 0
                                ? '${_progressStage ?? '打包中'} ($_progressDone/$_progressTotal)'
                                : (_progressStage ?? '打包中…'),
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                        ],
                        const SizedBox(height: DuskSpacing.space4),
                        Row(
                          children: <Widget>[
                            Expanded(
                              child: DuskPillButton(
                                key: const Key('backup_create_button'),
                                label: _isCreating ? '正在打包…' : '立即备份',
                                icon: Icons.archive_outlined,
                                isLoading: _isCreating,
                                expanded: true,
                                onPressed: _isCreating ? null : _createBackup,
                              ),
                            ),
                            const SizedBox(width: DuskSpacing.space2),
                            Expanded(
                              child: DuskPillButton(
                                key: const Key('backup_import_button'),
                                label: _isRestoring ? '正在恢复…' : '从文件恢复',
                                icon: Icons.unarchive_outlined,
                                variant: DuskPillButtonVariant.secondary,
                                isLoading: _isRestoring,
                                expanded: true,
                                onPressed:
                                    _isRestoring ? null : _pickAndRestore,
                              ),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  _sectionLabel(colors, '自动备份策略'),
                  policyAsync.when(
                    data:
                        (policy) => SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space4),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: <Widget>[
                              SwitchListTile.adaptive(
                                key: const Key('backup_auto_switch'),
                                contentPadding: EdgeInsets.zero,
                                title: Text(
                                  '开启定时自动备份',
                                  style: DuskTypography.subtitle(
                                    colors.textPrimary,
                                  ),
                                ),
                                subtitle: Text(
                                  policy.lastRunAt == null
                                      ? '尚未执行过自动备份'
                                      : '上次备份：${policy.lastRunAt}',
                                  style: DuskTypography.caption(
                                    colors.textSecondary,
                                  ),
                                ),
                                value: policy.enabled,
                                onChanged:
                                    (enabled) => _updateAutoPolicy(
                                      AutoBackupPolicyDto(
                                        enabled: enabled,
                                        interval: policy.interval,
                                        keep: policy.keep,
                                        lastRunAt: policy.lastRunAt,
                                      ),
                                    ),
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                              Wrap(
                                spacing: DuskSpacing.space2,
                                runSpacing: DuskSpacing.space2,
                                children: <Widget>[
                                  DuskOptionPill(
                                    label: '每天',
                                    selected: policy.interval == 'daily',
                                    onTap:
                                        () => _updateAutoPolicy(
                                          AutoBackupPolicyDto(
                                            enabled: policy.enabled,
                                            interval: 'daily',
                                            keep: policy.keep,
                                            lastRunAt: policy.lastRunAt,
                                          ),
                                        ),
                                  ),
                                  DuskOptionPill(
                                    label: '每周',
                                    selected: policy.interval == 'weekly',
                                    onTap:
                                        () => _updateAutoPolicy(
                                          AutoBackupPolicyDto(
                                            enabled: policy.enabled,
                                            interval: 'weekly',
                                            keep: policy.keep,
                                            lastRunAt: policy.lastRunAt,
                                          ),
                                        ),
                                  ),
                                ],
                              ),
                              const SizedBox(height: DuskSpacing.space3),
                              Row(
                                children: <Widget>[
                                  Text(
                                    '保留份数：${(_draftKeepCount ?? policy.keep).clamp(1, 20)}',
                                    style: DuskTypography.bodyCompact(
                                      colors.textPrimary,
                                    ),
                                  ),
                                  Expanded(
                                    child: Slider(
                                      value:
                                          (_draftKeepCount ?? policy.keep)
                                              .clamp(1, 20)
                                              .toDouble(),
                                      min: 1,
                                      max: 20,
                                      divisions: 19,
                                      onChanged:
                                          (v) => setState(
                                            () => _draftKeepCount = v.round(),
                                          ),
                                      onChangeEnd:
                                          (v) => _updateAutoPolicy(
                                            AutoBackupPolicyDto(
                                              enabled: policy.enabled,
                                              interval: policy.interval,
                                              keep: v.round(),
                                              lastRunAt: policy.lastRunAt,
                                            ),
                                          ),
                                    ),
                                  ),
                                ],
                              ),
                            ],
                          ),
                        ),
                    loading:
                        () => const SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: EdgeInsets.all(DuskSpacing.space4),
                          child: LinearProgressIndicator(),
                        ),
                    error:
                        (err, _) => SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space4),
                          child: Text(
                            formatUserFriendlyError(
                              err,
                              fallback: '自动备份设置读取失败，请稍后重试。',
                            ),
                            style: DuskTypography.bodyCompact(
                              colors.semanticDanger,
                            ),
                          ),
                        ),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  _sectionLabel(colors, '本机备份'),
                  localBackupsAsync.when(
                    data: (items) {
                      if (items.isEmpty) {
                        return SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space5),
                          child: Center(
                            child: Text(
                              '暂无本地备份，点击上方“立即备份”创建第一份快照。',
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                              textAlign: TextAlign.center,
                            ),
                          ),
                        );
                      }
                      return SquircleCard(
                        borderRadius: DuskRadius.lg,
                        padding: EdgeInsets.zero,
                        child: Column(
                          children: <Widget>[
                            for (var i = 0; i < items.length; i++) ...<Widget>[
                              if (i > 0)
                                Divider(height: 1, color: colors.borderSubtle),
                              _BackupItemTile(
                                item: items[i],
                                onRestore:
                                    () => _inspectAndConfirmRestore(
                                      items[i].path,
                                    ),
                                onShare: () => _shareFile(items[i].path),
                                onSaveCopy:
                                    () =>
                                        _saveCopy(items[i].path, items[i].name),
                                onDelete: () => _deleteBackup(items[i]),
                              ),
                            ],
                          ],
                        ),
                      );
                    },
                    loading:
                        () => const SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: EdgeInsets.all(DuskSpacing.space4),
                          child: LinearProgressIndicator(),
                        ),
                    error:
                        (err, _) => SquircleCard(
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.all(DuskSpacing.space4),
                          child: Column(
                            children: <Widget>[
                              Text(
                                formatUserFriendlyError(
                                  err,
                                  fallback: '加载备份列表失败，请稍后重试。',
                                ),
                                style: DuskTypography.bodyCompact(
                                  colors.semanticDanger,
                                ),
                              ),
                              const SizedBox(height: DuskSpacing.space2),
                              DuskPillButton(
                                label: '重试',
                                variant: DuskPillButtonVariant.subtle,
                                onPressed:
                                    () => ref.invalidate(localBackupsProvider),
                              ),
                            ],
                          ),
                        ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _scopeChip(String label, bool selected, ValueChanged<bool> onChanged) {
    return DuskOptionPill(
      label: label,
      selected: selected,
      onTap: () => onChanged(!selected),
    );
  }

  Widget _sectionLabel(DuskThemeColors colors, String text) {
    return Padding(
      padding: const EdgeInsets.only(
        left: DuskSpacing.space2,
        bottom: DuskSpacing.space2,
      ),
      child: Text(
        text,
        style: DuskTypography.caption(
          colors.textSecondary,
        ).copyWith(fontWeight: FontWeight.w600),
      ),
    );
  }
}

class _BackupItemTile extends StatelessWidget {
  const _BackupItemTile({
    required this.item,
    required this.onRestore,
    required this.onShare,
    required this.onSaveCopy,
    required this.onDelete,
  });

  final LocalBackupItemDto item;
  final VoidCallback onRestore;
  final VoidCallback onShare;
  final VoidCallback onSaveCopy;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space1,
      ),
      leading: Icon(
        item.isAuto ? Icons.schedule_rounded : Icons.inventory_2_outlined,
        color: colors.brandPrimary,
      ),
      title: Text(
        item.name,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: DuskTypography.subtitle(colors.textPrimary),
      ),
      subtitle: Text(
        '${_formatBytes(item.sizeBytes.toInt())} · ${item.createdAt}${item.isAuto ? ' · 自动' : ''}',
        style: DuskTypography.caption(colors.textSecondary),
      ),
      trailing: DuskPopupMenuButton<String>(
        tooltip: '备份操作',
        icon: Icon(Icons.more_vert_rounded, color: colors.textSecondary),
        onSelected: (value) {
          switch (value) {
            case 'restore':
              onRestore();
            case 'share':
              onShare();
            case 'save':
              onSaveCopy();
            case 'delete':
              onDelete();
          }
        },
        items: const <DuskMenuItem<String>>[
          DuskMenuItem(
            value: 'restore',
            label: '检查并恢复',
            icon: Icons.restore_rounded,
          ),
          DuskMenuItem(value: 'share', label: '分享', icon: Icons.share_outlined),
          DuskMenuItem(
            value: 'save',
            label: '另存副本',
            icon: Icons.save_alt_rounded,
          ),
          DuskMenuItem(
            value: 'delete',
            label: '删除',
            icon: Icons.delete_outline_rounded,
            isDanger: true,
            dividerBefore: true,
          ),
        ],
      ),
    );
  }
}

class _RestoreInspectSheet extends StatelessWidget {
  const _RestoreInspectSheet({required this.manifest});

  final BackupManifestDto manifest;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final c = manifest.counts;
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space5),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Text('备份清单预览', style: DuskTypography.title(colors.textPrimary)),
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '来源版本：${manifest.appVersion}+${manifest.build} · 创建于 ${manifest.createdAt}',
              style: DuskTypography.caption(colors.textSecondary),
            ),
            const SizedBox(height: DuskSpacing.space3),
            SquircleCard(
              borderRadius: DuskRadius.md,
              padding: const EdgeInsets.all(DuskSpacing.space3),
              child: Text(
                '角色 ${c.characters} · 人设 ${c.personas} · 世界书 ${c.worldInfo} · '
                '预设 ${c.presets} · 对话 ${c.chats} · 附件 ${c.blobs} · 用量文件 ${c.usageFiles}',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
            ),
            const SizedBox(height: DuskSpacing.space4),
            Text(
              '请选择恢复模式：',
              style: DuskTypography.subtitle(colors.textPrimary),
            ),
            const SizedBox(height: DuskSpacing.space2),
            DuskPillButton(
              key: const Key('backup_restore_merge_button'),
              label: '合并恢复（推荐，保留冲突副本）',
              icon: Icons.merge_rounded,
              expanded: true,
              onPressed: () => Navigator.of(context).pop(RestoreModeDto.merge),
            ),
            const SizedBox(height: DuskSpacing.space2),
            DuskPillButton(
              key: const Key('backup_restore_replace_button'),
              label: '覆盖恢复（先备份当前快照）',
              icon: Icons.restore_page_outlined,
              variant: DuskPillButtonVariant.danger,
              expanded: true,
              onPressed:
                  () => Navigator.of(context).pop(RestoreModeDto.replace),
            ),
            const SizedBox(height: DuskSpacing.space2),
            TextButton(
              onPressed: () => Navigator.of(context).pop(),
              child: const Text('取消'),
            ),
          ],
        ),
      ),
    );
  }
}

class _ConfirmReplaceBackupDialog extends StatefulWidget {
  const _ConfirmReplaceBackupDialog();

  @override
  State<_ConfirmReplaceBackupDialog> createState() =>
      _ConfirmReplaceBackupDialogState();
}

class _ConfirmReplaceBackupDialogState
    extends State<_ConfirmReplaceBackupDialog> {
  final TextEditingController _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ready = _controller.text.trim() == '恢复';
    return AlertDialog(
      title: const Text('确认覆盖恢复'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          const Text('覆盖恢复会先自动创建一份当前数据快照以便回滚，然后用备份内容替换本地库。请输入“恢复”以继续：'),
          const SizedBox(height: DuskSpacing.space3),
          TextField(
            key: const Key('backup_replace_confirm_input'),
            controller: _controller,
            decoration: const InputDecoration(hintText: '输入：恢复'),
            onChanged: (_) => setState(() {}),
          ),
        ],
      ),
      actions: <Widget>[
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('取消'),
        ),
        DuskPillButton(
          key: const Key('backup_replace_confirm_button'),
          label: '确认恢复',
          variant: DuskPillButtonVariant.danger,
          onPressed: ready ? () => Navigator.of(context).pop(true) : null,
        ),
      ],
    );
  }
}

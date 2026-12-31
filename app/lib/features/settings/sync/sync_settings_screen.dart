import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_count_badge.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Multi-device sync configuration, capability probing, live progress, and
/// synced device management screen (`/settings/sync`).
class SyncSettingsScreen extends ConsumerStatefulWidget {
  const SyncSettingsScreen({super.key});

  @override
  ConsumerState<SyncSettingsScreen> createState() => _SyncSettingsScreenState();
}

class _SyncSettingsScreenState extends ConsumerState<SyncSettingsScreen> {
  late final TextEditingController _endpointCtrl;
  late final TextEditingController _prefixCtrl;
  late final TextEditingController _bucketCtrl;
  late final TextEditingController _regionCtrl;
  late final TextEditingController _usernameCtrl;
  late final TextEditingController _secretCtrl;
  late final TextEditingController _deviceNameCtrl;

  SyncTemplateId? _selectedTemplateId;
  SyncProtocolDto _protocol = SyncProtocolDto.webDav;
  WebDavAuthSchemeDto _authScheme = WebDavAuthSchemeDto.basic;
  bool _pathStyle = false;
  bool _obscureSecret = true;
  bool _isSaving = false;
  String? _revokingDeviceId;
  String? _templateHint;

  @override
  void initState() {
    super.initState();
    final config = ref.read(syncControllerProvider).config;
    _endpointCtrl = TextEditingController(text: config.endpoint);
    _prefixCtrl = TextEditingController(text: config.rootPrefix);
    _bucketCtrl = TextEditingController(text: config.bucket ?? '');
    _regionCtrl = TextEditingController(text: config.region ?? '');
    _usernameCtrl = TextEditingController(text: config.usernameOrAccessKeyId);
    _secretCtrl = TextEditingController();
    _deviceNameCtrl = TextEditingController(text: config.deviceName);
    _selectedTemplateId = config.templateId;
    _protocol = config.protocol;
    _authScheme = config.authScheme;
    _pathStyle = config.pathStyle;
    if (_selectedTemplateId != null) {
      for (final tpl in kSyncEndpointTemplates) {
        if (tpl.id == _selectedTemplateId) {
          _templateHint = tpl.helperHint;
          break;
        }
      }
    }
  }

  @override
  void dispose() {
    _endpointCtrl.dispose();
    _prefixCtrl.dispose();
    _bucketCtrl.dispose();
    _regionCtrl.dispose();
    _usernameCtrl.dispose();
    _secretCtrl.dispose();
    _deviceNameCtrl.dispose();
    super.dispose();
  }

  SyncSettingsConfig _buildDraftConfig() {
    final base = ref.read(syncControllerProvider).config;
    return base.copyWith(
      templateId: _selectedTemplateId,
      protocol: _protocol,
      endpoint: _endpointCtrl.text.trim(),
      rootPrefix:
          _prefixCtrl.text.trim().isEmpty
              ? 'DuskTavern'
              : _prefixCtrl.text.trim(),
      usernameOrAccessKeyId: _usernameCtrl.text.trim(),
      authScheme: _authScheme,
      region: _regionCtrl.text.trim().isEmpty ? null : _regionCtrl.text.trim(),
      bucket: _bucketCtrl.text.trim().isEmpty ? null : _bucketCtrl.text.trim(),
      pathStyle: _pathStyle,
      deviceName: _deviceNameCtrl.text.trim(),
    );
  }

  void _applyTemplate(SyncEndpointTemplate template) {
    setState(() {
      _selectedTemplateId = template.id;
      _protocol = template.protocol;
      _authScheme = template.authScheme;
      _pathStyle = template.pathStyle;
      _endpointCtrl.text = template.endpoint;
      _prefixCtrl.text = template.rootPrefix;
      _regionCtrl.text = template.region ?? '';
      _bucketCtrl.text = template.bucket ?? '';
      _templateHint = template.helperHint;
    });
    ref.read(syncControllerProvider.notifier).clearProbeFeedback();
  }

  Future<void> _saveConfig() async {
    if (_isSaving) return;
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _isSaving = true);
    try {
      final secretText = _secretCtrl.text.trim();
      await ref
          .read(syncControllerProvider.notifier)
          .saveConfig(
            _buildDraftConfig(),
            secret: secretText.isEmpty ? null : secretText,
          );
      if (!mounted) return;
      _secretCtrl.clear();
      messenger.showSnackBar(const SnackBar(content: Text('同步配置已安全保存')));
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'sync',
        action: 'save_config',
        error: err,
        contextSummary: '保存同步配置失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '保存同步配置失败，请检查填写内容后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() => _isSaving = false);
      }
    }
  }

  Future<void> _clearSecret() async {
    if (_isSaving) return;
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _isSaving = true);
    try {
      await ref.read(syncControllerProvider.notifier).clearSecret();
      if (!mounted) return;
      _secretCtrl.clear();
      messenger.showSnackBar(const SnackBar(content: Text('已清除本机保存的同步密钥')));
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'sync',
        action: 'clear_secret',
        error: err,
        contextSummary: '清除同步密钥失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '清除密钥失败，请稍后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() => _isSaving = false);
      }
    }
  }

  Future<void> _probeConnection() async {
    FocusScope.of(context).unfocus();
    await ref
        .read(syncControllerProvider.notifier)
        .probeConnection(
          draftConfig: _buildDraftConfig(),
          draftSecret: _secretCtrl.text,
        );
  }

  void _onDraftChanged() {
    setState(() {});
  }

  void _selectProtocol(SyncProtocolDto next) {
    if (_protocol == next) return;
    setState(() {
      _protocol = next;
      _selectedTemplateId = null;
      _templateHint = null;
    });
    ref.read(syncControllerProvider.notifier).clearProbeFeedback();
  }

  Future<void> _confirmRevokeDevice(SyncDeviceDto device) async {
    if (_revokingDeviceId != null) return;
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder:
          (ctx) => AlertDialog(
            backgroundColor: colors.surfaceElevated2,
            shape: DuskRadius.squircle(DuskRadius.lg),
            title: Text(
              '移除旧设备',
              style: DuskTypography.title(colors.textPrimary),
            ),
            content: Text(
              '确定移除「${device.deviceName}」吗？\n\n移除后，该旧设备下次重新连接时将自动完整核对数据。',
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
            actions: <Widget>[
              TextButton(
                onPressed: () => Navigator.of(ctx).pop(false),
                child: const Text('取消'),
              ),
              TextButton(
                onPressed: () => Navigator.of(ctx).pop(true),
                style: TextButton.styleFrom(
                  foregroundColor: colors.semanticDanger,
                ),
                child: const Text('确认移除'),
              ),
            ],
          ),
    );
    if (confirmed != true || !mounted) return;

    final messenger = ScaffoldMessenger.of(context);
    setState(() => _revokingDeviceId = device.deviceId);
    try {
      await ref
          .read(syncDevicesProvider.notifier)
          .revokeDevice(device.deviceId);
      if (!mounted) return;
      messenger.showSnackBar(const SnackBar(content: Text('已移除旧设备记录')));
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'sync',
        action: 'revoke_device',
        error: err,
        contextSummary: '移除旧设备失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '移除旧设备失败，请检查网络后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() => _revokingDeviceId = null);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final syncState = ref.watch(syncControllerProvider);
    final devicesAsync = ref.watch(syncDevicesProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return DuskSubPageScaffold(
      title: '多端同步',
      backTooltip: '返回设置',
      onBack:
          () =>
              context.canPop() ? context.pop() : context.go(AppRoutes.settings),
      body: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space3,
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
                  _sectionLabel(colors, '同步进度'),
                  _buildProgressCard(colors, syncState),
                  const SizedBox(height: DuskSpacing.space4),
                  _sectionLabel(colors, '冲突处理'),
                  _buildConflictCenterCard(colors),
                  const SizedBox(height: DuskSpacing.space4),
                  _sectionLabel(colors, '快捷服务模板'),
                  _buildTemplatesCard(colors),
                  const SizedBox(height: DuskSpacing.space4),
                  _sectionLabel(colors, '服务与凭据配置'),
                  _buildConfigCard(colors, syncState),
                  const SizedBox(height: DuskSpacing.space4),
                  _sectionLabel(colors, '自动同步策略'),
                  _buildAutoSyncCard(colors, syncState.config),
                  const SizedBox(height: DuskSpacing.space4),
                  _sectionLabel(colors, '已同步设备'),
                  _buildDevicesCard(colors, devicesAsync),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildTemplatesCard(DuskThemeColors colors) {
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(
            '选择常用网盘或对象存储，快速填入默认连接参数。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          const SizedBox(height: DuskSpacing.space3),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              for (final template in kSyncEndpointTemplates)
                DuskOptionPill(
                  key: Key('sync_template_${template.id.name}'),
                  label: template.label,
                  selected: _selectedTemplateId == template.id,
                  onTap: () => _applyTemplate(template),
                ),
            ],
          ),
          if (_templateHint != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            Text(
              _templateHint!,
              style: DuskTypography.caption(colors.textMuted),
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildConfigCard(
    DuskThemeColors colors,
    SyncControllerState syncState,
  ) {
    // Only fall back to the persisted capability badge when the draft still points at the
    // saved endpoint; otherwise an unsaved draft would look like it was already probed.
    final draftConfig = _buildDraftConfig();
    final capMode =
        syncState.probeCapability?.recommendedMode ??
        (draftConfig.sameEndpointAs(syncState.config)
            ? syncState.config.lastCapabilityMode
            : null);

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskOptionPill(
                key: const Key('sync_protocol_webdav'),
                label: 'WebDAV',
                selected: _protocol == SyncProtocolDto.webDav,
                onTap: () => _selectProtocol(SyncProtocolDto.webDav),
              ),
              DuskOptionPill(
                key: const Key('sync_protocol_s3'),
                label: 'S3 对象存储',
                selected: _protocol == SyncProtocolDto.s3,
                onTap: () => _selectProtocol(SyncProtocolDto.s3),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space4),
          TextField(
            key: const Key('sync_endpoint_field'),
            controller: _endpointCtrl,
            keyboardType: TextInputType.url,
            textInputAction: TextInputAction.next,
            autocorrect: false,
            onChanged: (_) => _onDraftChanged(),
            decoration: const InputDecoration(
              labelText: '服务器地址',
              hintText: 'https://dav.example.com/dav/',
            ),
          ),
          const SizedBox(height: DuskSpacing.space3),
          TextField(
            key: const Key('sync_prefix_field'),
            controller: _prefixCtrl,
            textInputAction: TextInputAction.next,
            autocorrect: false,
            onChanged: (_) => _onDraftChanged(),
            decoration: const InputDecoration(
              labelText: '远端同步目录',
              hintText: 'DuskTavern',
            ),
          ),
          if (_protocol == SyncProtocolDto.s3) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('sync_bucket_field'),
              controller: _bucketCtrl,
              textInputAction: TextInputAction.next,
              autocorrect: false,
              onChanged: (_) => _onDraftChanged(),
              decoration: const InputDecoration(
                labelText: '存储桶名称',
                hintText: 'my-dusk-vault',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('sync_region_field'),
              controller: _regionCtrl,
              textInputAction: TextInputAction.next,
              autocorrect: false,
              onChanged: (_) => _onDraftChanged(),
              decoration: const InputDecoration(
                labelText: '地域标识（选填）',
                hintText: 'auto / us-east-1',
              ),
            ),
            const SizedBox(height: DuskSpacing.space2),
            SwitchListTile.adaptive(
              key: const Key('sync_path_style_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '路径模式访问',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              subtitle: Text(
                '自建 MinIO 等服务通常需要开启。',
                style: DuskTypography.caption(colors.textSecondary),
              ),
              value: _pathStyle,
              onChanged: (v) => setState(() => _pathStyle = v),
            ),
          ],
          const SizedBox(height: DuskSpacing.space3),
          TextField(
            key: const Key('sync_username_field'),
            controller: _usernameCtrl,
            textInputAction: TextInputAction.next,
            autocorrect: false,
            onChanged: (_) => _onDraftChanged(),
            decoration: InputDecoration(
              labelText:
                  _protocol == SyncProtocolDto.webDav ? '账号 / 用户名' : '访问标识',
            ),
          ),
          const SizedBox(height: DuskSpacing.space3),
          TextField(
            key: const Key('sync_secret_field'),
            controller: _secretCtrl,
            obscureText: _obscureSecret,
            enableSuggestions: false,
            autocorrect: false,
            textInputAction: TextInputAction.next,
            onChanged: (_) => _onDraftChanged(),
            decoration: InputDecoration(
              labelText:
                  _protocol == SyncProtocolDto.webDav ? '应用密码 / 令牌' : '访问密钥',
              hintText: syncState.hasSecret ? '已保存密钥，留空则保持不变' : '请输入密码或密钥',
              helperText: '仅保存在本机系统安全存储中，不会写入同步目录或日志。',
              helperMaxLines: 2,
              suffixIcon: IconButton(
                tooltip: _obscureSecret ? '显示密钥' : '隐藏密钥',
                icon: Icon(
                  _obscureSecret
                      ? Icons.visibility_outlined
                      : Icons.visibility_off_outlined,
                ),
                onPressed:
                    () => setState(() => _obscureSecret = !_obscureSecret),
              ),
            ),
          ),
          if (syncState.hasSecret) ...<Widget>[
            Align(
              alignment: Alignment.centerRight,
              child: TextButton(
                key: const Key('sync_clear_secret_button'),
                onPressed: _isSaving ? null : _clearSecret,
                child: const Text('清除已存密钥'),
              ),
            ),
          ],
          const SizedBox(height: DuskSpacing.space2),
          TextField(
            key: const Key('sync_device_name_field'),
            controller: _deviceNameCtrl,
            textInputAction: TextInputAction.done,
            onChanged: (_) => _onDraftChanged(),
            decoration: InputDecoration(
              labelText: '本机设备名称',
              hintText: defaultLocalDeviceName(),
            ),
          ),
          if (!draftConfig.sameEndpointAs(syncState.config) ||
              _secretCtrl.text.trim().isNotEmpty) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '配置有未保存修改，请先保存后再执行同步。',
              style: DuskTypography.caption(colors.semanticWarning),
            ),
          ],
          if (capMode != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            _CapabilityBadge(mode: capMode),
          ],
          if (syncState.probeErrorMessage != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            Text(
              syncState.probeErrorMessage!,
              key: const Key('sync_probe_error'),
              style: DuskTypography.caption(colors.semanticDanger),
            ),
          ],
          const SizedBox(height: DuskSpacing.space4),
          Wrap(
            spacing: DuskSpacing.space3,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: const Key('sync_save_button'),
                label: '保存配置',
                icon: Icons.save_outlined,
                isLoading: _isSaving,
                onPressed: _saveConfig,
              ),
              DuskPillButton(
                key: const Key('sync_probe_button'),
                label: '测试连接',
                icon: Icons.wifi_tethering_rounded,
                variant: DuskPillButtonVariant.subtle,
                isLoading: syncState.isProbing,
                onPressed: _probeConnection,
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildProgressCard(
    DuskThemeColors colors,
    SyncControllerState syncState,
  ) {
    final running = syncState.isRunning;
    final stats = syncState.lastStats;
    final lastSyncedAt = syncState.config.lastSyncedAt;

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  formatSyncPhaseLabel(syncState.phase),
                  key: const Key('sync_phase_label'),
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
              ),
              if (running && syncState.total > 0)
                Text(
                  '${syncState.done} / ${syncState.total}',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
            ],
          ),
          if (running) ...<Widget>[
            const SizedBox(height: DuskSpacing.space3),
            LinearProgressIndicator(
              value: syncState.progressRatio,
              borderRadius: BorderRadius.circular(999),
            ),
          ],
          if (lastSyncedAt != null && !running) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '上次同步：${formatSyncTimestampLabel(lastSyncedAt)}',
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ],
          if (stats != null && !running) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '用时 ${formatSyncDuration(stats.durationMs)} · '
              '接收 ${stats.pulledEntities + stats.pulledBlobs} 项 · '
              '上传 ${stats.pushedEntities + stats.pushedBlobs} 项 · '
              '合并对话 ${stats.mergedChats} 条',
              key: const Key('sync_stats_summary'),
              style: DuskTypography.caption(colors.textSecondary),
            ),
            if (stats.readOnlyMode) ...<Widget>[
              const SizedBox(height: DuskSpacing.space1),
              Text(
                '当前处于只读保护模式，仅接收远端更新。',
                style: DuskTypography.caption(colors.semanticWarning),
              ),
            ],
          ],
          if (syncState.detectedConflicts > 0) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              '检测到 ${syncState.detectedConflicts} 个冲突副本，已为你安全保留。',
              style: DuskTypography.caption(colors.semanticWarning),
            ),
          ],
          if (syncState.lastErrorMessage != null) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              syncState.lastErrorMessage!,
              key: const Key('sync_error_message'),
              style: DuskTypography.caption(colors.semanticDanger),
            ),
          ],
          const SizedBox(height: DuskSpacing.space4),
          Row(
            children: <Widget>[
              if (running)
                DuskPillButton(
                  key: const Key('sync_cancel_button'),
                  label: '取消同步',
                  icon: Icons.stop_rounded,
                  variant: DuskPillButtonVariant.danger,
                  onPressed:
                      () =>
                          ref
                              .read(syncControllerProvider.notifier)
                              .cancelActiveSync(),
                )
              else
                DuskPillButton(
                  key: const Key('sync_now_button'),
                  label: '立即同步',
                  icon: Icons.sync_rounded,
                  onPressed:
                      () =>
                          ref
                              .read(syncControllerProvider.notifier)
                              .startManualSync(),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildConflictCenterCard(DuskThemeColors colors) {
    final unresolved = ref.watch(unresolvedConflictCountProvider);
    return SquircleCard(
      key: const Key('sync_conflict_card'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            children: <Widget>[
              Icon(
                unresolved > 0
                    ? Icons.warning_amber_rounded
                    : Icons.check_circle_outline_rounded,
                color:
                    unresolved > 0
                        ? colors.semanticWarning
                        : colors.semanticSuccess,
                size: 22,
              ),
              const SizedBox(width: DuskSpacing.space3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      unresolved > 0 ? '有 $unresolved 项冲突待处理' : '当前没有待处理冲突',
                      key: const Key('sync_conflict_summary'),
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      '两份不同修改都会安全保留，由你决定保留哪一份。',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                  ],
                ),
              ),
              if (unresolved > 0) ...<Widget>[
                const SizedBox(width: DuskSpacing.space2),
                DuskCountBadge(
                  key: const Key('sync_conflict_badge'),
                  count: unresolved,
                ),
              ],
            ],
          ),
          const SizedBox(height: DuskSpacing.space3),
          Align(
            alignment: Alignment.centerRight,
            child: DuskPillButton(
              key: const Key('sync_open_conflict_center'),
              label: '前往冲突中心',
              icon: Icons.compare_arrows_rounded,
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => context.go(AppRoutes.settingsSyncConflicts),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildAutoSyncCard(DuskThemeColors colors, SyncSettingsConfig config) {
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space2,
      ),
      child: Column(
        children: <Widget>[
          SwitchListTile.adaptive(
            key: const Key('sync_auto_startup_switch'),
            contentPadding: EdgeInsets.zero,
            title: Text(
              '启动应用时自动同步',
              style: DuskTypography.subtitle(colors.textPrimary),
            ),
            subtitle: Text(
              '打开应用后自动在后台检查并同步最新数据。',
              style: DuskTypography.caption(colors.textSecondary),
            ),
            value: config.autoSyncOnStartup,
            onChanged:
                (v) => ref
                    .read(syncControllerProvider.notifier)
                    .updateAutoSync(onStartup: v),
          ),
          Divider(height: 1, color: colors.borderSubtle),
          SwitchListTile.adaptive(
            key: const Key('sync_auto_reply_switch'),
            contentPadding: EdgeInsets.zero,
            title: Text(
              '回复完成后自动同步',
              style: DuskTypography.subtitle(colors.textPrimary),
            ),
            subtitle: Text(
              '回复保存且短暂空闲后，自动在后台同步更新。',
              style: DuskTypography.caption(colors.textSecondary),
            ),
            value: config.autoSyncAfterReply,
            onChanged:
                (v) => ref
                    .read(syncControllerProvider.notifier)
                    .updateAutoSync(afterReply: v),
          ),
        ],
      ),
    );
  }

  Widget _buildDevicesCard(
    DuskThemeColors colors,
    AsyncValue<List<SyncDeviceDto>> devicesAsync,
  ) {
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  '管理已参与同步的设备。移除旧设备后，若其再次连接将自动完整核对数据。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ),
              IconButton(
                tooltip: '刷新设备列表',
                onPressed:
                    () => ref.read(syncDevicesProvider.notifier).refresh(),
                icon: Icon(Icons.refresh_rounded, color: colors.textSecondary),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space2),
          devicesAsync.when(
            data: (devices) {
              if (devices.isEmpty) {
                return Padding(
                  padding: const EdgeInsets.symmetric(
                    vertical: DuskSpacing.space3,
                  ),
                  child: Text(
                    '暂无已同步设备记录。',
                    style: DuskTypography.bodyCompact(colors.textMuted),
                    textAlign: TextAlign.center,
                  ),
                );
              }
              return Column(
                children: <Widget>[
                  for (var i = 0; i < devices.length; i++) ...<Widget>[
                    if (i > 0) Divider(height: 1, color: colors.borderSubtle),
                    _DeviceRow(
                      device: devices[i],
                      isRevoking: _revokingDeviceId == devices[i].deviceId,
                      onRevoke: () => _confirmRevokeDevice(devices[i]),
                    ),
                  ],
                ],
              );
            },
            loading:
                () => Padding(
                  padding: const EdgeInsets.symmetric(
                    vertical: DuskSpacing.space3,
                  ),
                  child: LinearProgressIndicator(
                    borderRadius: BorderRadius.circular(999),
                  ),
                ),
            error:
                (err, _) => Column(
                  children: <Widget>[
                    Text(
                      formatUserFriendlyError(err, fallback: '加载设备列表失败，请稍后重试。'),
                      style: DuskTypography.caption(colors.semanticDanger),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    DuskPillButton(
                      label: '重试',
                      variant: DuskPillButtonVariant.subtle,
                      onPressed:
                          () =>
                              ref.read(syncDevicesProvider.notifier).refresh(),
                    ),
                  ],
                ),
          ),
        ],
      ),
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

class _CapabilityBadge extends StatelessWidget {
  const _CapabilityBadge({required this.mode});

  final SyncConcurrencyModeDto mode;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final (label, isStandard) = formatCapabilityBadge(mode);
    final tint = isStandard ? colors.semanticSuccess : colors.semanticWarning;
    final bg =
        isStandard ? colors.semanticSuccessTint : colors.semanticWarningTint;

    return Container(
      key: const Key('sync_capability_badge'),
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space3,
        vertical: DuskSpacing.space2,
      ),
      decoration: ShapeDecoration(
        color: bg,
        shape: DuskRadius.pillShape(
          side: BorderSide(color: tint.withValues(alpha: 0.35)),
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Icon(
            isStandard
                ? Icons.verified_rounded
                : Icons.health_and_safety_outlined,
            size: 16,
            color: tint,
          ),
          const SizedBox(width: DuskSpacing.space2),
          Flexible(child: Text(label, style: DuskTypography.caption(tint))),
        ],
      ),
    );
  }
}

class _DeviceRow extends StatelessWidget {
  const _DeviceRow({
    required this.device,
    required this.onRevoke,
    this.isRevoking = false,
  });

  final SyncDeviceDto device;
  final VoidCallback onRevoke;
  final bool isRevoking;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final title =
        device.deviceName.trim().isEmpty ? '未命名设备' : device.deviceName;
    final tags = <String>[if (device.isLocal) '本机', if (device.revoked) '已移除'];
    final subtitleParts = <String>[
      if (device.lastSeenAt.trim().isNotEmpty)
        '最近同步：${formatSyncTimestampLabel(device.lastSeenAt)}',
      if (tags.isNotEmpty) tags.join(' · '),
    ];

    return Padding(
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space2),
      child: Row(
        children: <Widget>[
          Icon(
            device.revoked
                ? Icons.devices_other_outlined
                : Icons.devices_rounded,
            color: device.revoked ? colors.textMuted : colors.brandPrimary,
            size: 20,
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                if (subtitleParts.isNotEmpty)
                  Text(
                    subtitleParts.join(' · '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.caption(colors.textSecondary),
                  ),
              ],
            ),
          ),
          if (!device.isLocal && !device.revoked)
            TextButton(
              key: Key('sync_revoke_${device.deviceId}'),
              onPressed: isRevoking ? null : onRevoke,
              style: TextButton.styleFrom(
                foregroundColor: colors.semanticDanger,
              ),
              child: Text(isRevoking ? '移除中…' : '移除旧设备'),
            ),
        ],
      ),
    );
  }
}

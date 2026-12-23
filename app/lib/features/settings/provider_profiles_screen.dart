import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

class _ProviderEditorResult {
  const _ProviderEditorResult({
    required this.profile,
    this.apiKey,
    this.clearApiKey = false,
  });

  final ProviderProfile profile;
  final String? apiKey;
  final bool clearApiKey;
}

/// LLM provider endpoint & secure API key configuration screen under
/// `/settings/providers`.
class ProviderProfilesScreen extends ConsumerStatefulWidget {
  const ProviderProfilesScreen({super.key});

  @override
  ConsumerState<ProviderProfilesScreen> createState() =>
      _ProviderProfilesScreenState();
}

class _ProviderProfilesScreenState
    extends ConsumerState<ProviderProfilesScreen> {
  Future<void> _openProfileEditor({ProviderProfile? existing}) async {
    final currentList = switch (ref.read(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final result = await showDialog<_ProviderEditorResult>(
      context: context,
      builder:
          (dialogContext) => _ProviderProfileDialog(
            initial: existing,
            defaultWhenNew: currentList.isEmpty,
          ),
    );
    if (result == null || !mounted) {
      return;
    }
    try {
      await ref
          .read(providerProfilesProvider.notifier)
          .saveProfile(
            result.profile,
            apiKey: result.apiKey,
            clearApiKey: result.clearApiKey,
          );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('已保存模型端点「${result.profile.name}」')),
      );
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存失败：$error')));
    }
  }

  Future<void> _setDefault(String profileId) async {
    try {
      await ref.read(providerProfilesProvider.notifier).setDefault(profileId);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('设置默认端点失败：$error')));
    }
  }

  Future<void> _confirmDelete(ProviderProfile profile) async {
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '删除端点「${profile.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '将同时从系统安全存储中擦除该端点关联的 API Key。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('provider_delete_confirm_button'),
              label: '删除',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !mounted) {
      return;
    }
    try {
      await ref
          .read(providerProfilesProvider.notifier)
          .deleteProfile(profile.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('删除失败：$error')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final profilesAsync = ref.watch(providerProfilesProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return SafeArea(
      bottom: false,
      child: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space4,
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
                  Row(
                    children: <Widget>[
                      IconButton(
                        key: const Key('providers_back_button'),
                        tooltip: '返回设置',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed: () => context.go(AppRoutes.settings),
                        icon: Icon(
                          Icons.arrow_back_rounded,
                          color: colors.textPrimary,
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      Expanded(
                        child: Text(
                          '模型端点与 API 密钥',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                      DuskPillButton(
                        key: const Key('provider_create_button'),
                        label: '新增端点',
                        icon: Icons.add_rounded,
                        onPressed: () => _openProfileEditor(),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  SquircleCard(
                    borderRadius: DuskRadius.md,
                    color: Color.alphaBlend(
                      colors.semanticInfoTint,
                      colors.surfaceElevated1,
                    ),
                    borderColor: colors.borderStrong,
                    padding: const EdgeInsets.all(DuskSpacing.space4),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Icon(
                          Icons.verified_user_outlined,
                          color: colors.semanticInfo,
                          size: 20,
                        ),
                        const SizedBox(width: DuskSpacing.space3),
                        Expanded(
                          child: Text(
                            '安全边界：API Key 仅写入当前设备的系统安全存储（Android Keystore / Windows DPAPI / Linux libsecret），永不写入 vault/ 同步目录或日志。',
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  ..._buildBody(colors: colors, profilesAsync: profilesAsync),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _buildBody({
    required DuskThemeColors colors,
    required AsyncValue<List<ProviderProfile>> profilesAsync,
  }) {
    if (profilesAsync.isLoading && !profilesAsync.hasValue) {
      return const <Widget>[
        Padding(
          padding: EdgeInsets.symmetric(vertical: DuskSpacing.space8),
          child: Center(child: CircularProgressIndicator()),
        ),
      ];
    }

    if (profilesAsync.hasError && !profilesAsync.hasValue) {
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                '加载端点配置失败',
                style: DuskTypography.title(colors.semanticDanger),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '${profilesAsync.error}',
                style: DuskTypography.mono(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                key: const Key('provider_retry_button'),
                label: '重试',
                icon: Icons.refresh,
                variant: DuskPillButtonVariant.secondary,
                onPressed:
                    () => ref.read(providerProfilesProvider.notifier).refresh(),
              ),
            ],
          ),
        ),
      ];
    }

    final profiles = switch (profilesAsync) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };

    if (profiles.isEmpty) {
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space6),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Text('尚未配置模型端点', style: DuskTypography.title(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '支持 OpenAI 兼容接口、Google Gemini 与 Anthropic Claude 原生 SSE 流式协议。',
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                label: '添加第一个端点',
                icon: Icons.key_outlined,
                onPressed: () => _openProfileEditor(),
              ),
            ],
          ),
        ),
      ];
    }

    return <Widget>[
      for (final profile in profiles) ...<Widget>[
        SquircleCard(
          key: Key('provider_card_${profile.id}'),
          borderRadius: DuskRadius.md,
          padding: const EdgeInsets.all(DuskSpacing.space4),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Row(
                children: <Widget>[
                  Expanded(
                    child: Wrap(
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: DuskSpacing.space2,
                      runSpacing: DuskSpacing.space1,
                      children: <Widget>[
                        Text(
                          profile.name,
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        if (profile.isDefault)
                          _BadgePill(
                            label: '默认',
                            fg: colors.semanticSuccess,
                            tint: colors.semanticSuccessTint,
                          ),
                        _BadgePill(
                          label: ProviderProfile.protocolLabelFor(
                            profile.providerKind,
                          ),
                          fg: colors.brandSecondary,
                          tint: colors.brandTintSubtle,
                        ),
                      ],
                    ),
                  ),
                  _BadgePill(
                    label: profile.hasApiKey ? '已保存密钥' : '未配置密钥',
                    fg:
                        profile.hasApiKey
                            ? colors.semanticSuccess
                            : colors.semanticWarning,
                    tint:
                        profile.hasApiKey
                            ? colors.semanticSuccessTint
                            : colors.semanticWarningTint,
                  ),
                ],
              ),
              const SizedBox(height: DuskSpacing.space3),
              Text(
                'Endpoint: ${profile.baseUrl}',
                style: DuskTypography.mono(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space1),
              Text(
                'Model: ${profile.defaultModelId}',
                style: DuskTypography.mono(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space3),
              Wrap(
                spacing: DuskSpacing.space2,
                runSpacing: DuskSpacing.space2,
                children: <Widget>[
                  if (!profile.isDefault)
                    DuskPillButton(
                      key: Key('provider_set_default_${profile.id}'),
                      label: '设为默认',
                      variant: DuskPillButtonVariant.subtle,
                      onPressed: () => _setDefault(profile.id),
                    ),
                  DuskPillButton(
                    key: Key('provider_edit_${profile.id}'),
                    label: '编辑',
                    variant: DuskPillButtonVariant.secondary,
                    onPressed: () => _openProfileEditor(existing: profile),
                  ),
                  DuskPillButton(
                    key: Key('provider_delete_${profile.id}'),
                    label: '删除',
                    variant: DuskPillButtonVariant.danger,
                    onPressed: () => _confirmDelete(profile),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
      ],
    ];
  }
}

class _BadgePill extends StatelessWidget {
  const _BadgePill({required this.label, required this.fg, required this.tint});

  final String label;
  final Color fg;
  final Color tint;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: Color.alphaBlend(tint, colors.surfaceElevated2),
        shape: DuskRadius.pillShape(),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space2,
          vertical: 2,
        ),
        child: Text(label, style: DuskTypography.caption(fg)),
      ),
    );
  }
}

class _ProviderProfileDialog extends StatefulWidget {
  const _ProviderProfileDialog({this.initial, required this.defaultWhenNew});

  final ProviderProfile? initial;
  final bool defaultWhenNew;

  @override
  State<_ProviderProfileDialog> createState() => _ProviderProfileDialogState();
}

class _ProviderProfileDialogState extends State<_ProviderProfileDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _baseUrlController;
  late final TextEditingController _modelController;
  late final TextEditingController _apiKeyController;

  late LlmProviderKindDto _kind;
  late bool _isDefault;
  bool _obscureApiKey = true;
  bool _clearApiKey = false;
  String? _errorText;

  @override
  void initState() {
    super.initState();
    final p = widget.initial;
    _kind = p?.providerKind ?? LlmProviderKindDto.openAiCompatible;
    _nameController = TextEditingController(text: p?.name ?? '');
    _baseUrlController = TextEditingController(
      text: p?.baseUrl ?? ProviderProfile.defaultBaseUrlFor(_kind),
    );
    _modelController = TextEditingController(
      text: p?.defaultModelId ?? ProviderProfile.defaultModelHintFor(_kind),
    );
    _apiKeyController = TextEditingController();
    _isDefault = p?.isDefault ?? widget.defaultWhenNew;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _baseUrlController.dispose();
    _modelController.dispose();
    _apiKeyController.dispose();
    super.dispose();
  }

  void _onKindChanged(LlmProviderKindDto next) {
    final oldDefaultUrl = ProviderProfile.defaultBaseUrlFor(_kind);
    final oldDefaultModel = ProviderProfile.defaultModelHintFor(_kind);
    setState(() {
      _kind = next;
      if (_baseUrlController.text.trim().isEmpty ||
          _baseUrlController.text.trim() == oldDefaultUrl) {
        _baseUrlController.text = ProviderProfile.defaultBaseUrlFor(next);
      }
      if (_modelController.text.trim().isEmpty ||
          _modelController.text.trim() == oldDefaultModel) {
        _modelController.text = ProviderProfile.defaultModelHintFor(next);
      }
    });
  }

  void _submit() {
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _errorText = '配置名称不能为空');
      return;
    }
    String validatedUrl;
    try {
      validatedUrl = CredentialStore.validateBaseUrl(_baseUrlController.text);
    } on ArgumentError catch (e) {
      setState(() => _errorText = e.message?.toString() ?? 'API 地址不合法');
      return;
    }
    final modelId = _modelController.text.trim();
    if (modelId.isEmpty) {
      setState(() => _errorText = '默认模型 ID 不能为空');
      return;
    }

    final prev = widget.initial;
    final profile = ProviderProfile(
      id: prev?.id ?? '',
      name: name,
      providerKind: _kind,
      baseUrl: validatedUrl,
      defaultModelId: modelId,
      isDefault: _isDefault,
      hasApiKey: prev?.hasApiKey ?? false,
    );
    Navigator.of(context).pop(
      _ProviderEditorResult(
        profile: profile,
        apiKey: _clearApiKey ? null : _apiKeyController.text,
        clearApiKey: _clearApiKey,
      ),
    );
  }

  InputDecoration _inputDecoration(
    DuskThemeColors colors,
    String label, {
    String? hintText,
    Widget? suffixIcon,
  }) {
    return InputDecoration(
      labelText: label,
      labelStyle: DuskTypography.caption(colors.textSecondary),
      hintText: hintText,
      hintStyle: DuskTypography.bodyCompact(colors.textMuted),
      suffixIcon: suffixIcon,
      filled: true,
      fillColor: colors.surfaceElevated2,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.brandPrimary, width: 1.5),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final editingExistingKey = widget.initial?.hasApiKey ?? false;

    return AlertDialog(
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新增模型端点' : '编辑模型端点',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: SizedBox(
        width: 480,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              TextField(
                key: const Key('provider_name_field'),
                controller: _nameController,
                autofocus: true,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _inputDecoration(
                  colors,
                  '配置名称',
                  hintText: '例如：DeepSeek / Claude / 本地 Ollama',
                ),
              ),
              const SizedBox(height: DuskSpacing.space3),
              DropdownButtonFormField<LlmProviderKindDto>(
                key: const Key('provider_kind_dropdown'),
                value: _kind,
                dropdownColor: colors.surfaceElevated2,
                decoration: _inputDecoration(colors, '接口协议'),
                items: <DropdownMenuItem<LlmProviderKindDto>>[
                  for (final kind in LlmProviderKindDto.values)
                    DropdownMenuItem<LlmProviderKindDto>(
                      value: kind,
                      child: Text(
                        ProviderProfile.protocolLabelFor(kind),
                        style: DuskTypography.bodyCompact(colors.textPrimary),
                      ),
                    ),
                ],
                onChanged: (v) {
                  if (v != null) {
                    _onKindChanged(v);
                  }
                },
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('provider_baseurl_field'),
                controller: _baseUrlController,
                autocorrect: false,
                enableSuggestions: false,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: _inputDecoration(colors, 'Base URL'),
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('provider_model_field'),
                controller: _modelController,
                autocorrect: false,
                enableSuggestions: false,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: _inputDecoration(colors, '默认模型 ID'),
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('provider_apikey_field'),
                controller: _apiKeyController,
                enabled: !_clearApiKey,
                obscureText: _obscureApiKey,
                autocorrect: false,
                enableSuggestions: false,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: _inputDecoration(
                  colors,
                  'API Key（仅写入本机安全存储）',
                  hintText: editingExistingKey ? '留空将保持已保存密钥不变' : 'sk-...',
                  suffixIcon: IconButton(
                    tooltip: _obscureApiKey ? '显示密钥' : '隐藏密钥',
                    constraints: const BoxConstraints(
                      minWidth: DuskSpacing.minTouchTarget,
                      minHeight: DuskSpacing.minTouchTarget,
                    ),
                    onPressed:
                        () => setState(() => _obscureApiKey = !_obscureApiKey),
                    icon: Icon(
                      _obscureApiKey
                          ? Icons.visibility_outlined
                          : Icons.visibility_off_outlined,
                      color: colors.textMuted,
                    ),
                  ),
                ),
              ),
              if (editingExistingKey) ...<Widget>[
                const SizedBox(height: DuskSpacing.space1),
                CheckboxListTile(
                  key: const Key('provider_clear_apikey_checkbox'),
                  contentPadding: EdgeInsets.zero,
                  value: _clearApiKey,
                  onChanged: (v) => setState(() => _clearApiKey = v ?? false),
                  title: Text(
                    '清除已保存的 API Key',
                    style: DuskTypography.caption(colors.semanticWarning),
                  ),
                ),
              ],
              const SizedBox(height: DuskSpacing.space1),
              SwitchListTile(
                key: const Key('provider_default_switch'),
                contentPadding: EdgeInsets.zero,
                value: _isDefault,
                onChanged: (v) => setState(() => _isDefault = v),
                title: Text(
                  '设为默认端点',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
              ),
              if (_errorText != null) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                Text(
                  _errorText!,
                  key: const Key('provider_validation_error'),
                  style: DuskTypography.caption(colors.semanticDanger),
                ),
              ],
            ],
          ),
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('provider_save_button'),
          label: '保存',
          variant: DuskPillButtonVariant.primary,
          onPressed: _submit,
        ),
      ],
    );
  }
}

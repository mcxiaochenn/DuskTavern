import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/security/provider_presets.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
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

class _VerifyFeedback {
  const _VerifyFeedback({required this.ok, required this.message});

  final bool ok;
  final String message;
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
  final Set<String> _verifyingIds = <String>{};
  final Map<String, _VerifyFeedback> _cardVerifyResults =
      <String, _VerifyFeedback>{};

  Future<void> _openProfileEditor({ProviderProfile? existing}) async {
    final currentList = switch (ref.read(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final gateway = ref.read(providerProbeGatewayProvider);
    final result = await showDialog<_ProviderEditorResult>(
      context: context,
      builder:
          (dialogContext) => _ProviderProfileDialog(
            initial: existing,
            defaultWhenNew: currentList.isEmpty,
            probeGateway: gateway,
            readStoredApiKey:
                existing == null
                    ? null
                    : () => ref
                        .read(providerProfilesProvider.notifier)
                        .readApiKey(existing.id),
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
      setState(() {
        _cardVerifyResults.remove(result.profile.id);
      });
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('已保存模型端点「${result.profile.name}」')),
      );
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'provider',
        action: 'save_provider_profile',
        error: error,
        contextSummary: '保存模型配置失败',
      );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(error, fallback: '保存配置失败，请检查输入后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _verifySavedProfile(ProviderProfile profile) async {
    if (_verifyingIds.contains(profile.id)) {
      return;
    }
    setState(() {
      _verifyingIds.add(profile.id);
      _cardVerifyResults.remove(profile.id);
    });
    try {
      final apiKey =
          await ref
              .read(providerProfilesProvider.notifier)
              .readApiKey(profile.id) ??
          '';
      final res = await ref
          .read(providerProbeGatewayProvider)
          .verifyConnection(
            ProviderProbeRequestDto(
              provider: profile.providerKind,
              baseUrl: profile.baseUrl,
              apiKey: apiKey,
              modelId: profile.defaultModelId,
            ),
          );
      if (!mounted) {
        return;
      }
      setState(() {
        _cardVerifyResults[profile.id] = _VerifyFeedback(
          ok: res.ok,
          message: '${res.message}（${_formatLatencyLabel(res.latencyMs)}）',
        );
      });
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() {
        _cardVerifyResults[profile.id] = _VerifyFeedback(
          ok: false,
          message: _formatProbeError(error),
        );
      });
    } finally {
      if (mounted) {
        setState(() {
          _verifyingIds.remove(profile.id);
        });
      }
    }
  }

  Future<void> _setDefault(String profileId) async {
    try {
      await ref.read(providerProfilesProvider.notifier).setDefault(profileId);
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'provider',
        action: 'set_default_provider',
        error: error,
        contextSummary: '设置默认端点失败',
      );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(error, fallback: '切换默认模型失败，请稍后重试。'),
          ),
        ),
      );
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
            '删除后会同时清除该端点已保存的 API Key。',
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
      if (mounted) {
        setState(() => _cardVerifyResults.remove(profile.id));
      }
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'provider',
        action: 'delete_provider',
        error: error,
        contextSummary: '删除模型配置失败',
      );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(error, fallback: '删除配置失败，请稍后重试。'),
          ),
        ),
      );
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
                          '模型与 API 配置',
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
                            'API Key 仅加密保存在本机系统中，不会上传或写入日志。',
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
                formatUserFriendlyError(
                  profilesAsync.error!,
                  fallback: '加载端点配置失败，请稍后重试。',
                ),
                style: DuskTypography.bodyCompact(colors.textSecondary),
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
                '内置常用厂商预设，填入密钥后即可自动获取模型列表并开始对话。',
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
        Builder(
          builder: (context) {
            final isVerifying = _verifyingIds.contains(profile.id);
            final feedback = _cardVerifyResults[profile.id];
            return SquircleCard(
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
                              style: DuskTypography.subtitle(
                                colors.textPrimary,
                              ),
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
                    '地址：${profile.baseUrl}',
                    style: DuskTypography.mono(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    '模型：${profile.defaultModelId}',
                    style: DuskTypography.mono(colors.textSecondary),
                  ),
                  if (feedback != null) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space3),
                    _VerifyResultBanner(
                      key: Key('provider_verify_result_${profile.id}'),
                      feedback: feedback,
                    ),
                  ],
                  const SizedBox(height: DuskSpacing.space3),
                  Wrap(
                    spacing: DuskSpacing.space2,
                    runSpacing: DuskSpacing.space2,
                    children: <Widget>[
                      DuskPillButton(
                        key: Key('provider_card_verify_${profile.id}'),
                        label: '验证连接',
                        icon: Icons.verified_outlined,
                        variant: DuskPillButtonVariant.subtle,
                        isLoading: isVerifying,
                        onPressed: () => _verifySavedProfile(profile),
                      ),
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
            );
          },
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

class _VerifyResultBanner extends StatelessWidget {
  const _VerifyResultBanner({super.key, required this.feedback});

  final _VerifyFeedback feedback;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final fg = feedback.ok ? colors.semanticSuccess : colors.semanticDanger;
    final tint =
        feedback.ok ? colors.semanticSuccessTint : colors.semanticDangerTint;

    return DecoratedBox(
      decoration: ShapeDecoration(
        color: Color.alphaBlend(tint, colors.surfaceElevated2),
        shape: DuskRadius.squircle(DuskRadius.sm, side: BorderSide(color: fg)),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          children: <Widget>[
            Icon(
              feedback.ok
                  ? Icons.check_circle_outline_rounded
                  : Icons.error_outline_rounded,
              size: 16,
              color: fg,
            ),
            const SizedBox(width: DuskSpacing.space2),
            Expanded(
              child: Text(
                feedback.message,
                style: DuskTypography.caption(colors.textPrimary),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ProviderProfileDialog extends StatefulWidget {
  const _ProviderProfileDialog({
    this.initial,
    required this.defaultWhenNew,
    required this.probeGateway,
    this.readStoredApiKey,
  });

  final ProviderProfile? initial;
  final bool defaultWhenNew;
  final ProviderProbeGateway probeGateway;
  final Future<String?> Function()? readStoredApiKey;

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
  String? _selectedPresetId;
  bool _obscureApiKey = true;
  bool _clearApiKey = false;
  bool _isFetchingModels = false;
  bool _isVerifying = false;
  _VerifyFeedback? _verifyFeedback;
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

  void _applyPreset(BuiltinProviderPreset preset) {
    setState(() {
      _selectedPresetId = preset.id;
      _kind = preset.providerKind;
      _nameController.text = preset.displayName;
      _baseUrlController.text = preset.baseUrl;
      _modelController.text = preset.defaultModelId;
      _verifyFeedback = null;
      _errorText = null;
    });
  }

  void _onKindChanged(LlmProviderKindDto next) {
    final oldDefaultUrl = ProviderProfile.defaultBaseUrlFor(_kind);
    final oldDefaultModel = ProviderProfile.defaultModelHintFor(_kind);
    setState(() {
      _selectedPresetId = null;
      _kind = next;
      if (_baseUrlController.text.trim().isEmpty ||
          _baseUrlController.text.trim() == oldDefaultUrl) {
        _baseUrlController.text = ProviderProfile.defaultBaseUrlFor(next);
      }
      if (_modelController.text.trim().isEmpty ||
          _modelController.text.trim() == oldDefaultModel) {
        _modelController.text = ProviderProfile.defaultModelHintFor(next);
      }
      _verifyFeedback = null;
    });
  }

  Future<String> _resolveEffectiveApiKey() async {
    if (_clearApiKey) {
      return '';
    }
    final typed = _apiKeyController.text.trim();
    if (typed.isNotEmpty) {
      return typed;
    }
    if (widget.readStoredApiKey != null) {
      return (await widget.readStoredApiKey!())?.trim() ?? '';
    }
    return '';
  }

  Future<void> _fetchModels() async {
    if (_isFetchingModels) {
      return;
    }
    String validatedUrl;
    try {
      validatedUrl = CredentialStore.validateBaseUrl(_baseUrlController.text);
    } on ArgumentError catch (e) {
      setState(() => _errorText = e.message?.toString() ?? 'API 地址不合法');
      return;
    }

    setState(() {
      _isFetchingModels = true;
      _errorText = null;
    });
    try {
      final apiKey = await _resolveEffectiveApiKey();
      final res = await widget.probeGateway.listModels(
        ProviderProbeRequestDto(
          provider: _kind,
          baseUrl: validatedUrl,
          apiKey: apiKey,
        ),
      );
      if (!mounted) {
        return;
      }
      setState(() => _isFetchingModels = false);
      if (res.models.isEmpty) {
        setState(() {
          _verifyFeedback = const _VerifyFeedback(
            ok: false,
            message: '已连接端点，但未返回可用模型列表，请手动输入模型 ID。',
          );
        });
        return;
      }
      final picked = await showDialog<String>(
        context: context,
        builder:
            (dialogContext) => _ModelPickerDialog(
              models: res.models,
              currentModelId: _modelController.text.trim(),
              latencyMs: res.latencyMs,
            ),
      );
      if (picked != null && picked.isNotEmpty && mounted) {
        setState(() {
          _modelController.text = picked;
          _verifyFeedback = _VerifyFeedback(
            ok: true,
            message: '已拉取 ${res.models.length} 个模型并选择「$picked」',
          );
        });
      }
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() {
        _isFetchingModels = false;
        _verifyFeedback = _VerifyFeedback(
          ok: false,
          message: '获取模型列表失败：${_formatProbeError(error)}',
        );
      });
    }
  }

  Future<void> _verifyConnection() async {
    if (_isVerifying) {
      return;
    }
    String validatedUrl;
    try {
      validatedUrl = CredentialStore.validateBaseUrl(_baseUrlController.text);
    } on ArgumentError catch (e) {
      setState(() => _errorText = e.message?.toString() ?? 'API 地址不合法');
      return;
    }

    setState(() {
      _isVerifying = true;
      _errorText = null;
      _verifyFeedback = null;
    });
    try {
      final apiKey = await _resolveEffectiveApiKey();
      final modelId = _modelController.text.trim();
      final res = await widget.probeGateway.verifyConnection(
        ProviderProbeRequestDto(
          provider: _kind,
          baseUrl: validatedUrl,
          apiKey: apiKey,
          modelId: modelId.isEmpty ? null : modelId,
        ),
      );
      if (!mounted) {
        return;
      }
      setState(() {
        _isVerifying = false;
        _verifyFeedback = _VerifyFeedback(
          ok: res.ok,
          message: '${res.message}（${_formatLatencyLabel(res.latencyMs)}）',
        );
      });
    } catch (error) {
      if (!mounted) {
        return;
      }
      setState(() {
        _isVerifying = false;
        _verifyFeedback = _VerifyFeedback(
          ok: false,
          message: _formatProbeError(error),
        );
      });
    }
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
        width: 500,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              Text(
                '常用厂商预设',
                style: DuskTypography.caption(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Wrap(
                spacing: DuskSpacing.space2,
                runSpacing: DuskSpacing.space2,
                children: <Widget>[
                  for (final preset in kBuiltinProviderPresets)
                    ChoiceChip(
                      key: Key('provider_preset_${preset.id}'),
                      label: Text(preset.displayName),
                      selected: _selectedPresetId == preset.id,
                      onSelected: (_) => _applyPreset(preset),
                    ),
                ],
              ),
              const SizedBox(height: DuskSpacing.space4),
              TextField(
                key: const Key('provider_name_field'),
                controller: _nameController,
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
                initialValue: _kind,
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
              // Keep enableSuggestions=true + TextInputType.url so Android IMEs
              // (such as Xiaomi HyperOS) do not open the secure password keyboard.
              TextField(
                key: const Key('provider_baseurl_field'),
                controller: _baseUrlController,
                keyboardType: TextInputType.url,
                textCapitalization: TextCapitalization.none,
                autocorrect: false,
                enableSuggestions: true,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: _inputDecoration(colors, 'Base URL'),
              ),
              const SizedBox(height: DuskSpacing.space3),
              Row(
                crossAxisAlignment: CrossAxisAlignment.center,
                children: <Widget>[
                  Expanded(
                    // Keep enableSuggestions=true + TextInputType.text so model ID
                    // uses the normal keyboard rather than secure password keyboard.
                    child: TextField(
                      key: const Key('provider_model_field'),
                      controller: _modelController,
                      keyboardType: TextInputType.text,
                      textCapitalization: TextCapitalization.none,
                      autocorrect: false,
                      enableSuggestions: true,
                      style: DuskTypography.mono(colors.textPrimary),
                      decoration: _inputDecoration(colors, '默认模型 ID'),
                    ),
                  ),
                  const SizedBox(width: DuskSpacing.space2),
                  DuskPillButton(
                    key: const Key('provider_fetch_models_button'),
                    label: '获取模型',
                    icon: Icons.manage_search_rounded,
                    variant: DuskPillButtonVariant.secondary,
                    isLoading: _isFetchingModels,
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space3,
                      vertical: DuskSpacing.space2,
                    ),
                    onPressed: _fetchModels,
                  ),
                ],
              ),
              const SizedBox(height: DuskSpacing.space3),
              // Sensitive API key field: explicitly uses secure password input.
              TextField(
                key: const Key('provider_apikey_field'),
                controller: _apiKeyController,
                enabled: !_clearApiKey,
                obscureText: _obscureApiKey,
                keyboardType: TextInputType.visiblePassword,
                autocorrect: false,
                enableSuggestions: false,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: _inputDecoration(
                  colors,
                  'API Key',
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
              const SizedBox(height: DuskSpacing.space2),
              Align(
                alignment: Alignment.centerLeft,
                child: DuskPillButton(
                  key: const Key('provider_verify_button'),
                  label: '验证密钥与连接',
                  icon: Icons.verified_outlined,
                  variant: DuskPillButtonVariant.subtle,
                  isLoading: _isVerifying,
                  onPressed: _verifyConnection,
                ),
              ),
              if (_verifyFeedback != null) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                _VerifyResultBanner(
                  key: const Key('provider_dialog_verify_result'),
                  feedback: _verifyFeedback!,
                ),
              ],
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

class _ModelPickerDialog extends StatefulWidget {
  const _ModelPickerDialog({
    required this.models,
    required this.currentModelId,
    required this.latencyMs,
  });

  final List<ProviderModelDto> models;
  final String currentModelId;
  final int latencyMs;

  @override
  State<_ModelPickerDialog> createState() => _ModelPickerDialogState();
}

class _ModelPickerDialogState extends State<_ModelPickerDialog> {
  final TextEditingController _searchController = TextEditingController();
  String _query = '';

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final q = _query.trim().toLowerCase();
    final filtered =
        q.isEmpty
            ? widget.models
            : widget.models
                .where(
                  (m) =>
                      m.id.toLowerCase().contains(q) ||
                      (m.displayName?.toLowerCase().contains(q) ?? false) ||
                      (m.ownedBy?.toLowerCase().contains(q) ?? false),
                )
                .toList(growable: false);

    return AlertDialog(
      key: const Key('provider_models_picker_dialog'),
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        '选择模型（共 ${widget.models.length} 个）',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: SizedBox(
        width: 460,
        height: 380,
        child: Column(
          children: <Widget>[
            TextField(
              key: const Key('provider_models_search_field'),
              controller: _searchController,
              onChanged: (value) => setState(() => _query = value),
              style: DuskTypography.bodyCompact(colors.textPrimary),
              decoration: InputDecoration(
                hintText: '筛选模型名称...',
                prefixIcon: Icon(Icons.search_rounded, color: colors.textMuted),
                filled: true,
                fillColor: colors.surfaceElevated2,
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(DuskRadius.sm),
                  borderSide: BorderSide(color: colors.borderSubtle),
                ),
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            Expanded(
              child:
                  filtered.isEmpty
                      ? Center(
                        child: Text(
                          '没有匹配的模型',
                          style: DuskTypography.bodyCompact(colors.textMuted),
                        ),
                      )
                      : ListView.separated(
                        itemCount: filtered.length,
                        separatorBuilder:
                            (_, _) =>
                                Divider(height: 1, color: colors.borderSubtle),
                        itemBuilder: (context, index) {
                          final model = filtered[index];
                          final selected = model.id == widget.currentModelId;
                          return ListTile(
                            key: Key('provider_model_option_${model.id}'),
                            dense: true,
                            selected: selected,
                            title: Text(
                              model.id,
                              style: DuskTypography.mono(
                                selected
                                    ? colors.brandPrimary
                                    : colors.textPrimary,
                              ),
                            ),
                            subtitle:
                                (model.displayName != null ||
                                        model.ownedBy != null)
                                    ? Text(
                                      <String>[
                                        if (model.displayName != null)
                                          model.displayName!,
                                        if (model.ownedBy != null)
                                          model.ownedBy!,
                                      ].join(' · '),
                                      style: DuskTypography.caption(
                                        colors.textSecondary,
                                      ),
                                    )
                                    : null,
                            trailing:
                                selected
                                    ? Icon(
                                      Icons.check_rounded,
                                      color: colors.brandPrimary,
                                    )
                                    : null,
                            onTap: () => Navigator.of(context).pop(model.id),
                          );
                        },
                      ),
            ),
          ],
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '关闭',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
      ],
    );
  }
}

String _formatLatencyLabel(int latencyMs) {
  if (latencyMs < 1000) {
    return '响应迅速';
  }
  return '${(latencyMs / 1000).toStringAsFixed(1)} 秒';
}

String _formatProbeError(Object error) {
  DuskDiagnosticLog.record(
    DuskDiagnosticEntry(
      timestamp: DateTime.now(),
      category: 'provider',
      action: 'probe_provider',
      detail: error.toString(),
      outcome: 'error',
      errorCode: error is DuskError ? error.code.name : null,
    ),
  );
  if (error is DuskError) {
    return formatChatError(error);
  }
  return formatUserFriendlyError(error, fallback: '连接检测失败，请检查地址和密钥后重试。');
}

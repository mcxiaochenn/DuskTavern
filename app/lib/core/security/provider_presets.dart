import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';

/// Built-in LLM provider endpoint template for one-tap configuration.
@immutable
class BuiltinProviderPreset {
  const BuiltinProviderPreset({
    required this.id,
    required this.displayName,
    required this.providerKind,
    required this.baseUrl,
    required this.defaultModelId,
    this.requiresApiKey = true,
  });

  final String id;
  final String displayName;
  final LlmProviderKindDto providerKind;
  final String baseUrl;
  final String defaultModelId;
  final bool requiresApiKey;
}

/// Curated list of commonly used official, relay, and local LLM API endpoints.
const List<BuiltinProviderPreset> kBuiltinProviderPresets =
    <BuiltinProviderPreset>[
      BuiltinProviderPreset(
        id: 'openai',
        displayName: 'OpenAI',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://api.openai.com/v1',
        defaultModelId: 'gpt-4o-mini',
      ),
      BuiltinProviderPreset(
        id: 'deepseek',
        displayName: 'DeepSeek',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://api.deepseek.com/v1',
        defaultModelId: 'deepseek-chat',
      ),
      BuiltinProviderPreset(
        id: 'gemini',
        displayName: 'Google Gemini',
        providerKind: LlmProviderKindDto.gemini,
        baseUrl: 'https://generativelanguage.googleapis.com',
        defaultModelId: 'gemini-2.5-flash',
      ),
      BuiltinProviderPreset(
        id: 'claude',
        displayName: 'Anthropic Claude',
        providerKind: LlmProviderKindDto.claude,
        baseUrl: 'https://api.anthropic.com',
        defaultModelId: 'claude-sonnet-4-20250514',
      ),
      BuiltinProviderPreset(
        id: 'openrouter',
        displayName: 'OpenRouter',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://openrouter.ai/api/v1',
        defaultModelId: 'anthropic/claude-sonnet-4',
      ),
      BuiltinProviderPreset(
        id: 'siliconflow',
        displayName: '硅基流动',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://api.siliconflow.cn/v1',
        defaultModelId: 'deepseek-ai/DeepSeek-V3',
      ),
      BuiltinProviderPreset(
        id: 'dashscope',
        displayName: '阿里云百炼',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
        defaultModelId: 'qwen-plus',
      ),
      BuiltinProviderPreset(
        id: 'bigmodel',
        displayName: '智谱 BigModel',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
        defaultModelId: 'glm-4-plus',
      ),
      BuiltinProviderPreset(
        id: 'moonshot',
        displayName: 'Moonshot (Kimi)',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://api.moonshot.cn/v1',
        defaultModelId: 'moonshot-v1-8k',
      ),
      BuiltinProviderPreset(
        id: 'xai',
        displayName: 'xAI (Grok)',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'https://api.x.ai/v1',
        defaultModelId: 'grok-3-mini',
      ),
      BuiltinProviderPreset(
        id: 'ollama',
        displayName: '本地 Ollama',
        providerKind: LlmProviderKindDto.openAiCompatible,
        baseUrl: 'http://127.0.0.1:11434/v1',
        defaultModelId: 'llama3.2',
        requiresApiKey: false,
      ),
    ];

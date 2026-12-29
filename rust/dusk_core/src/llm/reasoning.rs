//! Provider-agnostic reasoning/thinking parameter resolution across 7 wire dialects.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::domain::{ReasoningDialect, ReasoningEffort, ReasoningMode, ReasoningParams};
use crate::engine::model_catalog::{extract_host_lowercase, ModelCatalogEntry};
use crate::llm::provider::LlmProviderKind;

/// Optional per-chat or per-request reasoning override layered over preset defaults.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReasoningOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ReasoningMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u32>,
}

/// Fully resolved reasoning configuration handed to a concrete LLM provider adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedReasoning {
    pub mode: ReasoningMode,
    pub dialect: ReasoningDialect,
    pub effort: Option<ReasoningEffort>,
    pub budget_tokens: Option<u32>,
}

/// Default thinking token budget derived from a coarse [`ReasoningEffort`] tier.
pub fn default_budget_for_effort(effort: ReasoningEffort) -> u32 {
    match effort {
        ReasoningEffort::Minimal => 1_024,
        ReasoningEffort::Low => 2_048,
        ReasoningEffort::Medium => 8_192,
        ReasoningEffort::High => 16_384,
        ReasoningEffort::Max => 32_768,
    }
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    !host.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
}

/// Resolves the effective [`ReasoningDialect`] from explicit config, host hint, catalog, and model ID.
pub fn resolve_dialect(
    explicit: ReasoningDialect,
    provider: LlmProviderKind,
    base_url: &str,
    model_id: &str,
    catalog_match: Option<&ModelCatalogEntry>,
) -> ReasoningDialect {
    if explicit != ReasoningDialect::Auto {
        return explicit;
    }

    if matches!(provider, LlmProviderKind::Gemini | LlmProviderKind::Claude) {
        if let Some(entry) = catalog_match {
            if entry.reasoning.dialect == ReasoningDialect::None {
                return ReasoningDialect::None;
            }
        }
        return ReasoningDialect::Auto;
    }

    // Respect user-defined custom catalog rules before built-in host heuristics.
    if let Some(entry) = catalog_match.filter(|e| !e.is_builtin) {
        if entry.reasoning.dialect != ReasoningDialect::Auto {
            return entry.reasoning.dialect;
        }
    }

    let host = extract_host_lowercase(base_url);
    if host_matches_domain(&host, "openrouter.ai") {
        return ReasoningDialect::OpenRouter;
    }
    if host_matches_domain(&host, "deepseek.com") {
        return ReasoningDialect::DeepSeek;
    }
    if host_matches_domain(&host, "dashscope.aliyuncs.com")
        || host_matches_domain(&host, "siliconflow.cn")
    {
        return ReasoningDialect::QwenEnableThinking;
    }
    if host_matches_domain(&host, "bigmodel.cn") {
        return ReasoningDialect::GlmThinking;
    }

    if let Some(entry) = catalog_match {
        if entry.reasoning.dialect != ReasoningDialect::Auto {
            return entry.reasoning.dialect;
        }
    }

    let lower_model = model_id.trim().to_ascii_lowercase();
    if lower_model.contains("deepseek") {
        ReasoningDialect::DeepSeek
    } else if lower_model.contains("qwen3") || lower_model.contains("qwq") {
        ReasoningDialect::QwenEnableThinking
    } else if lower_model.contains("glm-4.5")
        || lower_model.contains("glm-4.6")
        || lower_model.contains("glm-4.7")
        || lower_model.contains("glm-4.8")
        || lower_model.contains("glm-4.9")
        || lower_model.contains("glm-5")
    {
        ReasoningDialect::GlmThinking
    } else {
        ReasoningDialect::OpenAiEffort
    }
}

/// Combines preset reasoning settings with an optional per-chat override.
pub fn resolve_reasoning(
    preset: Option<&ReasoningParams>,
    override_params: Option<&ReasoningOverride>,
    provider: LlmProviderKind,
    base_url: &str,
    model_id: &str,
    catalog_match: Option<&ModelCatalogEntry>,
) -> Option<ResolvedReasoning> {
    let base = preset.cloned().unwrap_or_default();
    let mode = override_params.and_then(|o| o.mode).unwrap_or(base.mode);

    if mode == ReasoningMode::Auto {
        return None;
    }

    let effort = override_params.and_then(|o| o.effort).or(base.effort);
    let max_out_cap = catalog_match
        .map(|m| m.max_output)
        .filter(|&v| v > 0)
        .unwrap_or(65_536);

    // Claude requires `max_tokens > budget_tokens`, so leave headroom within model max_output.
    let effective_budget_cap = if provider == LlmProviderKind::Claude && max_out_cap > 2_048 {
        max_out_cap.saturating_sub(1_024)
    } else {
        max_out_cap
    };

    let budget_tokens = override_params
        .and_then(|o| o.budget_tokens)
        .filter(|&b| b > 0)
        .or_else(|| base.budget_tokens.filter(|&b| b > 0))
        .or_else(|| effort.map(default_budget_for_effort))
        .map(|b| b.min(effective_budget_cap));

    let dialect = resolve_dialect(base.dialect, provider, base_url, model_id, catalog_match);

    Some(ResolvedReasoning {
        mode,
        dialect,
        effort,
        budget_tokens,
    })
}

/// Applies OpenAI-compatible reasoning parameters onto a JSON request body map.
pub fn apply_openai_reasoning(body: &mut Map<String, Value>, reasoning: &ResolvedReasoning) {
    match reasoning.dialect {
        ReasoningDialect::None | ReasoningDialect::Auto => {}
        ReasoningDialect::OpenAiEffort => {
            if reasoning.mode == ReasoningMode::Enabled {
                let effort = reasoning.effort.unwrap_or(ReasoningEffort::Medium);
                let label = match effort {
                    ReasoningEffort::Minimal => "minimal",
                    ReasoningEffort::Low => "low",
                    ReasoningEffort::Medium => "medium",
                    ReasoningEffort::High | ReasoningEffort::Max => "high",
                };
                body.insert(
                    "reasoning_effort".to_owned(),
                    Value::String(label.to_owned()),
                );
            }
        }
        ReasoningDialect::OpenRouter => match reasoning.mode {
            ReasoningMode::Disabled => {
                body.insert("reasoning".to_owned(), json!({ "enabled": false }));
            }
            ReasoningMode::Enabled => {
                if let Some(effort) = reasoning.effort {
                    let label = match effort {
                        ReasoningEffort::Minimal => "minimal",
                        ReasoningEffort::Low => "low",
                        ReasoningEffort::Medium => "medium",
                        ReasoningEffort::High => "high",
                        ReasoningEffort::Max => "xhigh",
                    };
                    body.insert("reasoning".to_owned(), json!({ "effort": label }));
                } else if let Some(budget) = reasoning.budget_tokens {
                    body.insert("reasoning".to_owned(), json!({ "max_tokens": budget }));
                } else {
                    body.insert("reasoning".to_owned(), json!({ "enabled": true }));
                }
            }
            ReasoningMode::Auto => {}
        },
        ReasoningDialect::QwenEnableThinking => match reasoning.mode {
            ReasoningMode::Disabled => {
                body.insert("enable_thinking".to_owned(), Value::Bool(false));
            }
            ReasoningMode::Enabled => {
                body.insert("enable_thinking".to_owned(), Value::Bool(true));
                if let Some(budget) = reasoning.budget_tokens {
                    body.insert("thinking_budget".to_owned(), Value::from(budget));
                }
            }
            ReasoningMode::Auto => {}
        },
        ReasoningDialect::GlmThinking => match reasoning.mode {
            ReasoningMode::Disabled => {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            }
            ReasoningMode::Enabled => {
                body.insert("thinking".to_owned(), json!({ "type": "enabled" }));
            }
            ReasoningMode::Auto => {}
        },
        ReasoningDialect::DeepSeek => match reasoning.mode {
            ReasoningMode::Disabled => {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
                body.insert(
                    "reasoning_effort".to_owned(),
                    Value::String("none".to_owned()),
                );
            }
            ReasoningMode::Enabled => {
                body.insert("thinking".to_owned(), json!({ "type": "enabled" }));
                if let Some(effort) = reasoning.effort {
                    let label = match effort {
                        ReasoningEffort::Minimal | ReasoningEffort::Low => "low",
                        ReasoningEffort::Medium => "medium",
                        ReasoningEffort::High => "high",
                        ReasoningEffort::Max => "max",
                    };
                    body.insert(
                        "reasoning_effort".to_owned(),
                        Value::String(label.to_owned()),
                    );
                }
            }
            ReasoningMode::Auto => {}
        },
    }
}

/// Applies Google Gemini `thinkingConfig` onto `generationConfig`.
pub fn apply_gemini_reasoning(
    generation_config: &mut Map<String, Value>,
    model_id: &str,
    reasoning: &ResolvedReasoning,
) {
    if reasoning.dialect == ReasoningDialect::None {
        return;
    }
    let lower = model_id.trim().to_ascii_lowercase();
    let uses_level = lower.contains("gemini-3") || lower.contains("gemini-4");

    match reasoning.mode {
        ReasoningMode::Disabled => {
            if uses_level {
                generation_config.insert(
                    "thinkingConfig".to_owned(),
                    json!({ "thinkingLevel": "MINIMAL" }),
                );
            } else {
                generation_config
                    .insert("thinkingConfig".to_owned(), json!({ "thinkingBudget": 0 }));
            }
        }
        ReasoningMode::Enabled => {
            if uses_level {
                let level = match reasoning.effort.unwrap_or(ReasoningEffort::Medium) {
                    ReasoningEffort::Minimal => "MINIMAL",
                    ReasoningEffort::Low => "LOW",
                    ReasoningEffort::Medium => "MEDIUM",
                    ReasoningEffort::High | ReasoningEffort::Max => "HIGH",
                };
                generation_config.insert(
                    "thinkingConfig".to_owned(),
                    json!({ "thinkingLevel": level, "includeThoughts": true }),
                );
            } else {
                let budget = reasoning
                    .budget_tokens
                    .filter(|&b| b > 0)
                    .unwrap_or_else(|| {
                        default_budget_for_effort(
                            reasoning.effort.unwrap_or(ReasoningEffort::Medium),
                        )
                    });
                generation_config.insert(
                    "thinkingConfig".to_owned(),
                    json!({ "thinkingBudget": budget, "includeThoughts": true }),
                );
            }
        }
        ReasoningMode::Auto => {}
    }
}

/// Applies Anthropic Claude `thinking` parameters onto the Messages API request body.
///
/// Enforces Claude API invariants:
/// - `budget_tokens >= 1024`
/// - `max_tokens > budget_tokens` (automatically raised when needed)
/// - Removes incompatible `temperature`, `top_p`, and `top_k` fields when extended thinking is enabled.
pub fn apply_claude_reasoning(
    body: &mut Map<String, Value>,
    max_response_tokens: u32,
    reasoning: &ResolvedReasoning,
) {
    if reasoning.dialect == ReasoningDialect::None {
        return;
    }
    match reasoning.mode {
        ReasoningMode::Auto => return,
        ReasoningMode::Disabled => {
            body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            return;
        }
        ReasoningMode::Enabled => {}
    }
    let budget = reasoning
        .budget_tokens
        .filter(|&b| b > 0)
        .unwrap_or_else(|| {
            default_budget_for_effort(reasoning.effort.unwrap_or(ReasoningEffort::Medium))
        })
        .max(1_024);
    let min_max_tokens = budget.saturating_add(1_024);
    let effective_max = max_response_tokens.max(min_max_tokens);

    body.remove("temperature");
    body.remove("top_p");
    body.remove("top_k");
    body.insert("max_tokens".to_owned(), Value::from(effective_max));
    body.insert(
        "thinking".to_owned(),
        json!({
            "type": "enabled",
            "budget_tokens": budget,
        }),
    );
}

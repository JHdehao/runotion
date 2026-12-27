//! AI 模型精简展示名规范化（剥离量化/日期/部署后缀以适配小窗口胶囊）

use runotion_agent::ModelRoute;

const MAX_MODEL_LABEL_CHARS: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelTokenKind {
    Family,
    Variant,
    Version,
    Size,
}

struct ModelToken {
    text: String,
    kind: ModelTokenKind,
}

/// 从模型配置提取简洁重点名称（去冗余前缀/量化后缀，适配小窗口与胶囊按钮）
pub fn compact_model_name(route: &ModelRoute) -> String {
    let raw = if !route.model.trim().is_empty() {
        route.model.trim()
    } else {
        route.label.trim()
    };
    if raw.is_empty() {
        return "AI 模型".to_string();
    }
    // 取最后一个非空路径段，兼容 org/ 前缀与尾随 `/`
    let tail = raw
        .split('/')
        .rev()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or(raw);
    if tail.is_empty() {
        return fallback_model_label(raw);
    }

    // 将 `:` 与 `-` / `_` 一并作为分隔符，让 Ollama 标签（qwen2.5:14b）的规格 token 也参与过滤与保留
    let parts: Vec<&str> = tail
        .split(['-', '_', ':'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let mut tokens: Vec<ModelToken> = Vec::new();
    for (idx, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        if idx > 0 && is_noise_model_token(&lower) {
            break;
        }
        // 相邻纯数字 token（如 claude-3-5）合并为版本号 3.5
        if idx > 0
            && is_numeric_version_token(&lower)
            && let Some(prev) = tokens.last_mut()
            && prev.kind == ModelTokenKind::Version
            && is_numeric_version_token(&prev.text)
        {
            prev.text.push('.');
            prev.text.push_str(&lower);
            continue;
        }
        let kind = if idx == 0 {
            ModelTokenKind::Family
        } else if is_size_token(&lower) {
            ModelTokenKind::Size
        } else if is_numeric_version_token(&lower) {
            ModelTokenKind::Version
        } else {
            ModelTokenKind::Variant
        };
        tokens.push(ModelToken {
            text: (*part).to_string(),
            kind,
        });
    }
    if tokens.is_empty() {
        return fallback_model_label(tail);
    }

    // 先保留家族与末尾的规格/变体 token，再在字符预算内按原顺序补齐其余有意义 token，
    // 避免固定 3 token 截断丢失 sonnet/haiku 或 32b 等区分性规格
    let mut selected = vec![false; tokens.len()];
    selected[0] = true;
    if tokens.len() > 1 {
        let last = tokens.len() - 1;
        if matches!(
            tokens[last].kind,
            ModelTokenKind::Variant | ModelTokenKind::Size
        ) {
            selected[last] = true;
        }
    }
    let rendered = |sel: &[bool]| -> String {
        tokens
            .iter()
            .zip(sel.iter())
            .filter(|(_, keep)| **keep)
            .map(|(tok, _)| format_model_token(&tok.text))
            .collect::<Vec<_>>()
            .join("-")
    };
    for i in 1..tokens.len() {
        if selected[i] {
            continue;
        }
        selected[i] = true;
        if rendered(&selected).chars().count() > MAX_MODEL_LABEL_CHARS {
            selected[i] = false;
        }
    }

    let name = rendered(&selected);
    if name.is_empty() {
        fallback_model_label(tail)
    } else {
        truncate_chars(&name, MAX_MODEL_LABEL_CHARS)
    }
}

fn fallback_model_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "AI 模型".to_string()
    } else {
        truncate_chars(trimmed, MAX_MODEL_LABEL_CHARS)
    }
}

fn is_noise_model_token(lower: &str) -> bool {
    matches!(
        lower,
        "ud" | "gguf"
            | "awq"
            | "gptq"
            | "exl2"
            | "fp8"
            | "fp16"
            | "bf16"
            | "int4"
            | "int8"
            | "instruct"
            | "it"
            | "latest"
            | "preview"
            | "exp"
            | "xl"
            | "k"
            | "m"
            | "s"
            | "l"
            | "iq4"
            | "iq3"
            | "iq2"
    ) || is_quant_token(lower)
        || is_date_token(lower)
        || is_moe_active_token(lower)
}

fn is_size_token(lower: &str) -> bool {
    lower.ends_with('b')
        && lower.len() >= 2
        && lower[..lower.len() - 1]
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
}

fn is_numeric_version_token(lower: &str) -> bool {
    !lower.is_empty()
        && lower.chars().all(|c| c.is_ascii_digit() || c == '.')
        && lower.chars().any(|c| c.is_ascii_digit())
}

fn is_quant_token(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix('q') else {
        return false;
    };
    rest.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn is_date_token(lower: &str) -> bool {
    (lower.len() == 8 || lower.len() == 6 || lower.len() == 4)
        && lower.chars().all(|c| c.is_ascii_digit())
        && (lower.starts_with("202") || lower.len() == 4)
}

fn is_moe_active_token(lower: &str) -> bool {
    if let Some(mid) = lower.strip_prefix('a').and_then(|s| s.strip_suffix('b')) {
        return !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit() || c == '.');
    }
    false
}

fn format_model_token(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "gpt" => "GPT".to_string(),
        "qwen" => "Qwen".to_string(),
        "claude" => "Claude".to_string(),
        "gemini" => "Gemini".to_string(),
        "deepseek" => "DeepSeek".to_string(),
        "llama" => "Llama".to_string(),
        "mistral" => "Mistral".to_string(),
        "o1" | "o3" | "o4" => lower,
        _ => {
            // 例如 qwen2.5 -> Qwen2.5，14b -> 14B
            if lower.ends_with('b')
                && lower.len() >= 2
                && lower[..lower.len() - 1]
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.')
            {
                return lower.to_ascii_uppercase();
            }
            let mut chars = token.chars();
            match chars.next() {
                Some(first) if first.is_ascii_lowercase() => {
                    let mut out = String::with_capacity(token.len());
                    out.push(first.to_ascii_uppercase());
                    out.push_str(chars.as_str());
                    out
                }
                _ => token.to_string(),
            }
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}


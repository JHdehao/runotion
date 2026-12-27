//! AI 模型精简展示名规范化（剥离量化/日期/部署后缀以适配小窗口胶囊）

use runotion_agent::ModelRoute;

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
    // 去掉 org/ 前缀与 :tag 后缀
    let tail = raw.rsplit('/').next().unwrap_or(raw);
    let tail = tail.split(':').next().unwrap_or(tail).trim();

    // 按 `-` / `_` 拆词，剥离量化、精度、日期与部署后缀，保留核心家族与规格
    let parts: Vec<&str> = tail
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .collect();
    let mut kept: Vec<String> = Vec::new();
    for (idx, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        let is_noise = idx > 0
            && (matches!(
                lower.as_str(),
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
            ) || is_quant_token(&lower)
                || is_date_token(&lower)
                || is_moe_active_token(&lower));
        if is_noise {
            break;
        }
        kept.push(format_model_token(part));
        if kept.len() >= 3 {
            break;
        }
    }

    let name = if kept.is_empty() {
        tail.to_string()
    } else {
        kept.join("-")
    };
    truncate_chars(&name, 16)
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


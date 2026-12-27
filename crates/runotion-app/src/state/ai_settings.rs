//! AI 模型/代理设置草稿与持久化（从 `state/mod.rs` 拆出）

use super::*;

impl AppState {
    /// 打开 AI 模型与代理设置弹窗
    pub fn open_ai_settings(&mut self) {
        self.ai_settings = AiSettingsDraft::from_route(&self.ai.route, self.ai.allow_writes);
        self.ai_key_revealed = false;
        self.ai_settings_open = true;
    }

    /// 在设置弹窗中一键切换常用模型预设
    pub fn apply_ai_preset(&mut self, preset: &str) {
        self.ai_settings.error_msg = None;
        let current_endpoint = keychain::endpoint_for(
            self.ai_settings.provider,
            &self.ai_settings.base_url.text,
        );
        let switch_endpoint = |st: &mut Self, provider: ProviderKind, base_url: &str| {
            let next = keychain::endpoint_for(provider, base_url);
            if next != current_endpoint {
                // 切换服务商/接口地址后旧厂商的 API Key 不再适用，清空待重新输入
                st.ai_settings.api_key = TextEdit::new("");
            }
        };
        match preset {
            "local" => {
                let r = ModelRoute::local_default();
                self.ai_settings.provider = r.provider;
                self.ai_settings.label = TextEdit::new(&r.label);
                self.ai_settings.base_url = TextEdit::new(&r.base_url);
                self.ai_settings.model = TextEdit::new(&r.model);
                self.ai_settings.api_key = TextEdit::new("");
            }
            "openai" => {
                switch_endpoint(self, ProviderKind::OpenAiCompat, "https://api.openai.com/v1");
                self.ai_settings.provider = ProviderKind::OpenAiCompat;
                self.ai_settings.label = TextEdit::new("OpenAI");
                self.ai_settings.base_url = TextEdit::new("https://api.openai.com/v1");
                self.ai_settings.model = TextEdit::new("gpt-4o-mini");
            }
            "anthropic" => {
                let base_url = runotion_agent::config::DEFAULT_ANTHROPIC_BASE_URL;
                switch_endpoint(self, ProviderKind::Anthropic, base_url);
                self.ai_settings.provider = ProviderKind::Anthropic;
                self.ai_settings.label = TextEdit::new("Anthropic");
                self.ai_settings.base_url = TextEdit::new(base_url);
                self.ai_settings.model = TextEdit::new("claude-sonnet-4-5");
            }
            _ => {}
        }
    }

    /// 校验、持久化并热应用 AI 模型配置
    pub fn save_ai_settings(&mut self) {
        let label = self.ai_settings.label.text.trim();
        let base_url = self
            .ai_settings
            .base_url
            .text
            .trim()
            .trim_end_matches('/')
            .to_string();
        let model = self.ai_settings.model.text.trim().to_string();
        let typed_api_key = {
            let k = self.ai_settings.api_key.text.trim();
            (!k.is_empty()).then(|| k.to_string())
        };
        let api_key = typed_api_key.clone();
        let mut route = ModelRoute {
            label: if label.is_empty() {
                model.clone()
            } else {
                label.to_string()
            },
            provider: self.ai_settings.provider,
            base_url,
            model,
            api_key,
            max_tokens: self.ai.route.max_tokens,
            temperature: self.ai.route.temperature,
            read_timeout_secs: self.ai.route.read_timeout_secs,
            reasoning_effort: self.ai.route.reasoning_effort,
        };
        let new_endpoint = keychain::route_key_endpoint(&route);
        let old_endpoint = keychain::route_key_endpoint(&self.ai.route);
        // 留空表示不修改：同一端点保存其他字段时沿用当前已存密钥（不把密钥回填到输入框）
        if typed_api_key.is_none() && new_endpoint == old_endpoint {
            route.api_key = self.ai.route.api_key.clone();
        }
        if let Err(e) = route.validate() {
            self.ai_settings.error_msg = Some(format!("配置校验失败：{e}"));
            return;
        }
        if new_endpoint != old_endpoint && !keychain::is_local_endpoint(&route.base_url) {
            let missing_key = route.api_key.as_deref().is_none_or(str::is_empty);
            let reused_old_key = route.api_key.is_some() && route.api_key == self.ai.route.api_key;
            if missing_key || reused_old_key {
                self.ai_settings.error_msg = Some(
                    "已切换模型服务商或接口地址，请重新填写对应的 API Key".to_string(),
                );
                return;
            }
        }
        let allow_writes = self.ai_settings.allow_writes;
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        if let Some(err) = kc.error.clone() {
            let msg = match self.locale {
                Locale::ZhCn => format!("保存 AI 配置失败：{err}"),
                Locale::EnUs => format!("Failed to save AI settings: {err}"),
            };
            self.ai_settings.error_msg = Some(msg.clone());
            self.status_toast = Some(msg);
            return;
        }
        if let Ok(json) = serde_json::to_string(&allow_writes)
            && let Err(e) = self.store.set_pref(PREF_AI_ALLOW_WRITES, &json)
        {
            let msg = match self.locale {
                Locale::ZhCn => format!("保存写库权限失败：{e}"),
                Locale::EnUs => format!("Failed to save write permission: {e}"),
            };
            self.ai_settings.error_msg = Some(msg.clone());
            self.status_toast = Some(msg);
            return;
        }
        self.ai.apply_route(route, allow_writes);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.ai_settings.error_msg = None;
        self.ai_settings_open = false;
        self.status_toast = Some(if kc.stored_in_keychain {
            match self.locale {
                Locale::ZhCn => format!(
                    "已切换 AI 模型：{}（API Key 已存入{}）",
                    self.ai.route_label,
                    kc.backend.label(self.locale)
                ),
                Locale::EnUs => format!(
                    "Switched AI model: {} (API key saved in {})",
                    self.ai.route_label,
                    kc.backend.label(self.locale)
                ),
            }
        } else {
            format!("已切换 AI 模型：{}", self.ai.route_label)
        });
    }

    /// 快捷切换 Agentic 自主写库权限并持久化
    pub fn toggle_ai_allow_writes(&mut self) {
        let next = !self.ai.allow_writes;
        self.ai.allow_writes = next;
        self.ai_settings.allow_writes = next;
        if let Ok(json) = serde_json::to_string(&next) {
            let _ = self.store.set_pref(PREF_AI_ALLOW_WRITES, &json);
        }
    }

}

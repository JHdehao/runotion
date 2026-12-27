//! 全局与编辑器键盘快捷键分发（⌘K / ⌘T / ⌘W / ⌘J / ⌘Z / 行内富文本 ⌘B/I/E/Shift+S / `/` 与 `[[` 菜单导航）

use crate::state::{AiPanelMode, AppState, NavView};
use rune::{Key, KeyEvent, Tx};

pub(super) fn handle_global_key(st: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    // 每次交互前同步脏编辑
    st.flush_edits_to_store();

    // 全局快捷键
    if ev.is_command('k') {
        if st.palette_open {
            st.palette_open = false;
        } else {
            st.open_palette();
        }
        return true;
    }
    if ev.is_command('\\') {
        st.sidebar_open = !st.sidebar_open;
        return true;
    }
    if ev.is_command('t') {
        st.open_blank_new_tab();
        return true;
    }
    if ev.is_command('w')
        && let Some(tid) = st.active_tab_id.clone()
    {
        st.close_tab(&tid);
        return true;
    }
    if ev.is_command('j') {
        st.ai_mode = if st.ai_mode == AiPanelMode::SidePanel {
            AiPanelMode::Closed
        } else {
            AiPanelMode::SidePanel
        };
        return true;
    }
    if ev.is_command('z') {
        if ev.mods.shift {
            st.redo();
        } else {
            st.undo();
        }
        return true;
    }

    // `⌘K` 面板导航（搜索刷新已移至输入框 on_edit，避免按键预览读到上一帧查询且重复查库）
    if st.palette_open {
        let len = st.palette_hits.len();
        match ev.key {
            Key::Escape => {
                st.palette_open = false;
                return true;
            }
            Key::Down if len > 0 => {
                st.palette_idx = (st.palette_idx + 1) % len;
                return true;
            }
            Key::Up if len > 0 => {
                st.palette_idx = if st.palette_idx == 0 {
                    len - 1
                } else {
                    st.palette_idx - 1
                };
                return true;
            }
            _ => return false,
        }
    }

    // 编辑器块级/菜单按键共用的浮层与焦点守卫（与下方 Esc 阶梯保持同一份浮层清单）
    let modal_or_ai_focused = st.ai_input.focused
        || st.title_edit.focused
        || st.inline_ai.is_some()
        || has_blocking_overlay(st);
    // 菜单归属块失去编辑焦点或弹窗/AI 输入聚焦时，菜单视为过期并清理，避免吞键或误操作旧块
    let wiki_owned = !modal_or_ai_focused
        && st
            .wikilink_menu
            .as_ref()
            .is_some_and(|m| menu_block_focused(st, &m.block_id));
    let slash_owned = !modal_or_ai_focused
        && st
            .slash_menu
            .as_ref()
            .is_some_and(|m| menu_block_focused(st, &m.block_id));
    if st.wikilink_menu.is_some() && !wiki_owned {
        st.wikilink_menu = None;
    }
    if st.slash_menu.is_some() && !slash_owned {
        st.slash_menu = None;
    }

    // `[[` 双向链接菜单键盘导航（↑ / ↓ / Enter / Esc）
    if wiki_owned {
        let cands: Vec<runotion_core::Id> = st
            .filtered_wikilink_candidates()
            .into_iter()
            .map(|p| p.id.clone())
            .collect();
        let len = cands.len();
        match ev.key {
            Key::Escape => {
                st.wikilink_menu = None;
                return true;
            }
            Key::Down if len > 0 => {
                if let Some(m) = &mut st.wikilink_menu {
                    m.selected_idx = (m.selected_idx + 1) % len;
                }
                return true;
            }
            Key::Up if len > 0 => {
                if let Some(m) = &mut st.wikilink_menu {
                    m.selected_idx = if m.selected_idx == 0 {
                        len - 1
                    } else {
                        m.selected_idx - 1
                    };
                }
                return true;
            }
            Key::Enter if len > 0 => {
                let idx = st.wikilink_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);
                if let Some(pid) = cands.get(idx) {
                    st.insert_wikilink_to_page(pid);
                }
                return true;
            }
            _ => {}
        }
    }

    // `/` 斜杠菜单导航
    if slash_owned {
        let cmds = st.filtered_slash_commands();
        let len = cmds.len();
        match ev.key {
            Key::Escape => {
                st.slash_menu = None;
                return true;
            }
            Key::Down if len > 0 => {
                if let Some(m) = &mut st.slash_menu {
                    m.selected_idx = (m.selected_idx + 1) % len;
                }
                return true;
            }
            Key::Up if len > 0 => {
                if let Some(m) = &mut st.slash_menu {
                    m.selected_idx = if m.selected_idx == 0 {
                        len - 1
                    } else {
                        m.selected_idx - 1
                    };
                }
                return true;
            }
            Key::Enter if len > 0 => {
                let idx = st.slash_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);
                if let Some(cmd) = cmds.get(idx) {
                    st.execute_slash_command(cmd.id);
                }
                return true;
            }
            _ => {}
        }
    }

    // Esc 依次关闭浮层
    if ev.key == Key::Escape {
        if st.page_menu.is_some() {
            st.close_page_menu();
            return true;
        }
        if st.ai_model_picker_open {
            st.ai_model_picker_open = false;
            return true;
        }
        if st.settings_open {
            st.settings_open = false;
            return true;
        }
        if st.sidebar_custom_open {
            st.sidebar_custom_open = false;
            return true;
        }
        if st.page_peek.is_some() {
            st.close_page_peek();
            return true;
        }
        if st.row_peek.is_some() {
            st.close_row_peek();
            return true;
        }
        if st.templates_open {
            st.templates_open = false;
            return true;
        }
        if st.import_sync_open {
            st.import_sync_open = false;
            return true;
        }
        if st.ai_settings_open {
            st.ai_settings_open = false;
            return true;
        }
        if st.ai_threads_drawer_open {
            st.ai_threads_drawer_open = false;
            return true;
        }
        if st.inline_ai.is_some() {
            close_inline_ai_session(st);
            return true;
        }
        if st.block_menu_id.is_some() {
            st.block_menu_id = None;
            return true;
        }
        if st.toc_open {
            st.toc_open = false;
            return true;
        }
        if st.style_popover_open {
            st.style_popover_open = false;
            return true;
        }
        if st.history_open {
            st.history_open = false;
            return true;
        }
        if st.trash_open {
            st.trash_open = false;
            st.trash_confirm_id = None;
            return true;
        }
        if st.ai_mode != AiPanelMode::Closed {
            st.ai_mode = AiPanelMode::Closed;
            return true;
        }
    }

    // 编辑器块级按键：仅在正文块实际聚焦且无浮层/AI 输入聚焦时生效，避免截胡 AI 输入框或弹窗的 Backspace/Tab
    if st.nav_view == NavView::Page
        && !modal_or_ai_focused
        && let Some(bid) = st.focused_block_id.clone()
        && st.block_edits.get(&bid).is_some_and(|e| e.focused)
    {
        if ev.is_command('b') {
            return st.toggle_inline_format("**");
        }
        if ev.is_command('i') {
            return st.toggle_inline_format("*");
        }
        if ev.is_command('e') {
            return st.toggle_inline_format("`");
        }
        if ev.is_command('s') && ev.mods.shift {
            return st.toggle_inline_format("~~");
        }
        if matches!(&ev.key, Key::Text(s) if s == " ")
            && !ev.mods.cmd
            && !ev.mods.ctrl
            && st
                .block_edits
                .get(&bid)
                .is_some_and(|e| e.text.is_empty())
        {
            st.open_inline_ai(&bid, "空行 AI 写作");
            return true;
        }
        if ev.key == Key::Backspace && !ev.mods.cmd && !ev.mods.ctrl {
            return st.handle_backspace_at_start(&bid);
        }
        // 代码块内普通 Enter 保留换行；Cmd/Ctrl+Enter 才退出并拆分出新段落
        if ev.key == Key::Enter
            && (ev.mods.cmd || ev.mods.ctrl)
            && st
                .active_blocks
                .iter()
                .find(|b| b.id == bid)
                .is_some_and(|b| matches!(b.kind, runotion_core::BlockKind::Code { .. }))
        {
            st.split_block_on_enter(&bid);
            return true;
        }
        if ev.key == Key::Tab {
            st.indent_block(&bid, ev.mods.shift);
            return true;
        }
    }

    false
}

/// 模态浮层/抽屉/弹窗打开时，块级快捷键必须让位（Esc 阶梯逐层关闭的层级与此清单保持一致）
fn has_blocking_overlay(st: &AppState) -> bool {
    st.palette_open
        || st.settings_open
        || st.sidebar_custom_open
        || st.page_menu.is_some()
        || st.page_peek.is_some()
        || st.import_sync_open
        || st.templates_open
        || st.history_open
        || st.row_peek.is_some()
        || st.ai_settings_open
        || st.ai_model_picker_open
        || st.trash_open
        || st.toc_open
        || st.style_popover_open
        || st.block_menu_id.is_some()
        || st.ai_threads_drawer_open
        || st.mobile_drawer_open
        || st.db_add_prop_open
        || st.db_search.focused
}

/// 同步收尾当前活跃的 Inline AI 运行并关闭内联命令条：
/// 仅调用 `stop_ai()` 会留下仍登记的旧运行，下一次 Inline 请求启动时其收尾回调会污染新会话状态。
pub(super) fn close_inline_ai_session(st: &mut AppState) {
    st.stop_ai();
    if let Some(seq) = st
        .ai
        .active
        .as_ref()
        .filter(|run| matches!(run.target, crate::ai_bridge::RunTarget::Inline))
        .map(|run| run.seq)
    {
        st.finish_ai_run(seq, Err("已停止生成".to_string()));
    }
    st.inline_ai = None;
}

fn menu_block_focused(st: &AppState, block_id: &runotion_core::Id) -> bool {
    st.nav_view == NavView::Page
        && st.focused_block_id.as_ref() == Some(block_id)
        && st.block_edits.get(block_id).is_some_and(|e| e.focused)
}

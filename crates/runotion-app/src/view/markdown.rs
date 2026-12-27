//! 轻量纯 Rust Markdown 渲染器（零外部依赖，全端兼容 iOS/Android/Linux）：
//! - 供 AI 对话消息气泡与 Inline AI 建议预览结构化渲染（标题、列表、引用、代码块、分割线、加粗/斜体/行内代码/链接/删除线）
//! - 提供 `inline_markdown_decorations` 供未聚焦编辑器块通过 `El::spans + El::conceal` 隐去裸 `**` 并呈现富文本样式

use crate::theme::{NotionTheme, radius, ui_ty};
use rune::{El, Span, TextStyle, col, el, row, text};
use std::ops::Range;

/// 将 Markdown 文本渲染为 Notion 风格结构化视图（绝不暴露原始 `**` 等语法标记）
pub fn render_markdown(src: &str, t: &NotionTheme) -> El {
    let mut root = col().w_full().shrink().min_w(0.0).gap(6.0);
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines: Vec<&str> = Vec::new();
    let mut para_lines: Vec<&str> = Vec::new();

    let flush_para = |root: El, para: &mut Vec<&str>| -> El {
        if para.is_empty() {
            return root;
        }
        let joined = para.join("\n");
        para.clear();
        root.child(render_inline_text(&joined, ui_ty::MD_BODY, t.ink, t))
    };

    let flush_code = |root: El, lang: &mut String, lines: &mut Vec<&str>| -> El {
        let code_body = lines.join("\n");
        let lang_label = lang.trim().to_string();
        lines.clear();
        lang.clear();

        let mut card = col()
            .w_full()
            .shrink()
            .min_w(0.0)
            .px(10.0)
            .py(8.0)
            .gap(4.0)
            .radius(radius::SM)
            .fill(t.code_bg)
            .border(1.0, t.border);
        if !lang_label.is_empty() {
            card = card.child(
                text(lang_label)
                    .font(ui_ty::CODE_LANG)
                    .color(t.ink_muted),
            );
        }
        card = card.child(
            text(code_body)
                .font(ui_ty::MD_CODE)
                .color(t.ink)
                .w_full()
                .wrap(),
        );
        root.child(card)
    };

    for raw_line in src.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();

        if let Some(rest) = trimmed.strip_prefix("```") {
            root = flush_para(root, &mut para_lines);
            if in_code {
                root = flush_code(root, &mut code_lang, &mut code_lines);
                in_code = false;
            } else {
                in_code = true;
                code_lang = rest.trim().to_string();
            }
            continue;
        }

        if in_code {
            code_lines.push(line);
            continue;
        }

        if trimmed.is_empty() {
            root = flush_para(root, &mut para_lines);
            continue;
        }

        if is_horizontal_rule(trimmed) {
            root = flush_para(root, &mut para_lines);
            root = root.child(el().w_full().py(4.0).child(el().w_full().h(1.0).fill(t.divider)));
            continue;
        }

        if let Some((level, body)) = parse_heading(trimmed) {
            root = flush_para(root, &mut para_lines);
            let style = match level {
                1 => ui_ty::MD_H1,
                2 => ui_ty::MD_H2,
                _ => ui_ty::MD_H3,
            };
            root = root.child(
                el().w_full()
                    .pt(2.0)
                    .child(render_inline_text(body, style, t.ink, t)),
            );
            continue;
        }

        if let Some(body) = trimmed.strip_prefix("> ").or_else(|| {
            if trimmed == ">" { Some("") } else { None }
        }) {
            root = flush_para(root, &mut para_lines);
            root = root.child(
                row()
                    .w_full()
                    .shrink()
                    .min_w(0.0)
                    .pl(10.0)
                    .py(2.0)
                    .border_sides([0.0, 0.0, 0.0, 2.5], t.ai_border)
                    .child(
                        el().grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(render_inline_text(body, ui_ty::MD_BODY, t.ink_secondary, t)),
                    ),
            );
            continue;
        }

        let indent_spaces = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
        let indent_px = ((indent_spaces / 2).min(4) as f32) * 14.0;

        if let Some((checked, body)) = parse_task_item(trimmed) {
            root = flush_para(root, &mut para_lines);
            let marker = if checked { "☑" } else { "☐" };
            let fg = if checked { t.ink_muted } else { t.ink };
            root = root.child(
                row()
                    .w_full()
                    .shrink()
                    .min_w(0.0)
                    .pl(indent_px)
                    .gap(6.0)
                    .child(
                        text(marker)
                            .font(ui_ty::MD_BODY)
                            .color(if checked { t.ai_accent } else { t.ink_muted }),
                    )
                    .child(
                        el().grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(render_inline_text(body, ui_ty::MD_BODY, fg, t)),
                    ),
            );
            continue;
        }

        if let Some(body) = parse_unordered_item(trimmed) {
            root = flush_para(root, &mut para_lines);
            root = root.child(
                row()
                    .w_full()
                    .shrink()
                    .min_w(0.0)
                    .pl(indent_px)
                    .gap(6.0)
                    .child(
                        el().w(12.0)
                            .center()
                            .child(text("•").font(ui_ty::MD_BODY).color(t.ink_secondary)),
                    )
                    .child(
                        el().grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(render_inline_text(body, ui_ty::MD_BODY, t.ink, t)),
                    ),
            );
            continue;
        }

        if let Some((num_label, body)) = parse_ordered_item(trimmed) {
            root = flush_para(root, &mut para_lines);
            root = root.child(
                row()
                    .w_full()
                    .shrink()
                    .min_w(0.0)
                    .pl(indent_px)
                    .gap(6.0)
                    .child(
                        text(num_label)
                            .font(ui_ty::MD_BODY)
                            .color(t.ink_secondary),
                    )
                    .child(
                        el().grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(render_inline_text(body, ui_ty::MD_BODY, t.ink, t)),
                    ),
            );
            continue;
        }

        para_lines.push(line);
    }

    root = flush_para(root, &mut para_lines);
    if in_code {
        root = flush_code(root, &mut code_lang, &mut code_lines);
    }
    root
}

/// 将单段文本按行内 Markdown 解析并用 `El::spans` 渲染
pub fn render_inline_text(src: &str, style: TextStyle, color: rune::Color, t: &NotionTheme) -> El {
    let (plain, spans) = parse_inline_markdown(src, t);
    let el = text(plain).font(style).color(color).w_full().wrap();
    if spans.is_empty() {
        el
    } else {
        el.spans(spans)
    }
}

/// 行内 Markdown 解析（返回剥离定界符后的纯文本与对应的 Rune `Span` 列表）
pub fn parse_inline_markdown(src: &str, t: &NotionTheme) -> (String, Vec<Span>) {
    let mut out = String::with_capacity(src.len());
    let mut spans = Vec::new();
    parse_inline_rec(src, t, &mut out, &mut spans, 0);
    (out, spans)
}

/// 为编辑器内未聚焦的 `text_input` 计算行内样式与需隐藏的定界符字节区间（`El::spans + El::conceal`）
pub fn inline_markdown_decorations(
    src: &str,
    t: &NotionTheme,
) -> (Vec<Span>, Vec<Range<usize>>) {
    let mut spans = Vec::new();
    let mut concealed = Vec::new();
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // 反斜杠转义 Markdown 符号：隐藏反斜杠本身，保留被转义字符
        if bytes[i] == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if matches!(
                next,
                b'*' | b'_' | b'`' | b'~' | b'[' | b']' | b'(' | b')' | b'\\' | b'#'
            ) {
                concealed.push(i..i + 1);
                i += 2;
                continue;
            }
        }

        // 行内代码 `code`
        if bytes[i] == b'`'
            && let Some(rel_end) = src[i + 1..].find('`')
            && rel_end > 0
        {
            let content_start = i + 1;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 1);
            spans.push(
                Span::new(content_start, content_end)
                    .mono()
                    .bg(t.code_bg, 2.0),
            );
            i = content_end + 1;
            continue;
        }

        // 粗斜体 ***text***（必须先于 ** 匹配）
        if src[i..].starts_with("***")
            && let Some(rel_end) = find_closing_delim(src, i + 3, "***")
            && rel_end > 0
        {
            let content_start = i + 3;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 3);
            spans.push(Span::new(content_start, content_end).weight(650.0).italic());
            i = content_end + 3;
            continue;
        }

        // 加粗 **text**
        if src[i..].starts_with("**")
            && let Some(rel_end) = find_closing_delim(src, i + 2, "**")
            && rel_end > 0
        {
            let content_start = i + 2;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 2);
            spans.push(Span::new(content_start, content_end).weight(650.0));
            i = content_end + 2;
            continue;
        }

        // 加粗 __text__（与 parse_inline_rec 边界规则一致）
        if src[i..].starts_with("__")
            && !prev_is_alnum(src, i)
            && let Some(rel_end) = find_closing_delim(src, i + 2, "__")
            && rel_end > 0
            && !next_is_alnum(src, i + 2 + rel_end + 2)
        {
            let content_start = i + 2;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 2);
            spans.push(Span::new(content_start, content_end).weight(650.0));
            i = content_end + 2;
            continue;
        }

        // 删除线 ~~text~~
        if src[i..].starts_with("~~")
            && let Some(rel_end) = find_closing_delim(src, i + 2, "~~")
            && rel_end > 0
        {
            let content_start = i + 2;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 2);
            spans.push(Span::new(content_start, content_end).color(t.ink_muted));
            i = content_end + 2;
            continue;
        }

        // 斜体 *text*（排除 ** 及孤立空格后星号，与 parse_inline_rec 一致）
        if bytes[i] == b'*'
            && !src[i..].starts_with("**")
            && !src[i + 1..].starts_with(' ')
            && let Some(rel_end) = find_closing_single_star(src, i + 1)
            && rel_end > 0
        {
            let content_start = i + 1;
            let content_end = content_start + rel_end;
            concealed.push(i..content_start);
            concealed.push(content_end..content_end + 1);
            spans.push(Span::new(content_start, content_end).italic());
            i = content_end + 1;
            continue;
        }

        if let Some(ch) = src[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    (spans, concealed)
}

fn parse_inline_rec(
    src: &str,
    t: &NotionTheme,
    out: &mut String,
    spans: &mut Vec<Span>,
    depth: u8,
) {
    if depth >= 6 {
        out.push_str(src);
        return;
    }
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // 反斜杠转义 Markdown 符号
        if bytes[i] == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if matches!(
                next,
                b'*' | b'_' | b'`' | b'~' | b'[' | b']' | b'(' | b')' | b'\\' | b'#'
            ) {
                out.push(next as char);
                i += 2;
                continue;
            }
        }

        // 行内代码 `code`
        if bytes[i] == b'`'
            && let Some(rel_end) = src[i + 1..].find('`')
            && rel_end > 0
        {
            let inner = &src[i + 1..i + 1 + rel_end];
            let start = out.len();
            out.push_str(inner);
            let end = out.len();
            spans.push(
                Span::new(start, end)
                    .mono()
                    .bg(t.code_bg, 2.5)
                    .color(t.ink),
            );
            i = i + 1 + rel_end + 1;
            continue;
        }

        // 粗斜体 ***text***
        if src[i..].starts_with("***")
            && let Some(rel_end) = find_closing_delim(src, i + 3, "***")
            && rel_end > 0
        {
            let inner = &src[i + 3..i + 3 + rel_end];
            let start = out.len();
            parse_inline_rec(inner, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).weight(650.0).italic());
            }
            i = i + 3 + rel_end + 3;
            continue;
        }

        // 加粗 **text** 或 __text__
        if src[i..].starts_with("**")
            && let Some(rel_end) = find_closing_delim(src, i + 2, "**")
            && rel_end > 0
        {
            let inner = &src[i + 2..i + 2 + rel_end];
            let start = out.len();
            parse_inline_rec(inner, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).weight(650.0));
            }
            i = i + 2 + rel_end + 2;
            continue;
        }
        if src[i..].starts_with("__")
            && !prev_is_alnum(src, i)
            && let Some(rel_end) = find_closing_delim(src, i + 2, "__")
            && rel_end > 0
            && !next_is_alnum(src, i + 2 + rel_end + 2)
        {
            let inner = &src[i + 2..i + 2 + rel_end];
            let start = out.len();
            parse_inline_rec(inner, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).weight(650.0));
            }
            i = i + 2 + rel_end + 2;
            continue;
        }

        // 删除线 ~~text~~
        if src[i..].starts_with("~~")
            && let Some(rel_end) = find_closing_delim(src, i + 2, "~~")
            && rel_end > 0
        {
            let inner = &src[i + 2..i + 2 + rel_end];
            let start = out.len();
            parse_inline_rec(inner, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).color(t.ink_muted));
            }
            i = i + 2 + rel_end + 2;
            continue;
        }

        // 斜体 *text*（排除 ** 及孤立空格后星号）
        if bytes[i] == b'*'
            && !src[i..].starts_with("**")
            && !src[i + 1..].starts_with(' ')
            && let Some(rel_end) = find_closing_single_star(src, i + 1)
            && rel_end > 0
        {
            let inner = &src[i + 1..i + 1 + rel_end];
            let start = out.len();
            parse_inline_rec(inner, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).italic());
            }
            i = i + 1 + rel_end + 1;
            continue;
        }

        // 行内链接 [label](url)
        if bytes[i] == b'['
            && let Some((label, next_idx)) = parse_link(src, i)
        {
            let start = out.len();
            parse_inline_rec(label, t, out, spans, depth + 1);
            let end = out.len();
            if end > start {
                spans.push(Span::new(start, end).color(t.blue).underline(t.blue));
            }
            i = next_idx;
            continue;
        }

        if let Some(ch) = src[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
}

fn find_closing_delim(src: &str, start: usize, delim: &str) -> Option<usize> {
    let slice = src.get(start..)?;
    let mut offset = 0;
    while let Some(pos) = slice[offset..].find(delim) {
        let abs = offset + pos;
        // 跳过反斜杠转义
        if abs > 0 && slice.as_bytes()[abs - 1] == b'\\' {
            offset = abs + delim.len();
            continue;
        }
        return Some(abs);
    }
    None
}

fn find_closing_single_star(src: &str, start: usize) -> Option<usize> {
    let slice = src.get(start..)?;
    let bytes = slice.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'*' {
            // 跳过内部成对的 **
            if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                i += 2;
                continue;
            }
            if i > 0 && bytes[i - 1] != b' ' {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn parse_link(src: &str, start: usize) -> Option<(&str, usize)> {
    let rest = src.get(start + 1..)?;
    let close_bracket = rest.find("](")?;
    let label = &rest[..close_bracket];
    if label.is_empty() || label.contains('\n') {
        return None;
    }
    let after_open_paren = start + 1 + close_bracket + 2;
    let url_rest = src.get(after_open_paren..)?;
    // 括号配平定位链接结束位置，允许 URL 内含成对括号（如 Wikipedia 的 Foo_(bar)）
    let mut depth = 1usize;
    let mut close_paren = None;
    for (idx, ch) in url_rest.char_indices() {
        match ch {
            '\n' => return None,
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_paren = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_paren = close_paren?;
    let url = &url_rest[..close_paren];
    if url.contains('\n') {
        return None;
    }
    Some((label, after_open_paren + close_paren + 1))
}

fn prev_is_alnum(src: &str, idx: usize) -> bool {
    src.get(..idx)
        .and_then(|s| s.chars().next_back())
        .is_some_and(char::is_alphanumeric)
}

fn next_is_alnum(src: &str, idx: usize) -> bool {
    src.get(idx..)
        .and_then(|s| s.chars().next())
        .is_some_and(char::is_alphanumeric)
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let mut chars = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut count = 1usize;
    for c in chars {
        if c != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    let body = rest.strip_prefix(' ')?;
    Some((hashes.min(3) as u8, body.trim()))
}

fn parse_task_item(trimmed: &str) -> Option<(bool, &str)> {
    for prefix in ["- [x] ", "- [X] ", "* [x] ", "* [X] "] {
        if let Some(body) = trimmed.strip_prefix(prefix) {
            return Some((true, body));
        }
    }
    for prefix in ["- [ ] ", "* [ ] "] {
        if let Some(body) = trimmed.strip_prefix(prefix) {
            return Some((false, body));
        }
    }
    None
}

fn parse_unordered_item(trimmed: &str) -> Option<&str> {
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
        .or_else(|| trimmed.strip_prefix("• "))
}

fn parse_ordered_item(trimmed: &str) -> Option<(String, &str)> {
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let rest = trimmed.get(digits..)?;
    if let Some(body) = rest.strip_prefix(". ") {
        return Some((format!("{}.", &trimmed[..digits]), body));
    }
    if let Some(body) = rest.strip_prefix(") ") {
        return Some((format!("{}.", &trimmed[..digits]), body));
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_strips_bold_code_italic_and_links() {
        let t = NotionTheme::light();
        let src = "1. **在页面里添加\"重要\"标记**——使用 `callout` 或 *斜体* 和 [文档](https://example.com)";
        let (plain, spans) = parse_inline_markdown(src, &t);
        assert!(!plain.contains("**"));
        assert!(!plain.contains('`'));
        assert!(plain.contains("在页面里添加\"重要\"标记"));
        assert!(plain.contains("callout"));
        assert!(plain.contains("斜体"));
        assert!(plain.contains("文档"));
        assert!(!plain.contains("https://example.com"));
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[0].weight, Some(650.0));
        assert!(spans[1].mono);
        assert!(spans[2].italic);
        assert!(spans[3].underline.is_some());
    }

    #[test]
    fn inline_markdown_decorations_conceals_markers() {
        let t = NotionTheme::light();
        let src = "重点：**加粗内容**与`code`";
        let (spans, concealed) = inline_markdown_decorations(src, &t);
        assert_eq!(spans.len(), 2);
        assert_eq!(concealed.len(), 4);
        assert_eq!(&src[concealed[0].clone()], "**");
        assert_eq!(&src[concealed[1].clone()], "**");
        assert_eq!(&src[concealed[2].clone()], "`");
        assert_eq!(&src[concealed[3].clone()], "`");
    }
}

//! 图片块渲染子模块（未选图占位卡 + 原生文件选择器 + GPU 渲染预览 + 宽度调节与图注编辑）

use crate::i18n::Locale;
use crate::state::AppState;
use crate::state::media::CachedImage;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, FileDialogOptions, SurfaceFit, Tx, col, el, row, text, text_input};
use runotion_core::{Block, BlockKind, Id};

/// 渲染 `BlockKind::Image` 块：空态显示选图与路径卡片，已绑定显示 GPU 图片、尺寸胶囊与图注框
pub(super) fn render_image_block(
    s: &AppState,
    block: &Block,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let BlockKind::Image {
        url,
        caption,
        width_pct,
        ..
    } = &block.kind
    else {
        return el();
    };

    let Some(img_url) = url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return render_empty_image_picker(s, &block.id, t);
    };

    let bid_replace = block.id.clone();
    let bid_del = block.id.clone();
    let bid_50 = block.id.clone();
    let bid_75 = block.id.clone();
    let bid_100 = block.id.clone();
    let bid_cap = block.id.clone();
    let pct = (*width_pct).clamp(30, 100);
    let show_toolbar = m.is_mobile()
        || s.hovered_block_id.as_ref() == Some(&block.id)
        || s.block_menu_id.as_ref() == Some(&block.id);

    let toolbar = if show_toolbar {
        row()
            .w_full()
            .pb(4.0)
            .gap(4.0)
            .center_y()
            .child(width_pill("img-w-50", &block.id, "50%", pct == 50, t, move |st| {
                st.set_block_image_width(&bid_50, 50);
            }))
            .child(width_pill("img-w-75", &block.id, "75%", pct == 75, t, move |st| {
                st.set_block_image_width(&bid_75, 75);
            }))
            .child(width_pill("img-w-100", &block.id, "100%", pct >= 95, t, move |st| {
                st.set_block_image_width(&bid_100, 100);
            }))
            .child(el().grow(1.0))
            .child(
                el().key(format!("img-replace-{}", block.id))
                    .h(24.0)
                    .px(8.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState, tx: &mut Tx| {
                        let target_id = bid_replace.clone();
                        let opts = image_dialog_options(st.locale);
                        tx.open_file(opts, move |st: &mut AppState, res, _| match res {
                            Ok(Some(path)) => st.set_block_image_from_path(&target_id, &path),
                            Ok(None) => {}
                            Err(e) => {
                                st.status_toast = Some(match st.locale {
                                    Locale::ZhCn => format!("无法打开图片选择器：{e}"),
                                    Locale::EnUs => format!("Unable to open image picker: {e}"),
                                });
                            }
                        });
                    })
                    .child(
                        text(s.locale.t("更换图片", "Replace"))
                            .font(ui_ty::MICRO)
                            .color(t.ink_secondary),
                    ),
            )
            .child(
                el().key(format!("img-del-{}", block.id))
                    .h(24.0)
                    .px(8.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .hover(t.danger_soft)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.delete_block(&bid_del))
                    .child(
                        text(s.locale.t("删除", "Delete"))
                            .font(ui_ty::MICRO)
                            .color(t.danger),
                    ),
            )
    } else {
        row().w_full().h(4.0)
    };

    let media_frame = match s.image_cache.get(img_url) {
        Some(CachedImage::Loaded {
            pixels,
            width,
            height,
        }) => {
            let ratio = (*width as f32 / (*height).max(1) as f32).clamp(0.25, 4.5);
            let mut img_box = el()
                .key(format!("img-gpu-{}", block.id))
                .w_full()
                .max_h(if m.is_mobile() { 360.0 } else { 520.0 })
                .aspect_ratio(ratio)
                .radius(radius::MD)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .pixels_fit(pixels, SurfaceFit::Fit);
            if pct < 95 {
                let target_w = if m.is_mobile() {
                    (320.0 * f32::from(pct) / 100.0).max(160.0)
                } else {
                    (680.0 * f32::from(pct) / 100.0).max(240.0)
                };
                img_box = img_box.max_w(target_w);
            }
            img_box
        }
        Some(CachedImage::Failed(reason)) => row()
            .key(format!("img-err-{}", block.id))
            .w_full()
            .px(14.0)
            .py(14.0)
            .gap(10.0)
            .center_y()
            .radius(radius::MD)
            .fill(t.surface_subtle)
            .border(1.0, t.border)
            .child(ic(&icons::IMAGE, sz::DESK_ACTION, t.ink_muted))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(
                        text(reason.as_str())
                            .font(ui_ty::CAPTION)
                            .color(t.ink_secondary)
                            .wrap(),
                    )
                    .child(
                        text(img_url)
                            .font(ui_ty::MICRO)
                            .color(t.ink_muted)
                            .truncate(),
                    ),
            ),
        None => row()
            .key(format!("img-loading-{}", block.id))
            .w_full()
            .px(14.0)
            .py(14.0)
            .gap(8.0)
            .center_y()
            .radius(radius::MD)
            .fill(t.surface_subtle)
            .border(1.0, t.border)
            .child(ic(&icons::IMAGE, sz::DESK_ACTION, t.ink_muted))
            .child(
                text(s.locale.t("图片加载中…", "Loading image…"))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_muted),
            ),
    };

    let mut card = col()
        .key(format!("img-blk-{}", block.id))
        .w_full()
        .my(6.0)
        .gap(4.0)
        .child(toolbar)
        .child(media_frame);

    // 图注始终以块中持久化的 caption 兜底渲染，不依赖 block_edits 是否已预热
    let ph = s.locale.t("添加图片说明…", "Add a caption…");
    let cap_fallback = caption.clone();
    let fallback_edit = rune::TextEdit::new(caption);
    let cap_edit = s.block_edits.get(&block.id).unwrap_or(&fallback_edit);
    card = card.child(
        el().w_full().pt(2.0).child(
            text_input(cap_edit, ui_ty::CAPTION)
                .key(format!("img-cap-{}", block.id))
                .label(ph)
                .placeholder(ph, t.ink_placeholder)
                .color(t.ink_muted)
                .w_full()
                .on_edit(move |st: &mut AppState| {
                    st.block_edits
                        .entry(bid_cap.clone())
                        .or_insert_with(|| rune::TextEdit::new(&cap_fallback))
                }),
        ),
    );

    card
}

fn render_empty_image_picker(s: &AppState, block_id: &Id, t: &NotionTheme) -> El {
    let bid_pick = block_id.clone();
    let bid_edit = block_id.clone();
    let bid_submit = block_id.clone();
    let bid_apply = block_id.clone();
    let bid_del = block_id.clone();

    let empty_edit = rune::TextEdit::new("");
    let path_edit = s.image_path_edits.get(block_id).unwrap_or(&empty_edit);

    col()
        .key(format!("img-empty-{block_id}"))
        .w_full()
        .my(6.0)
        .px(16.0)
        .py(14.0)
        .gap(10.0)
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border_strong)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(ic(&icons::IMAGE, sz::DESK_ACTION, t.ink_secondary))
                .child(
                    text(s.locale.t(
                        "添加图片（支持 PNG / JPG / WebP / GIF，也可直接拖图进页面）",
                        "Add an image (PNG / JPG / WebP / GIF, or drop files onto the page)",
                    ))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_secondary)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .wrap(),
                )
                .child(
                    el().key(format!("img-pick-{block_id}"))
                        .h(28.0)
                        .px(12.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.blue)
                        .hover(t.blue_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState, tx: &mut Tx| {
                            let target_id = bid_pick.clone();
                            let opts = image_dialog_options(st.locale);
                            tx.open_file(opts, move |st: &mut AppState, res, _| match res {
                                Ok(Some(path)) => st.set_block_image_from_path(&target_id, &path),
                                Ok(None) => {}
                                Err(e) => {
                                    st.status_toast = Some(match st.locale {
                                        Locale::ZhCn => format!("无法打开图片选择器：{e}"),
                                        Locale::EnUs => format!("Unable to open image picker: {e}"),
                                    });
                                }
                            });
                        })
                        .child(
                            text(s.locale.t("选择本地图片…", "Choose Image…"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_inverse),
                        ),
                )
                .child(
                    el().key(format!("img-empty-del-{block_id}"))
                        .size(26.0, 26.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.delete_block(&bid_del))
                        .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::SM)
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .child(
                            text_input(path_edit, ui_ty::CAPTION)
                                .key(format!("img-path-input-{block_id}"))
                                .label(s.locale.t("图片路径", "Image Path"))
                                .placeholder(
                                    s.locale.t(
                                        "或粘贴本地图片绝对路径后回车…",
                                        "Or paste a local image file path and press Enter…",
                                    ),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(move |st: &mut AppState| {
                                    st.image_path_edits
                                        .entry(bid_edit.clone())
                                        .or_insert_with(|| rune::TextEdit::new(""))
                                })
                                .on_submit(move |st: &mut AppState, _tx| {
                                    st.submit_block_image_path_input(&bid_submit);
                                }),
                        ),
                )
                .child(
                    el().key(format!("img-path-apply-{block_id}"))
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            st.submit_block_image_path_input(&bid_apply);
                        })
                        .child(
                            text(s.locale.t("插入", "Insert"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                ),
        )
}

fn width_pill(
    prefix: &'static str,
    block_id: &Id,
    label: &'static str,
    active: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(format!("{prefix}-{block_id}"))
        .h(24.0)
        .px(8.0)
        .radius(radius::SM)
        .center()
        .fill(if active { t.active } else { t.surface_subtle })
        .border(1.0, if active { t.border_strong } else { t.border })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::MICRO)
                .color(if active { t.ink } else { t.ink_muted }),
        )
}

fn image_dialog_options(locale: Locale) -> FileDialogOptions {
    FileDialogOptions {
        title: locale.t("选择要插入的图片", "Choose an Image to Insert").to_string(),
        ..Default::default()
    }
    .filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
}

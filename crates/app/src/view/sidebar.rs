//! 清单切换栏：横向 chip 行（全部 + 各清单 + 新建），右侧为当前清单的编辑/删除。
//!
//! 小窗宽度有限，侧栏会挤占任务区，因此改为顶部横向 chip 行，
//! 与主流待办应用的小部件心智模型一致；清单增删走对话框，不进入二级页面。
//!
//! chip 用组件库的 `Button`（选中 = Primary，未选中 = Ghost）：选中态、悬停态、
//! 焦点环都由组件给，不再自己拼圆角底色 div。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme_ext as tx;

use super::RootView;

pub fn render_vault_bar(view: &RootView, cx: &mut Context<RootView>) -> Div {
    let mut chips = div()
        .id("vault-bar")
        // gpui 的 div 默认主轴是**纵向**：不显式 flex_row，chip 会竖排（BUG-0004）
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .child(vault_chip(
            "vault-all",
            "全部",
            Some(view.total_active),
            view.filter_vault.is_none(),
            cx.listener(|this, _, _, cx| {
                this.filter_vault = None;
                // 切换筛选时附加行的清单选择退回「跟随筛选」
                this.quick_vault = None;
                this.reload(cx);
            }),
        ));

    for vault in &view.vaults {
        let id = vault.id.clone();
        let selected = view.filter_vault.as_deref() == Some(vault.id.as_str());
        let count = view.vault_counts.get(&vault.id).copied().unwrap_or(0);
        chips = chips.child(vault_chip(
            SharedString::from(format!("vault-{}", vault.id)),
            &vault.name,
            Some(count),
            selected,
            cx.listener(move |this: &mut RootView, _, _, cx| {
                this.filter_vault = Some(id.clone());
                this.quick_vault = None;
                this.reload(cx);
            }),
        ));
    }

    // 新建清单
    let add = Button::new("vault-new")
        .label("＋")
        .ghost()
        .xsmall()
        .tooltip("新建清单")
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_vault_editor(window, cx, None);
        }));

    // 当前清单的编辑 / 删除
    let actions = match view.filter_vault.clone() {
        Some(id) => {
            let edit_id = id.clone();
            let del_id = id.clone();
            let del_name = view
                .vaults
                .iter()
                .find(|v| v.id == id)
                .map(|v| v.name.clone())
                .unwrap_or_default();
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    Button::new("vault-edit")
                        .label("✎")
                        .ghost()
                        .xsmall()
                        .tooltip("重命名清单")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_vault_editor(window, cx, Some(edit_id.clone()));
                        })),
                )
                .child(
                    Button::new("vault-delete")
                        .label("✕")
                        .ghost()
                        .xsmall()
                        .danger()
                        .tooltip("删除清单")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_confirm_delete_vault(
                                window,
                                cx,
                                del_id.clone(),
                                del_name.clone(),
                            );
                        })),
                )
        }
        None => div(),
    };

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_3()
        .h(px(tx::CHIP_ROW_H))
        .border_b_1()
        .border_color(tx::rgba(tx::BORDER))
        .bg(tx::rgba(tx::BG_SUB))
        .child(chips)
        .child(add)
        .child(actions)
}

fn vault_chip(
    id: impl Into<ElementId>,
    label: &str,
    count: Option<i64>,
    selected: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let text = match count {
        Some(c) if c > 0 => format!("{label} {c}"),
        _ => label.to_string(),
    };
    let button = Button::new(id.into())
        .label(text)
        .xsmall()
        // 全圆角胶囊：组件只提供到 Large 的预设，直接给像素值
        .rounded(px(999.0))
        .on_click(on_click);
    if selected {
        button.primary()
    } else {
        button.ghost()
    }
}

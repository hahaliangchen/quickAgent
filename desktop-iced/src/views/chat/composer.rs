use crate::icons::{UiIcon, ui_icon};
use crate::kernel::{FileOpenKind, classify_file_open_kind, workspace_basename};
use crate::markdown_view::MarkdownMedia;
use crate::state::{AppRuntime, Message, ModelPickerTarget, PermissionTarget, QueueAction, SidebarMode};
use crate::text_cache::MacTextCache;
use crate::theme::*;
use crate::views::ui::view_model_trigger;
use crate::views::{semibold_font, ui_font};
use crate::widgets::leaf_dot;
use iced::keyboard::{Key, key::Named};
use iced::widget::{Id, button, column, container, row, space, text, text_editor, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

pub(super) use super::composer_attachments::attachment_type_label;
use super::composer_attachments::view_composer_attachments;
use super::composer_popups::{
    view_composer_completion, view_composer_permissions, view_composer_workspace_picker,
};
pub use super::composer_usage::view_context_usage_pill;
use super::{truncate_single_line, view_copied_file_link, view_user_attachments};

// =========================================================================
// T06 · REACT-PARITY PURE-PAPER COMPOSER (`Composer.tsx` + `PermissionPicker.tsx` + `ContextRing.tsx`)
// =========================================================================

pub(super) fn composer_tip<'a, M: 'a>(
    target: impl Into<Element<'a, M>>,
    tip: String,
    p: Palette,
) -> Element<'a, M> {
    let fg = rgba(p.ink_1);
    tooltip(
        target,
        container(
            text(tip)
                .size(11.5)
                .shaping(text::Shaping::Advanced)
                .color(fg),
        )
        .max_width(320.0)
        .padding([6, 10])
        .style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())),
        tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

pub(crate) fn view_user_text<'a>(
    body: &str, width: f32, p: Palette, cache: &MacTextCache, workspace: &str,
) -> iced::widget::Column<'a, Message> {
    let (message, links) = crate::kernel::split_copied_file_links(body);
    let mut content = column![].spacing(5);
    for token in links {
        if let Some(chip) = view_copied_file_link(&token, None, p) {
            content = content.push(chip);
        }
    }
    if !message.trim().is_empty() {
        content = content.push(crate::markdown_view::render_user_message(
            &message, width, p, cache, MarkdownMedia { workspace: workspace, document: None, visual_cache: None, task_id: None },
            |code| Message::CopyToClipboard(code, "已复制代码块".into()), Message::OpenLink,
        ));
    }
    content
}

pub(super) fn scope_composer_links<'a>(
    element: Element<'a, Message>, target: PermissionTarget, task_id: Option<&str>,
) -> Element<'a, Message> {
    if target == PermissionTarget::CodeChat && let Some(task_id) = task_id {
        let task_id = task_id.to_owned();
        element.map(move |message| super::transcript::side_transcript_message(&task_id, message))
    } else {
        element
    }
}

pub(crate) fn view_prompt_queue<'a>(
    app: &AppRuntime, target: PermissionTarget, width: f32, p: Palette, cache: &MacTextCache,
) -> Option<Element<'a, Message>> {
    let queue = app.prompt_queue(target)?;
    if queue.items.is_empty() {
        return None;
    }
    let ink = rgba(p.ink_1);
    let muted = rgba(p.ink_3);
    let action = |icon, label: &str, msg, id: String| -> Element<'a, Message> {
        container(composer_tip(
            button(ui_icon(icon, 14.0, muted)).width(26).height(26).padding(5)
                .style(ghost_button(muted, ink)).on_press_maybe(msg),
            label.to_owned(), p,
        )).id(Id::from(id)).into()
    };
    let toggle = Message::QueueAction(target, QueueAction::Toggle);
    let title = button(row![
        text(format!("排队消息 {}", queue.items.len())).size(12).font(semibold_font()).shaping(text::Shaping::Advanced),
        text(if queue.paused { "等待手动发送" } else { "本轮结束后发送" })
            .size(10.5).color(muted).shaping(text::Shaping::Advanced),
        space::horizontal(),
        ui_icon(if queue.collapsed { UiIcon::ArrowRight } else { UiIcon::ChevronDown }, 12.0, muted),
    ].spacing(8).align_y(Alignment::Center)).padding([3, 7]).width(Length::Fill)
        .style(ghost_button(ink, ink)).on_press(toggle);
    let mut panel = column![title].spacing(6);
    if !queue.collapsed {
        let mut entries = column![].spacing(6).width(Length::Fill);
        let is_busy = match target {
            PermissionTarget::Main => app.sending || app.loading_task,
            PermissionTarget::CodeChat => app.code_chat.sending,
        } || app.permission_saving(target);
        for (index, item) in queue.items.iter().enumerate() {
            let body_width = (width - 120.0).max(110.0);
            let mut message = column![].spacing(6).width(Length::Fill);
            let mut paths = Vec::new();
            for path in &item.attachments {
                if let Some(chip) = view_copied_file_link(path, None, p) {
                    message = message.push(scope_composer_links(chip, target, app.permission_task(target)));
                } else {
                    paths.push(crate::kernel::UserAttachmentInfo {
                        name: workspace_basename(path),
                        is_image: matches!(classify_file_open_kind(path), FileOpenKind::Image { .. }),
                        attachment_id: String::new(), local_path: Some(path.into()),
                    });
                }
            }
            if !paths.is_empty() {
                message = message.push(view_user_attachments(app, app.permission_task(target), &paths, body_width, p));
            }
            let workspace = app.composer_workspace(target);
            message = message.push(view_user_text(&item.text, body_width, p, cache, &workspace));
            let controls = row![
                action(UiIcon::ArrowRight, "立即发送 / 插话", (!is_busy).then_some(Message::QueueAction(target, QueueAction::Send(index))), format!("queue-send-{index}")),
                action(UiIcon::Pencil, "撤回编辑", Some(Message::QueueAction(target, QueueAction::Edit(index))), format!("queue-edit-{index}")),
                action(UiIcon::Trash, "删除排队消息", Some(Message::QueueAction(target, QueueAction::Delete(index))), format!("queue-delete-{index}")),
            ].spacing(2);
            entries = entries.push(container(row![message, controls].spacing(6).align_y(Alignment::Start))
                .id(Id::from(format!("queued-message-{index}")))
                .padding([8, 10]).width(Length::Fill).style(move |_| flat_surface(p.bg_tint_solid, 8.0.into())));
        }
        panel = panel.push(container(paper_scroll(entries, p).height(Length::Shrink)).max_height(230));
    }
    Some(container(panel).padding([6, 9]).width(Length::Fill).style(move |_| container::Style {
        background: Some(Background::Color(p.bg_paper)),
        border: Border { color: p.bg_tint_hover, width: 1.0, radius: 12.0.into() },
        ..Default::default()
    }).into())
}

pub(super) fn view_composer<'a>(
    app: &'a AppRuntime,
    p: Palette,
    placeholder: &'a str,
    cache: &MacTextCache,
) -> Element<'a, Message> {
    view_target_composer(
        app,
        p,
        placeholder,
        cache,
        PermissionTarget::Main,
        app.center_content_width(),
        None,
    )
}

pub(in crate::views) fn view_target_composer<'a>(
    app: &'a AppRuntime,
    p: Palette,
    placeholder: &'a str,
    cache: &MacTextCache,
    target: PermissionTarget,
    content_w: f32,
    context: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let compact = target == PermissionTarget::CodeChat;
    let (draft, editor, attachments, file_suggestions, perm_menu_open, running, sending) =
        match target {
            PermissionTarget::Main => (
                &app.draft,
                &app.draft_editor,
                &app.composer_attachments,
                &app.file_suggestions,
                app.perm_menu_open,
                app.is_active_running(),
                app.sending,
            ),
            PermissionTarget::CodeChat => (
                &app.code_chat.draft,
                &app.code_chat.draft_editor,
                &app.code_chat.attachments,
                &app.code_chat.file_suggestions,
                app.code_chat.perm_menu_open,
                app.code_chat_is_running(),
                app.code_chat.sending,
            ),
        };
    let send = match target {
        PermissionTarget::Main => Message::SendPrompt,
        PermissionTarget::CodeChat => Message::CodeChatSend,
    };
    let interject = match target {
        PermissionTarget::Main => Message::SendPrompt,
        PermissionTarget::CodeChat => Message::CodeChatInterjectPrompt,
    };

    let ink1 = rgba(p.ink_1);
    let ink2 = rgba(p.ink_2);
    let ink3 = rgba(p.ink_3);
    let brand = rgba(p.brand);
    let brand_deep = rgba(p.brand_deep);
    let coral = rgba(p.coral);
    let ochre = rgba(p.ochre);

    let mut stack_col = column![].spacing(if compact { 7 } else { 8 });

    if let Some(queue) = view_prompt_queue(app, target, content_w, p, cache) {
        stack_col = stack_col.push(queue);
    }

    if target == PermissionTarget::Main
        && !running
        && !sending
        && app
            .active_task()
            .is_some_and(|t| t.status == "interrupted")
    {
        stack_col = stack_col.push(
            container(
                row![
                    leaf_dot(7.0, ochre),
                    text("任务已中断（进程重启或连接中断）· 可直接发送消息继续，或点击右侧一键续跑")
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    button(
                        text("继续执行")
                            .size(11.0)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(Color::WHITE),
                    )
                    .padding([4, 12])
                    .style(flat_button(brand, brand_deep, Color::WHITE, 999.0.into()))
                    .on_press(Message::ResumeInterruptedTask),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(move |_| flat_surface(p.ochre_soft, 14.0.into())),
        );
    }

    if let Some(err) = &app.send_error {
        stack_col = stack_col.push(
            container(
                row![
                    leaf_dot(6.0, coral),
                    text(err.clone())
                        .size(11.5)
                        .font(semibold_font())
                        .shaping(text::Shaping::Advanced)
                        .color(coral)
                        .width(Length::Fill),
                    button(
                        text("×")
                            .size(13.0)
                            .font(semibold_font())
                            .color(coral),
                    )
                    .padding([1, 6])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        coral,
                        999.0.into(),
                    ))
                    .on_press(Message::DismissSendError),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([7, 11])
            .style(move |_| flat_surface(p.coral_soft, 12.0.into())),
        );
    }

    if let Some(context) = context {
        stack_col = stack_col.push(context);
    }
    if target == PermissionTarget::Main
        && let Some(ext) = app.visible_external_studio_context()
    {
        let plugin_id = ext.plugin_id.clone();
        stack_col = stack_col.push(
            container(
                row![
                    container(
                        text(ext.badge.clone())
                            .size(10.5)
                            .font(semibold_font())
                            .shaping(text::Shaping::Advanced)
                            .color(brand_deep),
                    )
                    .padding([2, 8])
                    .style(move |_| flat_surface(p.brand_soft, 999.0.into())),
                    text(truncate_single_line(&ext.detail, 56))
                        .size(11.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink1),
                    space::horizontal(),
                    text("将随消息附带")
                        .size(10.5)
                        .shaping(text::Shaping::Advanced)
                        .color(ink3),
                    button(
                        text("×")
                            .size(12.0)
                            .font(semibold_font())
                            .color(ink2),
                    )
                    .padding([1, 6])
                    .style(flat_button(
                        Color::TRANSPARENT,
                        p.bg_tint_hover,
                        ink1,
                        999.0.into(),
                    ))
                    .on_press(Message::DismissExternalStudioContext(plugin_id)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(move |_| flat_surface(p.bg_tint_solid, 12.0.into())),
        );
    }

    let completion_opt =
        view_composer_completion(draft, &app.slash_commands, file_suggestions, target, p);
    let has_completion_popup = completion_opt.is_some();
    if let Some(completion) = completion_opt {
        stack_col = stack_col.push(completion);
    }

    let (permission_popover, perm_btn) = view_composer_permissions(app, target, perm_menu_open, p);
    if let Some(popover) = permission_popover {
        stack_col = stack_col.push(popover);
    }

    if target == PermissionTarget::Main
        && app.sidebar_mode == SidebarMode::Code
        && (app.active_task_id.is_none() || app.switchable_session().is_some())
    {
        let (dropdown, selector) = view_composer_workspace_picker(app, p);
        if let Some(dropdown) = dropdown {
            stack_col = stack_col.push(dropdown);
        }
        stack_col = stack_col.push(selector);
    }

    let has_content = app.composer_has_content(target);
    let mid_turn = running && app.permission_task(target).is_some();
    let show_interject = mid_turn && has_content;
    let ghost_suggestion = (target == PermissionTarget::Main
        && !mid_turn
        && draft.is_empty()
        && !has_completion_popup)
        .then(|| app.active_observer_ghost())
        .flatten();
    let ghost_active = ghost_suggestion.is_some();
    let active_placeholder = if mid_turn {
        "补充或纠正方向，回车插话；Shift+Enter 换行"
    } else if let Some(gs) = ghost_suggestion {
        gs.interject.trim()
    } else {
        placeholder
    };

    let mut card_inner = column![].spacing(if compact { 7 } else { 10 });

    if target == PermissionTarget::Main
        && let Some((path, name, line_badge, attached)) = app.active_editor_file_chip()
    {
        let chip = crate::views::ui::view_active_file_context_chip(
            &path,
            &name,
            line_badge.as_deref(),
            attached,
            Message::Editor(crate::state::EditorMessage::ToggleActiveFileContext),
            p,
        );
        card_inner = card_inner.push(row![chip].align_y(Alignment::Center));
    }

    if !attachments.is_empty() {
        let workspace = app
            .composer_task(target)
            .and_then(|task| task.workspace.as_deref())
            .filter(|ws| !ws.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| app.active_workspace());
        let strip = view_composer_attachments(
            attachments,
            &workspace,
            app.tone.ring_track(),
            target,
            app.permission_task(target),
            p,
        );
        card_inner = card_inner.push(strip);
    }

    let editor_h = if compact {
        let chars_per_line = ((content_w - 28.0) / 9.5).max(1.0) as usize;
        let lines: usize = draft
            .split('\n')
            .map(|line| line.chars().count().max(1).div_ceil(chars_per_line))
            .sum();
        (22.0 + lines as f32 * 19.0).clamp(42.0, 108.0)
    } else {
        app.estimate_composer_height(content_w)
    };
    let editor_action: fn(text_editor::Action) -> Message = match target {
        PermissionTarget::Main => Message::DraftEditorAction,
        PermissionTarget::CodeChat => Message::CodeChatEditorAction,
    };
    let enter = if show_interject {
        interject.clone()
    } else {
        send.clone()
    };
    let input = text_editor(editor)
        .placeholder(active_placeholder)
        .on_action(editor_action)
        .font(ui_font())
        .size(if compact { 12.5 } else { 14.0 })
        .padding([4, if compact { 2 } else { 0 }])
        .height(Length::Fixed(editor_h))
        .key_binding(move |key_press| {
            let mods = key_press.modifiers;
            if ghost_active && !mods.command() && !mods.alt() && !mods.control() && !mods.shift() {
                if matches!(key_press.key, Key::Named(Named::Tab)) {
                    return Some(text_editor::Binding::Custom(Message::ObserverAcceptGhost));
                }
                if matches!(key_press.key, Key::Named(Named::Escape)) {
                    return Some(text_editor::Binding::Custom(Message::ObserverDismissGhost));
                }
            }
            if matches!(key_press.key, Key::Named(Named::Enter)) {
                if mods.shift() {
                    return Some(text_editor::Binding::Enter);
                }
                if !mods.command() && !mods.alt() && !mods.control() {
                    return Some(text_editor::Binding::Custom(enter.clone()));
                }
            }
            let is_cmd_v = mods.command()
                && !mods.shift()
                && !mods.alt()
                && (key_press.key.to_latin(key_press.physical_key) == Some('v')
                    || matches!(&key_press.key, Key::Character(c) if c.eq_ignore_ascii_case("v")));
            let is_shift_insert = mods.shift()
                && !mods.command()
                && !mods.alt()
                && matches!(key_press.key, Key::Named(Named::Insert));
            if is_cmd_v || is_shift_insert {
                return Some(text_editor::Binding::Custom(Message::PasteComposer(target)));
            }
            text_editor::Binding::from_key_press(key_press)
        })
        .style(move |_theme, _status| text_editor::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 0.0.into(),
            },
            placeholder: if ghost_active { rgba(p.brand_deep) } else { rgba(p.ink_3) },
            value: rgba(p.ink_1),
            selection: p.brand_soft,
        });
    card_inner = card_inner.push(input);
    if ghost_active {
        card_inner = card_inner.push(
            row![
                leaf_dot(5.0, brand),
                text("观察者建议")
                    .size(10.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(brand_deep),
                space::horizontal(),
                text("Tab 采纳 · Esc 忽略")
                    .size(10.5)
                    .shaping(text::Shaping::Advanced)
                    .color(ink3),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    }

    // Left controls: `+` Attach + `PermissionPicker` pill
    let attach_btn = composer_tip(
        button(
            container(ui_icon(UiIcon::Plus, 15.0, ink2))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(flat_button(
            Color::TRANSPARENT,
            p.bg_tint_hover,
            ink1,
            999.0.into(),
        ))
        .on_press(match target {
            PermissionTarget::Main => Message::PickAttachment,
            PermissionTarget::CodeChat => Message::CodeChatPickAttachment,
        }),
        "上传文件或添加本地附件".into(),
        p,
    );

    let narrow_composer = content_w < 680.0;
    let split_threshold = if show_interject { 420.0 } else { 345.0 };
    let split_controls = compact && content_w < split_threshold;
    let (model_target, model_chars, hide_effort) = match target {
        PermissionTarget::Main => (
            ModelPickerTarget::Main,
            if narrow_composer { 14 } else { 40 },
            false,
        ),
        PermissionTarget::CodeChat => {
            let shorten_model = split_controls || show_interject;
            (
                ModelPickerTarget::CodeChat,
                if shorten_model { 9 } else { 12 },
                shorten_model,
            )
        }
    };
    let model_btn = view_model_trigger(
        app, target, model_target, model_chars, hide_effort, compact || narrow_composer, p,
    );

    let control_gap = if compact { 5 } else { 8 };
    let mut actions = row![].spacing(control_gap).align_y(Alignment::Center);

    // Mid-turn Queue + Interject vs Stop vs Send button (exact React `Composer.tsx`)
    if show_interject {
        actions = actions.push(composer_tip(
            button(
                text("排队")
                    .size(11.5)
                    .font(semibold_font())
                    .shaping(text::Shaping::Advanced)
                    .color(ink1),
            )
            .padding([6, 11])
            .style(flat_button(
                p.bg_paper,
                p.bg_tint_hover,
                ink1,
                capsule_cut_radius(),
            ))
            .on_press(match target {
                PermissionTarget::Main => Message::QueuePrompt,
                PermissionTarget::CodeChat => Message::CodeChatQueuePrompt,
            }),
            "等这一轮结束后再发".into(),
            p,
        ));
        actions = actions.push(composer_tip(
            button(
                container(ui_icon(UiIcon::ArrowUp, 14.5, p.brand_ink))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .padding(0)
            .style(flat_button(brand, brand_deep, p.brand_ink, leaf_stamp_radius()))
            .on_press(interject),
            "插话：送进正在进行的这一轮".into(),
            p,
        ));
    }

    if running {
        actions = actions.push(composer_tip(
            button(
                container(ui_icon(UiIcon::StopSquare, 14.0, Color::WHITE))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .padding(0)
            .style(flat_button(coral, ink1, Color::WHITE, leaf_stamp_radius()))
            .on_press(match target {
                PermissionTarget::Main => Message::CancelRunningTask,
                PermissionTarget::CodeChat => Message::CodeChatStop,
            }),
            "停止生成".into(),
            p,
        ));
    } else if has_content && !sending {
        actions = actions.push(composer_tip(
            button(
                container(ui_icon(UiIcon::ArrowUp, 14.5, p.brand_ink))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .padding(0)
            .style(flat_button(brand, brand_deep, p.brand_ink, leaf_stamp_radius()))
            .on_press(send),
            "发送 (Enter)".into(),
            p,
        ));
    } else {
        actions = actions.push(
            container(ui_icon(UiIcon::ArrowUp, 14.5, ink3))
                .width(Length::Fixed(30.0))
                .height(Length::Fixed(30.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_| flat_surface(p.bg_tint_hover, leaf_stamp_radius())),
        );
    }

    if split_controls {
        card_inner = card_inner
            .push(
                row![perm_btn, space::horizontal(), model_btn]
                    .spacing(control_gap)
                    .align_y(Alignment::Center),
            )
            .push(
                row![attach_btn, space::horizontal(), actions]
                    .spacing(control_gap)
                    .align_y(Alignment::Center),
            );
    } else {
        let left_controls = row![attach_btn, perm_btn]
            .spacing(control_gap)
            .align_y(Alignment::Center);
        let mut right_controls = row![].spacing(control_gap).align_y(Alignment::Center);
        // Event-tree navigation belongs to the flow/blueprint views, not the message composer.
        if target == PermissionTarget::Main
            && !app.hero_mode
            && app.active_task_id.is_some()
            && let Some(ctx) = &app.cached_context
        {
            right_controls = right_controls.push(view_context_usage_pill(
                ctx, p, app.tone.ring_track(), narrow_composer,
            ));
        }
        right_controls = right_controls.push(model_btn).push(actions);
        card_inner = card_inner.push(
            row![left_controls, space::horizontal(), right_controls]
                .spacing(control_gap)
                .align_y(Alignment::Center),
        );
    }

    let card_bg = if compact { p.bg_paper } else { p.bg_tint_solid };
    let card_pad = Padding::from(if compact { [10, 12] } else { [14, 18] });

    if target == PermissionTarget::Main && app.snow.enabled {
        let dark = app.tone.is_dark();
        let scale = app.scale_factor;
        // Auto-hide interior frost crystals while the composer has text/attachments so typing
        // stays 100% distraction-free; when empty, layer frost BEHIND `card_inner` so `+`,
        // `↑`, and labels remain razor sharp on top without ever dropping `text_editor` focus.
        let fg_controls: Element<'a, Message> = container(card_inner)
            .padding(card_pad)
            .width(Length::Fill)
            .into();
        let frost_layer = crate::views::snow_effect::view_composer_frost_overlay(
            &app.snow, dark, 16.0, scale,
        );
        let frost_alpha = if !has_content {
            let p = app.snow.frost_progress.clamp(0.0, 1.0);
            p * p * (3.0 - 2.0 * p)
        } else {
            0.0
        };
        let frost_border = if frost_alpha > 0.01 {
            Border {
                color: if dark {
                    Color::from_rgba(0.74, 0.89, 1.00, 0.34 * frost_alpha)
                } else {
                    Color::from_rgba(0.57, 0.72, 0.84, 0.15 * frost_alpha)
                },
                width: 1.0,
                radius: composer_radius(),
            }
        } else {
            Border {
                radius: composer_radius(),
                ..Default::default()
            }
        };
        let composer_card = container(crate::views::snow_effect::frost_backdrop(
            frost_alpha > 0.01,
            frost_layer,
            fg_controls,
        ))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(card_bg)),
            border: frost_border,
            ..Default::default()
        });
        let snow_capped = crate::views::snow_effect::snow_capped(
            composer_card.into(),
            &app.snow,
            app.weather.lighting().night,
            dark,
            scale,
        );
        stack_col = stack_col.push(snow_capped);
    } else if target == PermissionTarget::Main {
        let controls = container(card_inner).padding(card_pad).width(Length::Fill);
        let wet = crate::views::weather::glass::backdrop(app, controls.into());
        stack_col = stack_col.push(container(wet)
            .width(Length::Fill)
            .style(move |_| flat_surface(card_bg, composer_radius())));
    } else {
        let composer_card = container(card_inner)
            .padding(card_pad)
            .width(Length::Fill)
            .style(move |_| flat_surface(card_bg, composer_radius()));
        stack_col = stack_col.push(composer_card);
    }
    stack_col.into()
}

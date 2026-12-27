//! The rename sheet: a session's or a tab's new name, as a fitted dialog
//! on the desktop and a bottom sheet on the phone.

use super::*;

/// The rename field: the kit field's look (the control outline,
/// `radius.sm`) around Rune's own editor, which keeps the `rename-field`
/// key the native input routes by. A tab's automatic name is its
/// placeholder: what an empty name gives back.
fn rename_field(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let automatic = desk.rename_automatic().unwrap_or_default();
    row()
        .w_full()
        .min_h(s.row_h)
        .px(s.s2)
        .py(s.s1)
        .radius(t.radius.sm)
        .items_center()
        .fill(t.roles.layer.ground.paint())
        .border(s.hairline, t.roles.border.control.paint())
        .child(
            text_input(&desk.connection.tabs.rename_field, t.ty.body)
                .key("rename-field")
                .label("New name")
                .placeholder(automatic, t.roles.text.faint.paint())
                .single_line()
                .grow(1.0)
                .color(t.roles.text.text.paint())
                .on_edit(|d: &mut Desk| &mut d.connection.tabs.rename_field)
                .on_input_key(|d: &mut Desk, event, tx| d.rename_key(event, tx))
                .on_submit(|d: &mut Desk, tx| d.submit_rename(tx)),
        )
}

const fn title(what: &Renaming) -> &'static str {
    #[cfg(feature = "line2")]
    use phux_core::block::CloseTarget;
    match what {
        Renaming::Session(_) => "Rename session",
        Renaming::Tab(_) => "Rename tab",
        #[cfg(feature = "line2")]
        Renaming::OnTwo(.., CloseTarget::Session(_)) => "Rename session",
        #[cfg(feature = "line2")]
        Renaming::OnTwo(.., CloseTarget::Tab(_)) => "Rename tab",
        #[cfg(feature = "line2")]
        Renaming::OnTwo(.., CloseTarget::Block(_)) => "Rename pane",
    }
}

/// Renaming a tab or session: a short question, so the kit's fitted dialog.
pub(in crate::ui) fn rename_sheet(desk: &Desk, ink: &Tokens) -> Option<El> {
    let t = ink;
    let s = &t.space;
    let title = title(desk.connection.tabs.renaming.as_ref()?);
    // A phone has no Return or Esc to name, and takes a thumb.
    if desk.phone.is_some() {
        return Some(phone_rename(desk, title, t));
    }
    // Each key draws as its keycap beside the word, as the confirmation
    // sheet's do (`ui/status/confirm.rs`).
    let save = save_button(Button::new("Save").shortcut("return").show_shortcut(), t);
    let cancel = Button::new("Cancel")
        .shortcut("escape")
        .show_shortcut()
        .variant(ButtonVariant::Outline)
        .on_press(Desk::cancel_rename)
        .build(&t.kit)
        .key("rename-cancel")
        .label("Cancel");
    let caption = desk.rename_automatic().map(|_| {
        text(crate::desk::RENAME_TAB_HINT)
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .wrap()
            .key("rename-caption")
    });
    let foot = row()
        .w_full()
        .gap(s.s2)
        .items_center()
        .child(rune::el().grow(1.0))
        .child(cancel)
        .child(save);
    let body = rune::col()
        .w_full()
        .px(s.s4)
        .pb(s.s4)
        .gap(s.s3)
        .child(rename_field(desk, t))
        .children(caption)
        .child(foot);
    let mut layer = Vec::new();
    Dialog::new("rename", title)
        .open(true)
        .fit()
        .width(TABS.rename_w)
        .on_close(Desk::cancel_rename)
        .child(body)
        .build(&t.kit, &mut layer);
    Some(rune::el().cover().children(layer))
}

/// Under a tab's name: what an empty one does. A session keeps a name.
fn rename_hint(desk: &Desk, t: &Tokens) -> Option<El> {
    let can_be_empty = title(desk.connection.tabs.renaming.as_ref()?) != "Rename session";
    can_be_empty.then(|| {
        rune::text(crate::desk::RENAME_TAB_HINT)
            .key("rename-hint")
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .wrap()
    })
}

/// Save: the dialog's default button, Return's.
fn save_button(button: Button, t: &Tokens) -> El {
    button
        .variant(ButtonVariant::Submit)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.submit_rename(tx))
        .build(&t.kit)
        .key("rename-save")
        .label("Save")
        .default_button()
}

/// A phone's rename rests on the bottom edge as every phone sheet does,
/// right above the keyboard its field raises: the field, then Save the
/// width of the sheet under the thumb. Its ✕, a swipe down or the scrim
/// cancels.
fn phone_rename(desk: &Desk, title: &'static str, t: &Tokens) -> El {
    let s = &t.space;
    let save = save_button(Button::new("Save"), t)
        .w_full()
        .min_h(s.touch_min);
    let body = rune::col()
        .w_full()
        .px(s.s4)
        .pt(s.s1)
        .gap(s.s3)
        .child(rename_field(desk, t).min_h(s.touch_min))
        .children(rename_hint(desk, t))
        .child(save);
    let sheet = crate::ui::phone::sheet::BottomSheet {
        which: crate::desk::phone::dismiss::Bottom::Rename,
        title: title.into(),
        close: std::rc::Rc::new(Desk::cancel_rename),
        body,
        foot: None,
    };
    crate::ui::phone::sheet::bottom(desk, sheet, t)
}

//! Commenter, dupliquer, déplacer et supprimer des lignes dans l'éditeur actif.

use rsdev_core::edit_lines::{self, Change};

use super::*;

#[derive(Clone, Copy)]
pub(super) enum LineEdit {
    Comment,
    Duplicate,
    Delete,
    Up,
    Down,
}

impl Workspace {
    pub(super) fn edit_lines(
        &mut self,
        kind: LineEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let path = tab.document.path().to_path_buf();
        let editor = tab.editor.clone();
        let change = {
            let state = editor.read(cx);
            let text = state.text().to_string();
            let selection = state.selected_range();
            match kind {
                LineEdit::Comment => match edit_lines::comment_marks(&path) {
                    Some(marks) => Some(edit_lines::toggle_comment(&text, selection, marks)),
                    None => return self.report("Pas de commentaire pour ce type de fichier", cx),
                },
                LineEdit::Duplicate => Some(edit_lines::duplicate(&text, selection)),
                LineEdit::Delete => Some(edit_lines::delete(&text, selection)),
                LineEdit::Up => edit_lines::move_lines(&text, selection, false),
                LineEdit::Down => edit_lines::move_lines(&text, selection, true),
            }
        };
        let Some(Change {
            range,
            text,
            selection,
        }) = change
        else {
            return;
        };
        // Passer par la saisie garde l'annulation (⌘Z).
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.replace(text, window, cx);
            editor.set_selected_range(selection, cx);
        });
    }
}

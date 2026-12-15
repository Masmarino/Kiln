//! Lancer les tests et passer de leurs résultats au code.

use rsdev_core::{http, search, testing};

use super::*;

impl Workspace {
    pub(crate) fn run_tests(&mut self, filter: Vec<String>, cx: &mut Context<Self>) {
        if !self
            .root
            .as_ref()
            .is_some_and(|r| r.join("Cargo.toml").is_file())
        {
            return self.report("Les tests demandent un projet Cargo", cx);
        }
        if self.save_all(cx) {
            self.commit = None;
            self.panel = Some(Panel::Tests);
            self.tests.update(cx, |tests, cx| tests.run(&filter, cx));
            cx.notify();
        }
    }

    /// Envoie la requête du fichier `.http` sous le curseur.
    pub(super) fn send_request(&mut self, cx: &mut Context<Self>) {
        let request = self
            .tabs
            .get(self.active)
            .filter(|tab| {
                tab.document
                    .path()
                    .extension()
                    .is_some_and(|e| e == "http" || e == "rest")
            })
            .map(|tab| {
                let editor = tab.editor.read(cx);
                let line = editor.cursor_position().line as usize;
                http::request_at(&editor.value(), line)
            });
        match request {
            Some(Ok(request)) => self.run_task(request.task(), cx),
            Some(Err(error)) => self.report(error, cx),
            None => self.report("Ouvrez un fichier .http pour envoyer une requête", cx),
        }
    }

    pub(super) fn run_test_at_cursor(&mut self, cx: &mut Context<Self>) {
        let name = self.tabs.get(self.active).and_then(|tab| {
            let editor = tab.editor.read(cx);
            let line = editor.cursor_position().line as usize;
            testing::test_at(&editor.value(), line).map(str::to_owned)
        });
        match name {
            Some(name) => self.run_tests(vec![name], cx),
            None => self.report("Placez le curseur dans une fonction #[test]", cx),
        }
    }

    /// Ouvre la définition de la fonction d'un test, cherchée dans le projet.
    pub(super) fn find_test(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let needle = format!("fn {name}(");
        let found = search::grep(&root, &needle, 1).into_iter().next();
        if let Some(found) = found {
            self.open_at(found.path, Some((found.line, found.column + 3)), window, cx);
        }
    }
}

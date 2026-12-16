//! Les captures des écrans hors de l'écran (fonction `captures`, Mac et Linux).
//!
//! `cargo run -p kiln-installation --features captures -- --ecran accueil --sombre --capture accueil-sombre.png`

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gabarit_gpui::theme::{self, GAppearance};
use gpui::{AppContext, HeadlessAppContext, px, size};

use crate::ecran::{Depart, Installation};

pub fn capturer(
    depart: Depart,
    apparence: Option<GAppearance>,
    fichier: &Path,
) -> Result<(), String> {
    let plateforme = gpui_platform::current_platform(true);
    let mut cx = HeadlessAppContext::with_platform(
        plateforme.text_system(),
        Arc::new(crate::ressources::Ressources),
        || gpui_platform::current_headless_renderer(),
    );
    cx.allow_parking();
    cx.update(|cx| {
        gabarit_gpui::init(cx);
        theme::set_appearance(apparence.unwrap_or(GAppearance::Light), cx);
    });
    let fenetre = cx
        .open_window(size(px(640.), px(440.)), move |window, cx| {
            cx.new(|cx| Installation::new(depart, window, cx))
        })
        .map_err(|e| e.to_string())?;
    // Les entrées (Gabarit) finies, sans faire tourner la progression simulée (elle n'avance que lancée).
    // Une image dessinée toutes les 60 ms (les animations suivent l'heure de l'ordinateur) pendant un peu plus d'une seconde.
    let fenetre: gpui::AnyWindowHandle = fenetre.into();
    for _ in 0..20 {
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(60));
        std::thread::sleep(Duration::from_millis(60));
        cx.update_window(fenetre, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .map_err(|e| e.to_string())?;
    }
    cx.run_until_parked();
    let image = cx.capture_screenshot(fenetre).map_err(|e| e.to_string())?;
    image.save(fichier).map_err(|e| e.to_string())
}

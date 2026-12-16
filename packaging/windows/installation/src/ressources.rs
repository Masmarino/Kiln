//! Les ressources de l'installeur : la marque de Kiln et quelques icônes Phosphor (MIT, `icones/LICENSE`) ; le reste (les icônes de Gabarit) vient de `GAssets`.

use std::borrow::Cow;

use gabarit_gpui::GAssets;
use gpui::{AssetSource, SharedString};

/// La marque de Kiln (son icône).
const MARQUE: &[u8] = include_bytes!("../marque.png");

macro_rules! icones {
    ($($nom:literal),* $(,)?) => {
        &[$(($nom, include_bytes!(concat!("../icones/", $nom, ".svg")))),*]
    };
}

const ICONES: &[(&str, &[u8])] = icones![
    "arrow-circle-up-fill",
    "arrows-clockwise",
    "check-circle-fill",
    "folder",
    "hammer",
    "arrows-left-right",
    "shield-check"
];

pub struct Ressources;

impl AssetSource for Ressources {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == "marque.png" {
            return Ok(Some(Cow::Borrowed(MARQUE)));
        }
        let nom = path
            .strip_prefix("icons/")
            .and_then(|f| f.strip_suffix(".svg"));
        match nom.and_then(|nom| ICONES.iter().find(|(icone, _)| *icone == nom)) {
            Some((_, octets)) => Ok(Some(Cow::Borrowed(*octets))),
            None => GAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut liste: Vec<SharedString> = ICONES
            .iter()
            .map(|(nom, _)| SharedString::from(format!("icons/{nom}.svg")))
            .filter(|f| f.starts_with(path))
            .collect();
        liste.extend(GAssets.list(path)?);
        Ok(liste)
    }
}

//! `ttf-parser` n'est plus maintenue (RUSTSEC-2026-0192). GPUI ne lui demande que deux choses : si une police a un
//! caractère, et si elle a des glyphes en couleur. Ce relais y répond avec `skrifa`, maintenue. Tout autre emploi ne
//! compile pas : rien ne peut être faux en silence. À retirer quand GPUI ne la demandera plus.

use skrifa::{raw::TableProvider as _, FontRef, MetadataProvider as _};

/// Une police illisible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceParsingError;

impl std::fmt::Display for FaceParsingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("police illisible")
    }
}

impl std::error::Error for FaceParsingError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphId(pub u16);

/// Les tables de couleur présentes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FaceTables {
    pub colr: Option<()>,
    pub cbdt: Option<()>,
    pub sbix: Option<()>,
}

pub struct Face<'a>(FontRef<'a>);

impl<'a> Face<'a> {
    pub fn parse(data: &'a [u8], index: u32) -> Result<Self, FaceParsingError> {
        FontRef::from_index(data, index)
            .map(Self)
            .map_err(|_| FaceParsingError)
    }

    pub fn glyph_index(&self, character: char) -> Option<GlyphId> {
        let glyph = self.0.charmap().map(character)?.to_u32();
        u16::try_from(glyph).ok().filter(|g| *g != 0).map(GlyphId)
    }

    pub fn tables(&self) -> FaceTables {
        FaceTables {
            colr: self.0.colr().ok().map(drop),
            cbdt: self.0.cbdt().ok().map(drop),
            sbix: self.0.sbix().ok().map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Face;

    #[test]
    fn a_font_says_which_characters_it_has() {
        let font = include_bytes!("../../../assets/polices/IBMPlexMono-Regular.ttf");
        let face = Face::parse(font, 0).unwrap();
        assert!(face.glyph_index('é').is_some());
        assert!(face.glyph_index('🔥').is_none());
        assert_eq!(face.tables(), super::FaceTables::default());
        assert!(Face::parse(b"rien", 0).is_err());
        assert!(Face::parse(font, 9).is_err());
    }
}

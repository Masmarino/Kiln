//! Le thème de Kiln et les icônes de fichiers.

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, Icon, Theme, ThemeMode, ThemeSet};
use gpui_kit::*;

/// Charge les thèmes clair et sombre, puis applique celui demandé.
pub fn init(dark: bool, cx: &mut App) {
    crate::grammars::register();
    let fonts = [
        &include_bytes!("../../../assets/polices/IBMPlexMono-Regular.ttf")[..],
        &include_bytes!("../../../assets/polices/IBMPlexMono-Medium.ttf")[..],
    ];
    // Un échec laisse la police de secours du système : l'éditeur reste utilisable.
    if let Err(error) = cx.text_system().add_fonts(fonts.map(Into::into).to_vec()) {
        eprintln!("Police du code non chargée : {error}");
    }
    // Le fichier est compilé dans l'application : un échec de lecture se voit aux tests.
    if let Ok(set) = serde_json::from_str::<ThemeSet>(include_str!("../themes/rsdev.json")) {
        for config in set.themes {
            let config = Rc::new(config);
            let theme = Theme::global_mut(cx);
            if config.mode.is_dark() {
                theme.dark_theme = config;
            } else {
                theme.light_theme = config;
            }
        }
    }
    set_dark(dark, cx);
}

pub fn set_dark(dark: bool, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
}

/// La taille du code dans l'éditeur ; `None` garde celle du thème.
pub fn set_code_size(size: Option<f32>, cx: &mut App) {
    if let Some(size) = size {
        Theme::global_mut(cx).mono_font_size = px(size);
        cx.refresh_windows();
    }
}

/// La police du code ; `None` revient à celle du thème.
pub fn set_code_font(family: Option<&str>, cx: &mut App) {
    Theme::global_mut(cx).mono_font_family = family.unwrap_or(MONO).to_owned().into();
    cx.refresh_windows();
}

/// La taille du texte de l'interface ; `None` revient à celle du thème.
pub fn set_ui_size(size: Option<f32>, cx: &mut App) {
    Theme::global_mut(cx).font_size = px(size.unwrap_or(DEFAULT_UI_SIZE));
    cx.refresh_windows();
}

/// La police du code, livrée avec Kiln : la même partout, y compris sous Windows et Linux.
pub const MONO: &str = "IBM Plex Mono";
const DEFAULT_UI_SIZE: f32 = 13.;

/// Les grammaires que `gpui-kit` ne fournit pas.
pub fn register_grammars() {
    use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};
    LanguageRegistry::singleton().register(
        "dockerfile",
        &LanguageConfig::new(
            "dockerfile",
            tree_sitter_containerfile::LANGUAGE.into(),
            // Les commandes des `RUN` sont colorées comme du shell.
            vec!["bash".into()],
            tree_sitter_containerfile::HIGHLIGHTS_QUERY,
            tree_sitter_containerfile::INJECTIONS_QUERY,
            "",
        ),
    );
}

/// Le logo de Kiln, tel que sur l'icône de l'application.
pub fn logo() -> std::sync::Arc<Image> {
    static LOGO: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
        std::sync::Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../assets/kiln-logo-192.png").to_vec(),
        ))
    });
    LOGO.clone()
}

/// Le nom d'un langage tel qu'on l'écrit, d'après son identifiant.
pub fn language_label(id: &str) -> SharedString {
    let known = match id {
        "javascript" => "JavaScript",
        "typescript" => "TypeScript",
        "tsx" | "typescriptreact" => "TSX",
        "javascriptreact" => "JSX",
        "csharp" => "C#",
        "cpp" => "C++",
        "php" => "PHP",
        "html" => "HTML",
        "css" => "CSS",
        "scss" => "SCSS",
        "json" => "JSON",
        "jsonc" => "JSON avec commentaires",
        "yaml" => "YAML",
        "toml" => "TOML",
        "sql" => "SQL",
        "xml" => "XML",
        "cmake" => "CMake",
        "text" | "plaintext" | "" => "Texte",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let mut letters = id.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect::<String>())
        .unwrap_or_default()
        .into()
}

/// Une icône Lucide par son nom.
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// L'icône d'un fichier et sa couleur, d'après son nom.
pub fn file_icon(name: &str, cx: &App) -> Icon {
    let theme = cx.theme();
    match rsdev_core::language::language_for(std::path::Path::new(name)) {
        "dockerfile" => return icon("container").text_color(theme.blue),
        "make" | "cmake" => return icon("file-cog").text_color(theme.green),
        _ => {}
    }
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    let (glyph, color) = match extension.to_ascii_lowercase().as_str() {
        "rs" => ("file-code", rgb(0xCF8E6D).into()),
        "ts" | "tsx" => ("file-code", theme.blue),
        "js" | "jsx" | "mjs" => ("file-code", theme.yellow),
        "java" | "kt" => ("file-code", theme.red),
        "c" | "h" | "cpp" | "hpp" | "go" | "py" | "swift" | "php" | "cs" | "rb" | "lua" => {
            ("file-code", theme.cyan)
        }
        "html" | "css" | "scss" => ("code-xml", theme.magenta),
        "json" | "yml" | "yaml" => ("file-braces", theme.yellow),
        "toml" | "lock" => ("file-cog", theme.muted_foreground),
        "md" | "txt" => ("file-text", theme.blue),
        "sh" | "zsh" => ("file-terminal", theme.green),
        "png" | "jpg" | "jpeg" | "gif" | "svg" => ("file-image", theme.magenta),
        _ => ("file", theme.muted_foreground),
    };
    icon(glyph).text_color(color)
}

/// La pastille d'un fichier : deux lettres dans la couleur du langage, ou une icône quand aucun sigle ne parle.
pub fn file_badge(name: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let ember: Hsla = if theme.is_dark() {
        rgb(0xF49A6B).into()
    } else {
        rgb(0xB23E12).into()
    };
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    let (letters, color) = match extension.to_ascii_lowercase().as_str() {
        "rs" => ("rs", ember),
        "ts" | "mts" | "cts" => ("ts", theme.blue),
        "tsx" => ("tx", theme.blue),
        "js" | "mjs" | "cjs" => ("js", theme.yellow),
        "jsx" => ("jx", theme.yellow),
        "java" => ("ja", theme.red),
        "kt" | "kts" => ("kt", theme.magenta),
        "go" => ("go", theme.cyan),
        "py" => ("py", theme.yellow),
        "swift" => ("sw", ember),
        "php" => ("ph", theme.magenta),
        "cs" => ("c#", theme.green),
        "c" | "h" => ("c", theme.blue),
        "cpp" | "hpp" | "cc" => ("c+", theme.blue),
        "rb" => ("rb", theme.red),
        "lua" => ("lu", theme.blue),
        "vue" => ("vu", theme.green),
        "svelte" => ("sv", ember),
        "html" => ("<>", ember),
        "css" => ("cs", theme.magenta),
        "scss" => ("sc", theme.magenta),
        "json" | "jsonc" => ("{}", theme.yellow),
        "yml" | "yaml" => ("ym", theme.magenta),
        "md" => ("md", theme.blue),
        "sql" => ("sq", theme.cyan),
        "sh" | "zsh" | "ps1" => ("$", theme.green),
        _ => {
            return div()
                .flex_shrink_0()
                .w(px(20.))
                .flex()
                .justify_center()
                .child(file_icon(name, cx))
                .into_any_element();
        }
    };
    div()
        .flex_shrink_0()
        .w(px(20.))
        .h(px(15.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(color.opacity(0.16))
        .text_color(color)
        .font_family(MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(10.))
        .line_height(px(15.))
        .child(letters)
        .into_any_element()
}

thread_local! {
    /// Les combinaisons de Kiln que l'utilisateur a changées : `platform::own_shortcut_label` dit leur forme.
    static OWN_KEYS: std::cell::RefCell<std::collections::BTreeMap<String, (String, String)>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

pub fn set_own_keys(own: std::collections::BTreeMap<String, (String, String)>) {
    OWN_KEYS.set(own);
}

/// Un texte qui cite des raccourcis de Kiln, écrit avec ceux de l'utilisateur et les touches du système.
pub fn keys(text: &str) -> SharedString {
    OWN_KEYS.with_borrow(|own| {
        rsdev_core::platform::own_shortcut_label(text, cfg!(target_os = "macos"), own).into()
    })
}

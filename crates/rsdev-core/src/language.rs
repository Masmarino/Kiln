use std::path::Path;

/// Le nom du langage à donner au surligneur, d'après le nom du fichier.
pub fn language_for(path: &Path) -> &'static str {
    if let Some(language) = path.file_name().and_then(|n| n.to_str()).and_then(named) {
        return language;
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "go" => "go",
        "py" => "python",
        "swift" => "swift",
        "php" => "php",
        "cs" => "csharp",
        "kt" | "kts" => "kotlin",
        "html" | "htm" => "html",
        "vue" => "vue",
        "svelte" => "svelte",
        "css" => "css",
        "json" => "json",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "md" => "markdown",
        "sh" | "zsh" | "bash" | "env" => "bash",
        "sql" => "sql",
        "mk" => "make",
        "cmake" => "cmake",
        "proto" => "proto",
        "diff" | "patch" => "diff",
        "graphql" | "gql" => "graphql",
        "lua" => "lua",
        "rb" => "ruby",
        "scala" | "sbt" => "scala",
        "ex" | "exs" => "elixir",
        "zig" => "zig",
        _ => "text",
    }
}

/// Les fichiers reconnus par leur nom : `Dockerfile`, `Dockerfile.dev`, `api.dockerfile`, `Makefile`…
fn named(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    let stem = name.split('.').next().unwrap_or_default();
    if matches!(stem, "dockerfile" | "containerfile")
        || name.ends_with(".dockerfile")
        || name.ends_with(".containerfile")
    {
        return Some("dockerfile");
    }
    Some(match name.as_str() {
        "makefile" | "gnumakefile" => "make",
        "cmakelists.txt" => "cmake",
        "gemfile" | "rakefile" | "brewfile" => "ruby",
        ".bashrc" | ".zshrc" | ".profile" | ".env" => "bash",
        // Une liste de motifs : les commentaires y sont colorés, le reste reste lisible.
        ".gitignore" | ".dockerignore" => "bash",
        "cargo.lock" => "toml",
        _ if name.starts_with(".env.") => "bash",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_files_by_their_name() {
        for name in [
            "Dockerfile",
            "Dockerfile.dev",
            "api.Dockerfile",
            "Containerfile",
        ] {
            assert_eq!(language_for(Path::new(name)), "dockerfile", "{name}");
        }
        assert_eq!(language_for(Path::new("CMakeLists.txt")), "cmake");
        assert_eq!(language_for(Path::new(".env.local")), "bash");
        assert_eq!(language_for(Path::new("dockerfile_test.rs")), "rust");
    }

    #[test]
    fn recognises_languages_by_extension() {
        assert_eq!(language_for(Path::new("src/main.RS")), "rust");
        assert_eq!(language_for(Path::new("app.component.ts")), "typescript");
        assert_eq!(language_for(Path::new("Makefile")), "make");
        assert_eq!(language_for(Path::new("LICENSE")), "text");
    }
}

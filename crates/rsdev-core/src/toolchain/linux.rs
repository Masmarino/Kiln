//! Debian, Ubuntu et leurs dérivés : `apt`, et les installeurs officiels pour ce que la distribution n'a pas ou trop vieux.

use super::{
    Probe::{Home, Program, Runs, Sysroot},
    Tool,
};

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "base",
        label: "Outils de développement du système",
        purpose: "Git, C et C++ (clangd), débogueur natif (lldb-dap), Python",
        probes: &[
            Program("git"),
            Program("clangd"),
            Program("lldb-dap"),
            Program("python3"),
            Program("sqlite3"),
        ],
        needs: &[],
        commands: &[
            r#"sudo apt-get update && sudo apt-get install -y git curl unzip sqlite3 build-essential clang clangd lldb pkg-config libssl-dev python3 python3-pip python3-venv"#,
            r#"command -v lldb-dap >/dev/null || { a=$(ls /usr/bin/lldb-dap-* 2>/dev/null | sort -V | tail -1); [ -z "$a" ] || sudo ln -sf "$a" /usr/local/bin/lldb-dap; }"#,
        ],
    },
    Tool {
        id: "rust",
        label: "Rust (rustup, cargo)",
        purpose: "Compiler, tester et déboguer les projets Rust",
        probes: &[Runs("rustc", &["--version"]), Runs("cargo", &["--version"])],
        needs: &["base"],
        commands: &[
            r#"command -v rustup >/dev/null 2>&1 || { case $(dpkg --print-architecture) in arm64) t=aarch64 h=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;; *) t=x86_64 h=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;; esac && work=$(mktemp -d) && curl --proto '=https' --tlsv1.2 -fL -o "$work/rustup-init" https://static.rust-lang.org/rustup/archive/1.29.4/$t-unknown-linux-gnu/rustup-init && echo "$h  $work/rustup-init" | sha256sum -c - && chmod +x "$work/rustup-init" && "$work/rustup-init" -y && rm -rf "${work:?}"; }"#,
            r#"rustc --version >/dev/null 2>&1 || rustup default stable"#,
        ],
    },
    Tool {
        id: "rust-tools",
        label: "rust-analyzer, clippy, rustfmt",
        purpose: "Complétion, analyse et formatage du Rust",
        probes: &[
            Runs("rust-analyzer", &["--version"]),
            Runs("cargo", &["clippy", "--version"]),
            Runs("cargo", &["fmt", "--version"]),
        ],
        needs: &["rust"],
        commands: &[r#"rustup component add rust-analyzer clippy rustfmt rust-src"#],
    },
    Tool {
        id: "rust-coverage",
        label: "Couverture Rust (cargo-llvm-cov)",
        purpose: "Mesurer la couverture des tests Rust",
        probes: &[
            Runs("cargo", &["llvm-cov", "--version"]),
            Sysroot("llvm-cov"),
        ],
        needs: &["rust"],
        commands: &[
            r#"rustup component add llvm-tools-preview"#,
            r#"cargo llvm-cov --version >/dev/null 2>&1 || cargo install --locked cargo-llvm-cov"#,
        ],
    },
    Tool {
        id: "node",
        label: "Node.js et npm",
        purpose: "JavaScript, TypeScript, Angular, React, Vue : exécuter, tester, déboguer",
        probes: &[Runs("node", &["--version"]), Program("npm")],
        needs: &["base"],
        commands: &[
            r#"sudo apt-get install -y ca-certificates curl gnupg && sudo install -d -m 755 /etc/apt/keyrings"#,
            r#"curl -fsSL https://deb.nodesource.com/gpgkey/nodesource-repo.gpg.key | sudo gpg --dearmor --yes -o /etc/apt/keyrings/nodesource.gpg"#,
            r#"echo "deb [signed-by=/etc/apt/keyrings/nodesource.gpg] https://deb.nodesource.com/node_22.x nodistro main" | sudo tee /etc/apt/sources.list.d/nodesource.list >/dev/null"#,
            r#"sudo apt-get update && sudo apt-get install -y nodejs"#,
        ],
    },
    Tool {
        id: "typescript",
        label: "Serveur TypeScript et JavaScript",
        purpose: "Complétion et erreurs des fichiers .ts, .tsx, .js, .jsx",
        probes: &[Program("typescript-language-server")],
        needs: &["node"],
        commands: &[
            r#"npm install -g --prefix "$HOME/.local" typescript-language-server@6.1.0 typescript@5.9.3"#,
        ],
    },
    Tool {
        id: "angular",
        label: "Serveur Angular",
        purpose: "Complétion dans les gabarits Angular",
        probes: &[Program("ngserver")],
        needs: &["node"],
        commands: &[r#"npm install -g --prefix "$HOME/.local" @angular/language-server@22.3.4"#],
    },
    Tool {
        id: "vue",
        label: "Serveur Vue",
        purpose: "Complétion et erreurs des fichiers .vue",
        probes: &[Program("vue-language-server")],
        needs: &["node"],
        commands: &[
            r#"npm install -g --prefix "$HOME/.local" @vue/language-server@2.2.10 typescript@5.9.3"#,
        ],
    },
    Tool {
        id: "svelte",
        label: "Serveur Svelte",
        purpose: "Complétion et erreurs des fichiers .svelte",
        probes: &[Program("svelteserver")],
        needs: &["node"],
        commands: &[r#"npm install -g --prefix "$HOME/.local" svelte-language-server@0.19.2"#],
    },
    Tool {
        id: "js-tools",
        label: "Prettier, ESLint, Biome",
        purpose: "Formater et analyser JavaScript et TypeScript",
        probes: &[Program("prettier"), Program("eslint"), Program("biome")],
        needs: &["node"],
        commands: &[
            r#"npm install -g --prefix "$HOME/.local" prettier@3.10.3 eslint@10.17.0 @biomejs/biome@2.6.11"#,
        ],
    },
    Tool {
        id: "packagers",
        label: "pnpm et Yarn",
        purpose: "Les projets qui les utilisent",
        probes: &[Program("pnpm"), Program("yarn")],
        needs: &["node"],
        commands: &[r#"npm install -g --prefix "$HOME/.local" pnpm@12.30.1 yarn@1.22.22"#],
    },
    Tool {
        id: "pyright",
        label: "Pyright",
        purpose: "Complétion et types du Python",
        probes: &[Program("pyright-langserver")],
        needs: &["node"],
        commands: &[r#"npm install -g --prefix "$HOME/.local" pyright@1.1.414"#],
    },
    Tool {
        id: "bun",
        label: "Bun",
        purpose: "Les projets qui l’utilisent",
        probes: &[Program("bun")],
        needs: &["base"],
        commands: &[
            r#"case $(dpkg --print-architecture) in arm64) a=aarch64 h=24f0230bcb70747cf48920197a22ba4e057d67636381a3a764b6a77f7062f159 ;; *) a=x64 h=a88270d43012c3dd0bf41f1977af753851c383b179c889ae1dba822c43533b8e ;; esac && work=$(mktemp -d) && curl -fL -o "$work/bun.zip" https://github.com/oven-sh/bun/releases/download/bun-v1.5.0/bun-linux-$a.zip && echo "$h  $work/bun.zip" | sha256sum -c - && unzip -oq "$work/bun.zip" -d "$work" && mkdir -p "$HOME/.bun/bin" && install -m 755 "$work/bun-linux-$a/bun" "$HOME/.bun/bin/bun" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "python-tools",
        label: "Ruff, Black, pytest et coverage",
        purpose: "Formater, analyser, tester le Python et mesurer sa couverture",
        probes: &[
            Program("ruff"),
            Program("black"),
            Runs("python3", &["-c", "import pytest, coverage"]),
        ],
        needs: &["base"],
        commands: &[
            r#"PIP_BREAK_SYSTEM_PACKAGES=1 python3 -m pip install --user ruff black pytest coverage"#,
        ],
    },
    Tool {
        id: "jdk",
        label: "Java (JDK)",
        purpose: "Compiler, tester et déboguer le Java",
        probes: &[Runs("java", &["-version"]), Runs("javac", &["-version"])],
        needs: &["base"],
        commands: &[r#"sudo apt-get install -y default-jdk"#],
    },
    Tool {
        id: "jdtls",
        label: "Serveur Java (jdtls)",
        purpose: "Complétion et erreurs du Java",
        probes: &[Program("jdtls")],
        needs: &["jdk"],
        // La dernière version qui accepte Java 21, celui d'Ubuntu 24.04 : les suivantes demandent Java 25, quoi qu'en dise la doc de la 1.63.0.
        commands: &[
            r#"work=$(mktemp -d) && curl -fL -o "$work/jdtls.tar.gz" https://download.eclipse.org/jdtls/milestones/1.61.0/jdt-language-server-1.61.0-202609031315.tar.gz && echo "338e7e73d61836651ba2453919a0d34fa763eb4e7c03342092309bffb8934c64  $work/jdtls.tar.gz" | sha256sum -c - && rm -rf "${HOME:?}/.local/share/jdtls" && mkdir -p "$HOME/.local/share/jdtls" "$HOME/.local/bin" && tar -xzf "$work/jdtls.tar.gz" -C "$HOME/.local/share/jdtls" && ln -sf "$HOME/.local/share/jdtls/bin/jdtls" "$HOME/.local/bin/jdtls" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "kotlin",
        label: "Serveur Kotlin",
        purpose: "Complétion et erreurs du Kotlin",
        probes: &[Program("kotlin-language-server")],
        needs: &["jdk"],
        commands: &[
            r#"work=$(mktemp -d) && curl -fL -o "$work/server.zip" https://github.com/fwcd/kotlin-language-server/releases/download/1.3.13/server.zip && mkdir -p "$HOME/.local/share/kotlin-language-server" "$HOME/.local/bin" && unzip -oq "$work/server.zip" -d "$HOME/.local/share/kotlin-language-server" && ln -sf "$HOME/.local/share/kotlin-language-server/server/bin/kotlin-language-server" "$HOME/.local/bin/kotlin-language-server" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "go",
        label: "Go, gopls et Delve",
        purpose: "Compiler, compléter et déboguer le Go",
        probes: &[Runs("go", &["version"]), Program("gopls"), Program("dlv")],
        needs: &["base"],
        commands: &[
            r#"command -v go >/dev/null 2>&1 || [ -x /usr/local/go/bin/go ] || { case $(dpkg --print-architecture) in arm64) a=arm64 h=6646f0fca41f88090aef3ebbfc2b93a80b33c329f16f8a140302809eea0ebbdb ;; *) a=amd64 h=174b28eaedab04ef98bf14ee72d24122d14f66fcde618c76028b61d9f88fff91 ;; esac && work=$(mktemp -d) && curl -fL -o "$work/go.tar.gz" https://go.dev/dl/go1.27.5.linux-$a.tar.gz && echo "$h  $work/go.tar.gz" | sha256sum -c - && sudo tar -xzf "$work/go.tar.gz" -C /usr/local && rm -rf "${work:?}"; }"#,
            r#"export PATH="$PATH:/usr/local/go/bin" && go install golang.org/x/tools/gopls@v0.25.0 && go install github.com/go-delve/delve/cmd/dlv@v1.28.0"#,
        ],
    },
    Tool {
        id: "dotnet",
        label: ".NET",
        purpose: "Lancer les services .NET",
        probes: &[Runs("dotnet", &["--version"])],
        needs: &["base"],
        commands: &[
            r#"case $(dpkg --print-architecture) in arm64) a=arm64 h=edd11c67120c01ca567547f5eaf018fbff6dad7f3bf09b2528b81f4e52c99aec931be3a486552578b988937ef3fabf7a097e9d9fdc91473c79503ae3cee8d7bb ;; *) a=x64 h=04194d97c08e371b9a91fa0617ad23dc6b228d3f7c776201c01af1433d569f95f3f30c88c6617c3bbc70f54eb8b4c4333a8b02bdb3ec80fb684dce54e2a37da5 ;; esac && work=$(mktemp -d) && curl -fL -o "$work/sdk.tar.gz" https://builds.dotnet.microsoft.com/dotnet/Sdk/10.0.405/dotnet-sdk-10.0.405-linux-$a.tar.gz && echo "$h  $work/sdk.tar.gz" | sha512sum -c - && mkdir -p "$HOME/.dotnet" && tar -xzf "$work/sdk.tar.gz" -C "$HOME/.dotnet" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "csharp-ls",
        label: "Serveur C# (csharp-ls)",
        purpose: "Complétion et erreurs du C#",
        probes: &[Program("csharp-ls")],
        needs: &["dotnet"],
        commands: &[
            r#"PATH="$PATH:$HOME/.dotnet"; case "$(dotnet --version)" in 8.*) dotnet tool install --global csharp-ls --version 0.16.0 ;; 9.*) dotnet tool install --global csharp-ls --version 0.20.0 ;; 10.*) dotnet tool install --global csharp-ls --version 0.25.0 ;; *) dotnet tool install --global csharp-ls ;; esac"#,
        ],
    },
    Tool {
        id: "phpactor",
        label: "PHP et phpactor",
        purpose: "Complétion et erreurs du PHP",
        probes: &[Program("phpactor")],
        needs: &["base"],
        commands: &[
            r#"sudo apt-get install -y php-cli php-mbstring php-xml"#,
            r#"work=$(mktemp -d) && curl -fL -o "$work/phpactor" https://github.com/phpactor/phpactor/releases/download/2026.11.22.0/phpactor.phar && echo "1ae84e18348754a94ad28b14d3ec341aded0d2c082be61e155bc33fc42690659  $work/phpactor" | sha256sum -c - && mkdir -p "$HOME/.local/bin" && install -m 755 "$work/phpactor" "$HOME/.local/bin/phpactor" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "maven",
        label: "Maven et Gradle",
        purpose: "Construire les projets Java et Kotlin sans « wrapper »",
        probes: &[Program("mvn"), Program("gradle")],
        needs: &["jdk"],
        commands: &[
            r#"sudo apt-get install -y maven"#,
            r#"command -v gradle >/dev/null 2>&1 || { work=$(mktemp -d) && curl -fL -o "$work/gradle.zip" https://services.gradle.org/distributions/gradle-8.14-bin.zip && echo "61ad310d3c7d3e5da131b76bbf22b5a4c0786e9d892dae8c1658d4b484de3caa  $work/gradle.zip" | sha256sum -c - && mkdir -p "$HOME/.local/share" "$HOME/.local/bin" && unzip -oq "$work/gradle.zip" -d "$HOME/.local/share" && ln -sf "$HOME/.local/share/gradle-8.14/bin/gradle" "$HOME/.local/bin/gradle" && rm -rf "${work:?}"; }"#,
        ],
    },
    Tool {
        id: "gh",
        label: "GitHub CLI",
        purpose: "Panneau GitHub et mises à jour depuis un dépôt privé (puis « gh auth login »)",
        probes: &[Program("gh")],
        needs: &["base"],
        commands: &[r#"sudo apt-get install -y gh"#],
    },
    Tool {
        id: "docker",
        label: "Docker",
        purpose: "Panneau Docker et services (ajoutez-vous au groupe « docker » pour vous en servir)",
        probes: &[Program("docker")],
        needs: &["base"],
        commands: &[
            r#"sudo apt-get install -y docker.io"#,
            r#"sudo apt-get install -y docker-compose-v2 || sudo apt-get install -y docker-compose"#,
        ],
    },
    Tool {
        id: "kubectl",
        label: "kubectl",
        purpose: "Panneau Kubernetes",
        probes: &[Program("kubectl")],
        needs: &["base"],
        commands: &[
            r#"case $(dpkg --print-architecture) in arm64) a=arm64 h=221b7e17e75568a6b65f8c73e8c2db5392784c0083328b83e9c80e603817eee0 ;; *) a=amd64 h=1926169e7cc6b4db41157ea544fb523ef2bf610602d2685839e5628fea9c6cdd ;; esac && work=$(mktemp -d) && curl -fL -o "$work/kubectl" https://dl.k8s.io/release/v1.38.0/bin/linux/$a/kubectl && echo "$h  $work/kubectl" | sha256sum -c - && mkdir -p "$HOME/.local/bin" && install -m 755 "$work/kubectl" "$HOME/.local/bin/kubectl" && rm -rf "${work:?}""#,
        ],
    },
    Tool {
        id: "oracle",
        label: "Oracle Instant Client",
        purpose: "Explorateur de bases Oracle (licence d’Oracle à accepter)",
        probes: &[Home(".config/rsdev/instantclient/libclntsh.so")],
        needs: &["base"],
        commands: &[r#"(
  set -e
  echo "L'Instant Client appartient à Oracle et a sa propre licence :"
  echo "https://www.oracle.com/downloads/licenses/instant-client-lic.html"
  read -r -p "Acceptez-vous cette licence ? (o/n) " reply
  [[ $reply == [oO]* ]]
  case $(dpkg --print-architecture) in arm64) name=linux-arm64 ;; *) name=linuxx64 ;; esac
  dir=$([[ $name == linux-arm64 ]] && echo linux/instantclient || echo linux/instantclient)
  work=$(mktemp -d)
  trap 'rm -rf "${work:?}"' EXIT
  curl -fL --progress-bar -o "$work/client.zip" "https://download.oracle.com/otn_software/$dir/instantclient-basic-$name.zip"
  unzip -q "$work/client.zip" -d "$work/out"
  dest="$HOME/.config/rsdev/instantclient"
  mkdir -p "$dest"
  cp -a "$work"/out/instantclient*/. "$dest"
  sudo apt-get install -y libaio1t64 || sudo apt-get install -y libaio1
  [[ -e "$dest/libclntsh.so" ]]
)"#],
    },
];

#[cfg(test)]
mod tests {
    use super::TOOLS;

    #[test]
    fn nothing_downloaded_is_run_without_a_check() {
        for command in TOOLS.iter().flat_map(|t| t.commands) {
            // Ce qui suit un tube : jamais un interpréteur ni `tar`, qui agiraient avant toute vérification.
            for after in command.split('|').skip(1) {
                let mut words = after
                    .split_whitespace()
                    .skip_while(|w| *w == "sudo" || *w == "-E");
                let program = words.next().unwrap_or("");
                assert!(!matches!(program, "sh" | "bash" | "tar"), "{command}");
            }
            assert!(!command.contains("sudo npm"), "{command}");
            assert!(!command.contains("/latest/download/"), "{command}");
        }
    }
}

# Image de construction de Kiln pour Linux : Rust et les bibliothèques système que GPUI, les bases de données et le
# presse-papiers demandent. Utilisée par scripts/build-linux.sh.
FROM docker.io/library/rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
    clang cmake pkg-config libssl-dev libfontconfig-dev libfreetype-dev \
    libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev libxcb-render0-dev \
    libxcb-shape0-dev libxcb-xfixes0-dev libvulkan-dev libasound2-dev libzstd-dev git file sqlite3 rpm \
    && rm -rf /var/lib/apt/lists/*
RUN rustup component add clippy
# Un écran virtuel et un pilote Vulkan logiciel, pour voir l'application démarrer sans machine Linux.
RUN apt-get update && apt-get install -y --no-install-recommends xvfb mesa-vulkan-drivers x11-apps x11-utils imagemagick fonts-dejavu-core weston vulkan-tools \
    && rm -rf /var/lib/apt/lists/*

# Build box for SiteGoose Terminal: the Linux app, and the Windows installer cross-built
# the way Tauri documents (cargo-xwin + NSIS). Matches Ubuntu 24.04, so the Linux binary runs on it.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential curl wget file ca-certificates git pkg-config \
      libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev \
      nsis lld llvm clang xvfb webkit2gtk-driver dbus-x11 \
    && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - && apt-get install -y nodejs && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 \
    && rustup target add x86_64-pc-windows-msvc \
    && cargo install --locked cargo-xwin@0.24.1 tauri-driver@2.2.0 \
    && chmod -R a+rwX /opt/cargo /opt/rustup
WORKDIR /src

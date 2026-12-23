# Rust base tag: 1.100.1-trixie
FROM docker.io/library/rust@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f AS base

# Rebuild Gitleaks with patched Go modules. No Go toolchain in the final image.
FROM base AS secrets
WORKDIR /build
ENV GOTOOLCHAIN=local CGO_ENABLED=0 GOTELEMETRY=off
RUN set -eu; \
    arch=$(dpkg --print-architecture); \
    case "$arch" in \
      amd64) sum=174b28eaedab04ef98bf14ee72d24122d14f66fcde618c76028b61d9f88fff91 ;; \
      arm64) sum=6646f0fca41f88090aef3ebbfc2b93a80b33c329f16f8a140302809eea0ebbdb ;; \
      *) exit 1 ;; \
    esac; \
    curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o go.tgz "https://go.dev/dl/go1.27.5.linux-$arch.tar.gz"; \
    echo "$sum  go.tgz" | sha256sum -c -; \
    tar xzf go.tgz; \
    curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o src.tgz https://codeload.github.com/gitleaks/gitleaks/tar.gz/refs/tags/v8.30.1; \
    echo 'e90fb266d75837e75894c778bf594ab8e2787f12dce5a62651f21b893eaf9abb  src.tgz' | sha256sum -c -; \
    tar xzf src.tgz
WORKDIR /build/gitleaks-8.30.1
RUN set -eu; export PATH="/build/go/bin:$PATH"; \
    go mod edit -require=github.com/andybalholm/brotli@v1.2.7 \
        -require=github.com/klauspost/compress@v1.20.2 \
        -require=golang.org/x/text@v0.39.0 -require=github.com/ulikunitz/xz@v0.5.15; \
    go build -mod=mod -trimpath -tags gore2regex \
        -ldflags '-s -w -X=github.com/zricethezav/gitleaks/v8/version.Version=8.30.1' -o /gitleaks .; \
    go mod verify; \
    test "$(/gitleaks version)" = 8.30.1

FROM base
COPY --from=secrets /gitleaks /usr/local/bin/gitleaks
COPY --from=secrets /build/gitleaks-8.30.1/LICENSE /usr/local/share/doc/gitleaks/LICENSE
RUN rustup component add rustfmt clippy
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) rust=x86_64; deny=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c ;; \
      arm64) rust=aarch64; deny=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d ;; \
      *) exit 1 ;; \
    esac; \
    cd "$(mktemp -d)"; \
    pkg="cargo-deny-0.22.3-$rust-unknown-linux-musl"; \
    curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o archive \
        "https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/$pkg.tar.gz"; \
    echo "$deny  archive" | sha256sum -c -; \
    tar xzf archive "$pkg/cargo-deny"; \
    install -m755 "$pkg/cargo-deny" /usr/local/bin/; \
    rm archive "$pkg/cargo-deny"; \
    cargo deny --version; gitleaks version

ARG DEV_UID=1000
ARG DEV_GID=1000
RUN test "$DEV_UID" -gt 0 && test "$DEV_GID" -gt 0 && \
    groupadd -o -g "$DEV_GID" developer && \
    useradd -o -u "$DEV_UID" -g "$DEV_GID" -m -N -l developer && \
    install -d -o "$DEV_UID" -g "$DEV_GID" /cache /cache/cargo /cache/target
ENV HOME=/home/developer CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
USER ${DEV_UID}:${DEV_GID}
WORKDIR /workspace
CMD ["bash"]

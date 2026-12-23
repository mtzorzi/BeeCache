# Official Rust 1.100.1 on Debian trixie, multi-platform index.
FROM docker.io/library/rust@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f

RUN rustup component add rustfmt clippy
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) rust=x86_64; go=x64; \
        deny=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c; \
        leaks=551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb ;; \
      arm64) rust=aarch64; go=arm64; \
        deny=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d; \
        leaks=e4a487ee7ccd7d3a7f7ec08657610aa3606637dab924210b3aee62570fb4b080 ;; \
      *) exit 1 ;; \
    esac; \
    cd "$(mktemp -d)"; \
    fetch() { curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o archive "$1"; \
        echo "$2  archive" | sha256sum -c -; }; \
    pkg="cargo-deny-0.22.3-$rust-unknown-linux-musl"; \
    fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/$pkg.tar.gz" "$deny"; \
    tar xzf archive "$pkg/cargo-deny"; \
    install -m755 "$pkg/cargo-deny" /usr/local/bin/; \
    fetch "https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_$go.tar.gz" "$leaks"; \
    tar xzf archive gitleaks LICENSE; \
    install -m755 gitleaks /usr/local/bin/; \
    install -Dm644 LICENSE /usr/local/share/doc/gitleaks/LICENSE; \
    rm archive gitleaks LICENSE "$pkg/cargo-deny"; \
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

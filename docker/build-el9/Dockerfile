# Builds and tests the Linux program on the oldest system it supports (glibc 2.34). See CLAUDE.md for how to run it.
FROM almalinux:9@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047

RUN dnf install -y --setopt=install_weak_deps=False gcc gcc-c++ make cmake sqlite git-core tar gzip \
    && dnf install -y --enablerepo=crb libstdc++-static \
    && dnf clean all

ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' -fsSLo /tmp/rustup-init \
        https://static.rust-lang.org/rustup/archive/1.29.3/x86_64-unknown-linux-gnu/rustup-init \
    && echo "b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55  /tmp/rustup-init" | sha256sum -c - \
    && chmod +x /tmp/rustup-init \
    && CARGO_HOME=/opt/cargo /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.100.1 \
    && rm /tmp/rustup-init \
    && curl --proto '=https' -fsSLo /tmp/nextest.tar.gz \
        https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.152/cargo-nextest-0.9.152-x86_64-unknown-linux-gnu.tar.gz \
    && echo "d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a  /tmp/nextest.tar.gz" | sha256sum -c - \
    && tar xzf /tmp/nextest.tar.gz -C /opt/cargo/bin \
    && rm /tmp/nextest.tar.gz

# For the Python package: it brings maturin and the versions of Python that the package is tested with.
RUN curl --proto '=https' -fsSLo /tmp/uv.tar.gz \
        https://github.com/astral-sh/uv/releases/download/0.13.15/uv-x86_64-unknown-linux-gnu.tar.gz \
    && echo "0bfe1e1319fcf977189b2cae1e39de6525f9412714a580b5c6d209d03e7dceab  /tmp/uv.tar.gz" | sha256sum -c - \
    && tar xzf /tmp/uv.tar.gz --strip-components=1 -C /opt/cargo/bin \
    && rm /tmp/uv.tar.gz

# Downloads and build output go to the cache volume, not to the checkout, which Windows builds use too.
ENV CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target UV_PROJECT_ENVIRONMENT=/cache/python-environment \
    UV_CACHE_DIR=/cache/uv UV_PYTHON_INSTALL_DIR=/cache/python UV_LINK_MODE=copy
WORKDIR /src

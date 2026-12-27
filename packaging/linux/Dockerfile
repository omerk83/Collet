# The build machine of the Linux package: Ubuntu 22.04, so that the programs start on every
# distribution with glibc 2.35 or newer, with Rust, OpenCASCADE and what packs an AppImage.
# build.sh makes this image and runs package.sh in it (docs/releasing.md).
FROM ubuntu:22.04

ARG RUST_VERSION
ARG OCCT_TAG=V8_0_1
# https://github.com/AppImage/type2-runtime, the part of an AppImage that mounts and starts it.
ARG RUNTIME_TAG=20251108
ARG RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/opt/rustup \
    PATH=/opt/cargo/bin:$PATH

# A certificate of a proxy between this machine and the internet, if build.sh was given one.
COPY ca.crt /usr/local/share/ca-certificates/build-proxy.crt
# With such a proxy, packages come over https (a proxy may refuse plain http).
RUN set -e; if [ -s /usr/local/share/ca-certificates/build-proxy.crt ]; then \
      sed -i 's|http://|https://|g' /etc/apt/sources.list; \
      echo 'Acquire::https::CaInfo "/usr/local/share/ca-certificates/build-proxy.crt";' > /etc/apt/apt.conf.d/99proxy-ca; \
    fi; \
    apt-get update; apt-get install -y --no-install-recommends ca-certificates; \
    update-ca-certificates; rm -f /etc/apt/apt.conf.d/99proxy-ca; \
    apt-get install -y --no-install-recommends \
      build-essential cmake ninja-build git curl pkg-config file binutils squashfs-tools \
      libvulkan1 mesa-vulkan-drivers libxkbcommon0

RUN set -e; curl -sSfL https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init -o /tmp/rustup-init; \
    chmod +x /tmp/rustup-init; \
    CARGO_HOME=/opt/cargo /tmp/rustup-init -y --no-modify-path --profile minimal \
      --default-toolchain "$RUST_VERSION"; \
    rm /tmp/rustup-init

# OpenCASCADE, with the options of docs/building.md.
RUN set -e; git clone --depth 1 --branch "$OCCT_TAG" https://github.com/Open-Cascade-SAS/OCCT /tmp/occt; \
    cmake -S /tmp/occt -B /tmp/occt-build -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_LIBRARY_TYPE=Shared \
      -DBUILD_MODULE_FoundationClasses=ON -DBUILD_MODULE_ModelingData=ON \
      -DBUILD_MODULE_ModelingAlgorithms=ON -DBUILD_MODULE_Visualization=OFF \
      -DBUILD_MODULE_ApplicationFramework=OFF -DBUILD_MODULE_DataExchange=OFF \
      -DBUILD_MODULE_Draw=OFF -DBUILD_ADDITIONAL_TOOLKITS=TKDESTEP \
      -DUSE_TK=OFF -DUSE_FREETYPE=OFF -DUSE_XLIB=OFF -DUSE_OPENGL=OFF -DUSE_GLES2=OFF \
      -DBUILD_DOC_Overview=OFF -DINSTALL_DIR=/opt/occt \
      -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-z,relro,-z,now"; \
    timeout 3h ninja -C /tmp/occt-build install; \
    mkdir /opt/occt/licenses; cp /tmp/occt/LICENSE_LGPL_21.txt /tmp/occt/OCCT_LGPL_EXCEPTION.txt /opt/occt/licenses/; \
    rm -rf /tmp/occt /tmp/occt-build

RUN set -e; mkdir /opt/appimage; \
    curl -sSfL "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_TAG/runtime-x86_64" -o /opt/appimage/runtime; \
    echo "$RUNTIME_SHA256  /opt/appimage/runtime" | sha256sum -c -; \
    curl -sSfL "https://raw.githubusercontent.com/AppImage/type2-runtime/$RUNTIME_TAG/LICENSE" -o /opt/appimage/LICENSE

# This toolchain and no more: rust-toolchain.toml also lists rustfmt and clippy, which a build
# as an ordinary user could not add to /opt/rustup.
ENV RUSTUP_TOOLCHAIN=$RUST_VERSION

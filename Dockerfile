# ---------- 0. renderer -----------------------------------------------------
# The renderer is built HERE, in the image: `npm run docker:build` is the only
# command anyone has to run, and no host-built dist/ can leak in. `npm run
# build` is `tsc --noEmit && vite build` → ./dist.
FROM node:22-bookworm-slim AS web

WORKDIR /src

# Manifests first: a source edit must not re-run npm ci.
COPY package.json package-lock.json ./
RUN --mount=type=cache,target=/root/.npm \
    npm ci --no-audit --no-fund

COPY . .
RUN npm run build

# ---------- 1. binary ------------------------------------------------------
FROM rust:1.99-bookworm AS build

# Tauri's Linux prerequisites (the same set the release workflow installs) plus
# cmake/perl/nasm for the aws-lc-sys assembly that `primp` pulls in.
RUN apt-get update && apt-get install -y --no-install-recommends \
      libwebkit2gtk-4.1-dev \
      libgtk-3-dev \
      libayatana-appindicator3-dev \
      librsvg2-dev \
      libsoup-3.0-dev \
      pkg-config \
      cmake \
      perl \
      nasm \
      file \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src

COPY . .

# The renderer comes from the `web` stage above, never from the host (a stale
# working-tree dist/ would otherwise be baked in silently). It must be in place
# BEFORE cargo runs: tauri::generate_context! embeds dist/ into the binary at
# COMPILE time, and a binary compiled without it answers 404 for index.html.
COPY --from=web /src/dist ./dist

# Thin LTO + 4 codegen units is the project's release profile, but on a
# constrained builder it still holds several rustc processes at once — cap the
# parallelism so the link step does not get OOM-killed.
ENV CARGO_BUILD_JOBS=2 \
    CARGO_TERM_COLOR=never

# Cargo fetches crates itself — there is no host-seeded cache to prepare — and
# the registry, the git checkouts and the target dir all ride cache mounts: only
# the FIRST build downloads the ~1.5 GB dependency tree, and a retried build
# resumes instead of starting over on a flaky link.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/src-tauri/target \
    cargo build --release --locked --manifest-path src-tauri/Cargo.toml \
    && cp src-tauri/target/release/codifa /tmp/codifa \
    && strip /tmp/codifa

# The renderer, prepared here so the runtime stage gets it in ONE small layer.
#
# Sourcemaps are development-only and are most of the 27 MB. Stripping them in
# the runtime stage would leave them in the COPY layer underneath; doing it in
# the build stage means the runtime image never receives them at all.
RUN cp -a dist /tmp/dist \
    && find /tmp/dist -name '*.map' -delete

# ---------- 2. runtime -----------------------------------------------------
FROM debian:bookworm-slim

# Runtime libraries only (-dev packages are build-time). xvfb stands in for the
# display a Tauri/GTK process insists on having; the server itself is headless.
#
# The prune rides this SAME RUN so the removed bytes never reach a layer:
#   * Adwaita icons, locale catalogues, docs/man/info, perl and systemd are
#     never touched by a headless server.
#   * gstreamer plugins are media codecs for in-page playback; the dashboard
#     serves JS and CSS, and the in-app browser is not available in serve mode.
#   * the Mesa software rasteriser and the LLVM/z3 toolchain it links: the
#     DMABUF switch below keeps WebKit off EGL entirely, so nothing loads them.
RUN apt-get update && apt-get install -y --no-install-recommends \
      libwebkit2gtk-4.1-0 \
      libjavascriptcoregtk-4.1-0 \
      libgtk-3-0 \
      libayatana-appindicator3-1 \
      libsoup-3.0-0 \
      xvfb \
      xauth \
      ca-certificates \
      fonts-dejavu-core \
      curl \
    && rm -rf /var/lib/apt/lists/* /var/cache/apt/* \
    && rm -rf /usr/share/doc /usr/share/man /usr/share/info /usr/share/groff \
    && rm -rf /usr/share/icons/Adwaita \
    && rm -rf /usr/lib/x86_64-linux-gnu/perl-base /usr/share/perl5 /usr/share/perl \
    && rm -rf /usr/lib/systemd \
    && rm -rf /usr/lib/x86_64-linux-gnu/gstreamer-1.0 \
    && rm -rf /usr/lib/x86_64-linux-gnu/gconv \
    && rm -rf /usr/share/mime /usr/share/zoneinfo /usr/share/hunspell \
    && rm -rf /usr/share/iso-codes /usr/share/xml \
    && find /usr/share/locale -mindepth 1 -maxdepth 1 \
         ! -name 'en*' ! -name 'locale.alias' -exec rm -rf {} + \
    && rm -rf /usr/lib/x86_64-linux-gnu/dri \
    && rm -f /usr/lib/x86_64-linux-gnu/libLLVM-15.so.1 \
             /usr/lib/x86_64-linux-gnu/libz3.so.4 \
             /usr/lib/x86_64-linux-gnu/libz3.so.4.* \
    && rm -rf /var/lib/dpkg /var/lib/apt /var/cache/debconf /var/cache/ldconfig \
    && rm -rf /usr/lib/x86_64-linux-gnu/perl /usr/lib/x86_64-linux-gnu/perl-base \
    && rm -rf /usr/share/perl /usr/share/perl5 /usr/lib/x86_64-linux-gnu/perl5 \
    && rm -f /usr/bin/perl /usr/bin/perl5.36.0 \
    && rm -rf /usr/lib/x86_64-linux-gnu/systemd /usr/lib/systemd \
    && rm -f /usr/bin/systemctl /usr/bin/systemd-tmpfiles \
    && rm -rf /usr/share/bash-completion /usr/share/dictionaries-common \
    && rm -rf /usr/lib/aspell /usr/share/aspell \
    && rm -rf /usr/share/lintian /usr/share/gcc

# Unprivileged runtime user. The data volume inherits this ownership on first
# run because Docker seeds an empty named volume from the image directory.
#
# Xvfb (the stand-in display the Tauri/GTK process needs) creates its socket in
# /tmp/.X11-unix, and only does so as root — a non-root container died there
# with `_XSERVTransmkdir: ERROR: euid != 0`. Pre-create it world-writable
# (sticky) so the unprivileged user can bind its socket into it.
RUN mkdir -p /data /tmp/.X11-unix \
    && chown -R 10001:10001 /data \
    && chmod 1777 /tmp/.X11-unix

COPY --from=build /tmp/codifa /opt/codifa/codifa
# Shipped resources the binary resolves through Tauri's resource dir: the
# built-in skills, the local-models registry and the Python sidecar SOURCES.
# The sidecar's virtualenv is built on demand, so no weights or venv ride along.
COPY --from=build /src/src-tauri/skills /opt/codifa/skills
COPY --from=build /src/src-tauri/local-models /opt/codifa/local-models
COPY --from=build /src/src-tauri/local-models-server /opt/codifa/local-models-server

# The renderer, as a fallback for the embedded copy.
#
# tauri::generate_context! embeds `dist/` at COMPILE time and the serving path
# prefers those embedded assets. But the cargo layer rides a cache mount, so a
# build that first ran before `dist/` existed can reuse a target tree whose
# binary carries no frontend — and the dashboard then answers 404 for
# index.html. Shipping the built frontend next to the binary makes the UI work
# regardless of which of the two the binary happens to hold.
COPY --from=build /tmp/dist /opt/codifa/dist

# The entrypoint starts Xvfb (Tauri's GTK init needs a display) and then execs
# the server. See docker/entrypoint.sh for why it is not `xvfb-run -a`.
COPY docker/entrypoint.sh /usr/local/bin/codifa-entrypoint
RUN chmod 0755 /usr/local/bin/codifa-entrypoint

# HOME drives the data root (state::resolve → $HOME/.codifa), so one mount
# holds chats, settings, the web token and any downloaded model weights.
ENV HOME=/data \
    CODER_DATA_DIR=/data \
    CODIFA_SERVE=1 \
    CODIFA_SERVE_HOST=0.0.0.0 \
    CODIFA_SERVE_PORT=8787 \
    CODIFA_SERVE_DIST=/opt/codifa/dist \
    WEBKIT_DISABLE_DMABUF_RENDERER=1 \
    WEBKIT_DISABLE_COMPOSITING_MODE=1 \
    LIBGL_ALWAYS_SOFTWARE=1

WORKDIR /data
EXPOSE 8787
VOLUME ["/data"]
USER 10001:10001

# /health is answered without a token, so it works as the probe.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${CODIFA_SERVE_PORT}/health" || exit 1

# The entrypoint brings up Xvfb and execs `codifa serve --foreground`: the
# binary is the desktop build, so Tauri still initializes GTK, and GTK panics
# without a display. --foreground is mandatory — `serve` daemonizes by default,
# which would fork a detached child and leave PID 1 empty in the container.
ENTRYPOINT ["/usr/local/bin/codifa-entrypoint"]

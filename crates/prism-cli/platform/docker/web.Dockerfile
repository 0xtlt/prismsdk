# A Prism web app as a small Linux image (server binary + hashed static files).
#
#   docker build -f docker/web.Dockerfile --build-arg PACKAGE=counter -t my-app .
#   docker run -p 3000:3000 -v my-app-data:/data my-app
#
# Behind a CDN: upload /app/public (or let the CDN cache /_prism/* and
# /assets/* from the server) and set PRISM_ASSET_URL.
#
# WASM islands are built on the host by `prism build web --docker` and
# passed as a build context (`--build-context islands=<dir>`, the CLI does
# it); without one, the image has none.
ARG RUST_VERSION=1.99

FROM scratch AS islands

FROM rust:${RUST_VERSION}-bookworm AS build
ARG PACKAGE
ARG PRISM_FLAVOR=""
ARG PRISM_BUILD_ENV=""
WORKDIR /src
COPY . .
COPY --from=islands / /app-islands/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target-docker \
    python3 -c 'import json, os, subprocess, sys; env = os.environ.copy(); env.pop("PRISM_FLAVOR", None); env.pop("PRISM_BUILD_ENV", None); env.update(json.loads(os.environ["PRISM_BUILD_ENV"]) if os.environ.get("PRISM_BUILD_ENV") else {}); (env.update({"PRISM_FLAVOR": os.environ["PRISM_FLAVOR"]}) if os.environ.get("PRISM_FLAVOR") else None); sys.exit(subprocess.call(["cargo", "build", "--release", "-p", os.environ["PACKAGE"], "--no-default-features", "--features", "web", "--target-dir", "/src/target-docker"], env=env))' \
 && cp /src/target-docker/release/"${PACKAGE}" /app-server \
 && mkdir -p /app-public \
 && cd "$(cargo metadata --format-version 1 --no-deps | python3 -c "import json,sys,os; m=json.load(sys.stdin); print(os.path.dirname(next(p['manifest_path'] for p in m['packages'] if p['name']=='${PACKAGE}')))")" \
 && PRISM_ISLANDS_DIR=/app-islands PRISM_EXPORT_STATIC=/app-public /app-server \
 && ASSETS="$(PRISM_DESCRIBE=assets /app-server)" \
 && if [ -n "$ASSETS" ] && [ -d "$ASSETS" ]; then cp -R "$ASSETS" /app-assets; else mkdir /app-assets; fi

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /app-server /app/server
COPY --from=build /app-public /app/public
COPY --from=build /app-assets /app/assets
COPY --from=build /app-islands /app/islands
WORKDIR /app
ENV PRISM_HOST=0.0.0.0 PRISM_PORT=3000 PRISM_DATA_DIR=/data PRISM_ASSETS_DIR=/app/assets PRISM_ISLANDS_DIR=/app/islands
VOLUME /data
EXPOSE 3000
CMD ["/app/server"]

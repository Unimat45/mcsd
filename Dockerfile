# syntax=docker/dockerfile:1
FROM rust:alpine AS compiler

# build-base: C compiler needed by `ring`. libstdc++: needed by bun.
RUN apk add --no-cache build-base just libstdc++
COPY --from=oven/bun:1-alpine /usr/local/bin/bun /usr/local/bin/bun

WORKDIR /app

# Only reinstalled when a package manifest or the lockfile changes
COPY package.json bun.lock justfile ./
COPY web/package.json web/
RUN just install

COPY . .

# Cache mounts keep crates and compiled dependencies between builds.
# target/ isn't saved in the image, so copy the binary out in the same step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    just build && cp target/release/mcsd /usr/local/bin/mcsd

# Alpine, not distroless: mcsd is a musl build and downloads musl JREs
FROM alpine AS runner

# tini: a tiny PID 1 that passes `docker stop` on to mcsd and cleans up
#       orphaned processes. tzdata: lets TZ (e.g. America/Toronto) set log times.
# Servers run as an unprivileged user (Paper warns loudly when run as root).
RUN apk add --no-cache tini tzdata \
    && adduser -D -H -u 1000 -h /data mcsd \
    && mkdir /data \
    && chown mcsd:mcsd /data

COPY --from=compiler /usr/local/bin/mcsd /usr/local/bin/mcsd

USER mcsd
# MCSD_BIND: the dashboard/API listens on every interface inside the container
# (publish it with -p). Also read by `mcsd dashboard` run via `docker exec`.
ENV MCSD_HOME=/data \
    MCSD_BIND=0.0.0.0:8765
VOLUME /data
# 8765: dashboard + API. 25565: the Minecraft proxy (every server behind one port).
EXPOSE 8765 25565

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s \
    CMD wget -qO /dev/null http://127.0.0.1:8765/api/health || exit 1

# mcsd stops every server gracefully on SIGTERM. Give it time to save worlds:
# `docker run --stop-timeout 120` or `stop_grace_period: 2m` in compose.
ENTRYPOINT ["/sbin/tini", "--", "mcsd"]
CMD ["daemon"]

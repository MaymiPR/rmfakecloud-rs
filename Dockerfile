# rmfakecloud: the web ui is built with Node, the server with Rust, and the result runs on distroless as its own user.
# The base images are pinned by digest; Dependabot (docker) moves the digests.

FROM --platform=$BUILDPLATFORM node:26@sha256:f7efbd697621b9f37c18767f5e02f116b2301818fb967b56ee7c049fa5d64be4 AS uibuilder
ENV PNPM_HOME="/pnpm"
ENV PATH="$PNPM_HOME:$PATH"
# Node's own deprecation notices about the package tools' code, not about this project
ENV NODE_OPTIONS="--no-deprecation"
RUN npm install -g corepack@0.37.0 && corepack enable pnpm && corepack install -g pnpm@10.34.10
WORKDIR /src
COPY ui .
RUN pnpm install --frozen-lockfile && pnpm build

# rmConverter, the converter the tablet link installs: built at the commit tablet/rmconverter.pin names, on the build
# machine's own platform (its programs are for the tablet), and refused unless every file has the sha256 the pin gives.
# rmConverter's scripts/build.sh pins its toolchain and makes the same bytes on any machine.
FROM --platform=$BUILDPLATFORM rust:1-bookworm@sha256:348bbd81d9ca743b08e1093f830fb4c0460cedbf34e99689bb8f68872a33efd8 AS rmconverter
COPY tablet/rmconverter.pin /pin
RUN git clone --quiet https://github.com/MaymiPR/rmConverter /build/rmConverter \
    && cd /build/rmConverter \
    && git checkout --quiet "$(sed -n 's/^# commit //p' /pin)" \
    && scripts/build.sh \
    && cd dist && grep -v '^#' /pin | sha256sum -c

FROM rust:1-bookworm@sha256:348bbd81d9ca743b08e1093f830fb4c0460cedbf34e99689bb8f68872a33efd8 AS builder
# the commit, shown in the web ui next to the version
ARG REVISION=""
# "edge" for an image built from main, empty for a release; and when its commit was made
ARG CHANNEL=""
ARG BUILT=""
ENV RM_REVISION=$REVISION RM_CHANNEL=$CHANNEL RM_BUILT=$BUILT
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
# the reMarkable's setup script and patches, which the server serves (src/tablet.rs takes them in when it compiles)
COPY tablet ./tablet
# the web ui is embedded into the program at compile time
COPY --from=uibuilder /src/dist ./ui/dist
# the crates, the git dependencies (rmapi) and the build folder are kept between builds on the same machine
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && cp target/release/rmfakecloud /rmfakecloud
# the data folder, owned by the server's user: a volume made from the image starts out writable by it
RUN mkdir -m 0700 /data

# glibc, libgcc and CA certificates, nothing else; "nonroot" is user 65532
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
EXPOSE 3000 8883
ENV DATADIR=/data
COPY --from=builder --chown=65532:65532 /data /data
VOLUME /data
USER 65532:65532
COPY --from=builder /rmfakecloud /rmfakecloud-rs
# for the tablet, not run here; the server checks each file against the pin again before it sends it
COPY --from=rmconverter /build/rmConverter/dist/rm-convert-aarch64 /build/rmConverter/dist/rm-convert-armv7 /build/rmConverter/dist/rm-convert.sh /build/rmConverter/dist/rm-convert-3.29.qmd /tablet/rmconverter/
HEALTHCHECK --interval=30s --timeout=5s --retries=3 CMD ["/rmfakecloud-rs", "health"]
ENTRYPOINT ["/rmfakecloud-rs"]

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

# The tools the tablet link installs (tablet/*.pin; today rmConverter): each built at the commit its pin names, on the
# build machine's own platform (its programs are for the tablet), by scripts/check_tablet_tools.sh, which CI runs too.
# The pinned bytes are an amd64 build machine's: Cargo puts the build machine's name into the crates that have a build
# script, so an arm64 machine builds other bytes. The release's arm64 job therefore passes in the amd64 job's build as
# the context "tablet-tools" (docker build --build-context tablet-tools=<dir>, one folder per tool) in place of the
# stage of that name, and every file is checked against its pin in tablet-tools-checked whichever way it came.
FROM --platform=$BUILDPLATFORM rust:1-bookworm@sha256:348bbd81d9ca743b08e1093f830fb4c0460cedbf34e99689bb8f68872a33efd8 AS tablet-tools-build
COPY scripts/check_tablet_tools.sh /src/scripts/
COPY tablet/rmconverter.pin /src/tablet/
RUN TOOLS_DIR=/build /src/scripts/check_tablet_tools.sh tablet/rmconverter.pin

FROM scratch AS tablet-tools
COPY --from=tablet-tools-build /build/rmConverter/dist/ /rmconverter/

FROM --platform=$BUILDPLATFORM rust:1-bookworm@sha256:348bbd81d9ca743b08e1093f830fb4c0460cedbf34e99689bb8f68872a33efd8 AS tablet-tools-checked
COPY tablet/*.pin /pins/
COPY --from=tablet-tools / /tools/
RUN for pin in /pins/*.pin; do \
        tool=$(basename "$pin" .pin); \
        (cd "/tools/$tool" && grep -v '^#' "$pin" | sha256sum -c) || { echo "$tool does not match tablet/$tool.pin"; exit 1; }; \
    done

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
# for the tablet, not run here, owned by root; the server checks each file against the pin again before it sends it
COPY --from=tablet-tools-checked /tools/rmconverter/ /tablet/rmconverter/
HEALTHCHECK --interval=30s --timeout=5s --retries=3 CMD ["/rmfakecloud-rs", "health"]
ENTRYPOINT ["/rmfakecloud-rs"]

# Building rmfakecloud from source

How to build the server and its web ui on your own machine, run it while you change it, and run the checks. The
image is built the same way by the Build and release workflow.

## Tools

| Tool | For | Where |
|---|---|---|
| Rust, stable | the server | [rustup](https://rustup.rs) |
| Node 22 and pnpm 10 | the web ui | [Node](https://nodejs.org), [pnpm](https://pnpm.io/installation) |
| Docker | the image (optional) | [Docker Engine](https://docs.docker.com/engine/install/) |
| Go 1.27 | the parity check only | [Go](https://go.dev/doc/install) |
| Python 3 with playwright, and Chrome | the end-to-end check and the screenshots | [Playwright for Python](https://playwright.dev/python/docs/intro) |

## The server and the web ui

```sh
(cd ui && pnpm install --frozen-lockfile && pnpm build)
cargo build --release
```

The first line builds the web ui into `ui/dist`; the second builds the server, with the web ui inside it, into
`target/release/rmfakecloud`. Without `ui/dist` the server still builds, and serves the api only.

Run it:

```sh
DATADIR=./data target/release/rmfakecloud
```

Without `JWT_SECRET_KEY` the server makes a signing key once and keeps it in `./data/jwt.key`.

**Check:** `http://localhost:3000` shows **Create your account**. The account made there administers the server.

## While changing it

```sh
./dev.sh
```

[`dev.sh`](../dev.sh) runs the server on port 3000 with debug logging and the web ui's development server on port
3001, which reloads on every save and passes `/ui/api` to the server. Open `http://localhost:3001`.

## The image

```sh
docker build --pull -t rmfakecloud:local .
```

[`docker build`](https://docs.docker.com/reference/cli/docker/buildx/build/) runs the [`Dockerfile`](../Dockerfile):
the web ui is built with Node, the server with Rust, and the result is a distroless image with the program at
`/rmfakecloud-rs`. To run your build, replace the `image:` line in `compose.yml` with `image: rmfakecloud:local`.

## The checks

| Check | Command | Needs |
|---|---|---|
| Lint and unit tests | `cargo clippy --all-targets -- -D warnings && cargo test` | Rust |
| Parity with the Go server | `go build -o /tmp/rmfakecloud-go ./cmd/rmfakecloud && cargo build && tests/parity/run.sh /tmp/rmfakecloud-go` | Go, with `ui/dist` built (the Go server embeds it) |
| End to end | `tests/e2e/run.sh /path/to/rmapi` | a release build with the web ui, [rmapi](https://github.com/ddvk/rmapi) or [rmapi-rs](https://github.com/MaymiPR/rmapi-rs), Python playwright and Chrome, Node.js and pnpm |
| Everything above but parity, and the lint of documents and workflows | `scripts/check.sh` (add `--e2e /path/to/rmapi` for the end-to-end run) | markdownlint-cli2 through `npx`, yamllint, actionlint, shellcheck |

The end-to-end run starts its own server on port 3931, the stand-in for Paprika on 3932 and MQTT on 18931. It refuses
to start when something already answers on its port: `E2E_PORT` moves all three (`E2E_PORT=3961` uses 3961, 3962 and
18961). `E2E_BROWSER` names another Chromium browser where Chrome is not installed, as Playwright names it
([`channel`](https://playwright.dev/python/docs/browsers)): `E2E_BROWSER=msedge`. On
Windows it runs in Git Bash, with `python3` on the path; its second argument is the server, `target/debug/rmfakecloud.exe`
for a debug build.

`scripts/check.sh` prints one `CHECK` line and exits 0 only when no step failed and none is incomplete. It installs
nothing: a tool that is missing makes its step `incomplete`.

## Screenshots

```sh
python3 scripts/make_screenshots.py
```

[`make_screenshots.py`](../scripts/make_screenshots.py) starts a release build on an empty data folder, fills it with
sample documents and a paired device through the api, and writes the pictures in
[`docs/screenshots`](screenshots/README.md). It needs a release build with the web ui, Chrome, and the Python packages
playwright and fpdf2.

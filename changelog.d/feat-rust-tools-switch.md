### Improved

- **The cloud proxy and triple-tap:** the tablet link installs the owner's Rust tools in place of the Go proxy and
  the shell triple-tap: rmfakecloud-proxy-rs and rmTripletap 1.0.0, downloaded from their releases and checked
  against pinned sums, each running its own install, repair and uninstall. A tablet with the originals is upgraded in
  place, and a newer Rust tool is never taken back; the first switch keeps the Go proxy aside and puts it back when
  the Rust one does not run. After a software update, **Reconnect** and triple-tap's
  **Update** run the tool's own repair; triple-tap gets a **Remove** and never restarts the interface
  (dispatcher 80).

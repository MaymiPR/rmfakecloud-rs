### New

- Tailscale is a Server package of the tablet link's own (dispatcher 79): Tailscale's official static programs of the
  release this server pins, run on the sign-in the tablet has, outside Vellum's folder, with **Install**, **Update**
  and **Remove** on the tablet's **Tools** tab. It replaces a Tailscale that Vellum installed, with one restart of the
  daemon and none of the tablet's app, and then removes Vellum's own Tailscale packages, which the package manager
  no longer offers.
- The link's Tailscale starts at each boot by itself, from a unit file of its own, written again by its Install after
  an OS update. Removing it runs only on a press.
- The link's Tailscale counts as installed only once its daemon holds; otherwise the Tailscale that ran before runs
  again, as it was.
- The tablet's system read says whether Tailscale is up, down or not there.

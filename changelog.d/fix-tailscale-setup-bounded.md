### Fixed

- **Tailscale**: a setup on the tablet that runs past its time limit is stopped, and what it changed in the system
  partition and /etc is put back. The tablet's Tailscale state says how both are mounted, and what a setup that was
  cut off left.
- A tablet whose systemd does not start Tailscale's setup unit says so in its own words, with nothing changed,
  instead of saying Tailscale's daemon did not start.

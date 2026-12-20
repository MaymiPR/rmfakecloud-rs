### Improved

- **Link again** puts the link's agent ([rmLink](https://github.com/MaymiPR/rmLink)) on the tablet: one small program
  that takes over the tablet link's actions one by one, checked by its sha256 before each run. The image carries it,
  built from a pinned commit, so nothing is downloaded. The tablet's battery, clock and recent restarts are read
  through it, and by the tablet link itself while it is missing.

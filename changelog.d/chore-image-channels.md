### Improved

- **`latest` is the newest release** and moves only when a release is tagged; the new image **`edge`** follows every
  change to `main` for development. The server's update check compares against releases only, so an `edge` or
  `latest` image no longer offers `main`'s newest commit as an update.
